#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Asset,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [ValidateSet('1k', '2k', '4k')][string]$Resolution = '1k',
    [double[]]$Size,
    [double]$YawDegrees = 0
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Assert-FiniteVector($Values) {
    if ($Values.Count -ne 3 -or @($Values | Where-Object { -not [double]::IsFinite($_) }).Count) {
        throw 'Expected three finite numbers.'
    }
}

function Get-AssetPath([string]$Root, [string]$Relative) {
    $decoded = [Uri]::UnescapeDataString($Relative)
    if ([string]::IsNullOrWhiteSpace($decoded) -or $decoded -match '[:\\?#]' -or
        $decoded.StartsWith('/') -or @($decoded.Split('/') | Where-Object { $_ -in '.', '..', '' }).Count) {
        throw "Unsafe asset path: $Relative"
    }
    return Join-Path $Root ($decoded.Replace('/', [IO.Path]::DirectorySeparatorChar))
}

function Save-AssetFile($Entry, [string]$Path) {
    $uri = [Uri]$Entry.url
    if ($uri.Scheme -cne 'https' -or $uri.Host -cne 'dl.polyhaven.org' -or
        -not $uri.IsDefaultPort -or $uri.UserInfo -or $uri.Query -or $uri.Fragment -or
        -not $uri.AbsolutePath.StartsWith('/file/ph-assets/Models/')) {
        throw "Unexpected download URL: $($Entry.url)"
    }
    if ($Entry.size -le 0 -or $Entry.size -gt 64MB -or $Entry.md5 -notmatch '^[a-fA-F0-9]{32}$') {
        throw "Invalid size/checksum metadata for $($Entry.url)"
    }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path))
    Invoke-WebRequest -Uri $uri.AbsoluteUri -OutFile $Path -TimeoutSec 120 -MaximumRedirection 0
    if ((Get-Item -LiteralPath $Path).Length -ne $Entry.size -or
        (Get-FileHash -LiteralPath $Path -Algorithm MD5).Hash -ine $Entry.md5) {
        throw "Download integrity check failed: $($Entry.url)"
    }
}

function Get-NodeMatrix($Node) {
    if ($Node.Contains('matrix')) {
        if ($Node.matrix.Count -ne 16) { throw 'Invalid glTF node matrix.' }
        return [Numerics.Matrix4x4]::new([float]$Node.matrix[0], [float]$Node.matrix[1],
            [float]$Node.matrix[2], [float]$Node.matrix[3], [float]$Node.matrix[4],
            [float]$Node.matrix[5], [float]$Node.matrix[6], [float]$Node.matrix[7],
            [float]$Node.matrix[8], [float]$Node.matrix[9], [float]$Node.matrix[10],
            [float]$Node.matrix[11], [float]$Node.matrix[12], [float]$Node.matrix[13],
            [float]$Node.matrix[14], [float]$Node.matrix[15])
    }
    $matrix = [Numerics.Matrix4x4]::Identity
    if ($Node.Contains('scale')) {
        Assert-FiniteVector $Node.scale
        $matrix *= [Numerics.Matrix4x4]::CreateScale(
            [float]$Node.scale[0], [float]$Node.scale[1], [float]$Node.scale[2])
    }
    if ($Node.Contains('rotation')) {
        if ($Node.rotation.Count -ne 4) { throw 'Invalid glTF quaternion.' }
        $q = [Numerics.Quaternion]::new([float]$Node.rotation[0], [float]$Node.rotation[1],
            [float]$Node.rotation[2], [float]$Node.rotation[3])
        if (-not [float]::IsFinite($q.LengthSquared()) -or [Math]::Abs($q.LengthSquared() - 1) -gt 0.001) {
            throw 'Invalid glTF quaternion.'
        }
        $matrix *= [Numerics.Matrix4x4]::CreateFromQuaternion($q)
    }
    if ($Node.Contains('translation')) {
        Assert-FiniteVector $Node.translation
        $matrix *= [Numerics.Matrix4x4]::CreateTranslation(
            [float]$Node.translation[0], [float]$Node.translation[1], [float]$Node.translation[2])
    }
    return $matrix
}

function Measure-Geometry($Document, [string]$Root, [Numerics.Matrix4x4]$Rotation) {
    $buffers = @($Document.buffers | ForEach-Object {
        ,([IO.File]::ReadAllBytes((Get-AssetPath $Root $_.uri)))
    })
    $bounds = @{
        min = [Numerics.Vector3]::new([float]::PositiveInfinity)
        max = [Numerics.Vector3]::new([float]::NegativeInfinity)
        vertices = 0
        triangles = 0
    }
    $visited = [Collections.Generic.HashSet[int]]::new()
    function Visit-Node([int]$Index, [Numerics.Matrix4x4]$Parent, [int]$Depth) {
        if ($Depth -gt 64 -or $Index -lt 0 -or $Index -ge $Document.nodes.Count -or -not $visited.Add($Index)) {
            throw 'Invalid glTF hierarchy (cycle, shared node, depth or index).'
        }
        $node = $Document.nodes[$Index]
        # System.Numerics uses row vectors; glTF's column-major array maps to these rows.
        $world = (Get-NodeMatrix $node) * $Parent
        if ($node.Contains('mesh')) {
            foreach ($primitive in $Document.meshes[$node.mesh].primitives) {
                if ($primitive.Contains('mode') -and $primitive.mode -ne 4) { throw 'Only triangle lists are supported.' }
                if (-not $primitive.attributes.Contains('POSITION')) { throw 'Missing POSITION accessor.' }
                $accessor = $Document.accessors[$primitive.attributes.POSITION]
                if ($accessor.componentType -ne 5126 -or $accessor.type -ne 'VEC3' -or
                    $accessor.Contains('sparse') -or -not $accessor.Contains('bufferView') -or
                    ($accessor.Contains('normalized') -and $accessor.normalized)) {
                    throw 'Expected non-sparse FLOAT VEC3 positions.'
                }
                if ($accessor.count -le 0 -or $accessor.count -gt 65536) { throw 'Vertex limit exceeded.' }
                $view = $Document.bufferViews[$accessor.bufferView]
                $bytes = $buffers[$view.buffer]
                $stride = if ($view.Contains('byteStride')) { [int]$view.byteStride } else { 12 }
                $viewStart = if ($view.Contains('byteOffset')) { [long]$view.byteOffset } else { 0 }
                $start = $viewStart
                if ($accessor.Contains('byteOffset')) { $start += [long]$accessor.byteOffset }
                $end = $start + ($accessor.count - 1) * $stride + 12
                if ($stride -lt 12 -or $start -lt $viewStart -or $viewStart -lt 0 -or
                    $end -gt $viewStart + $view.byteLength -or $end -gt $bytes.Length) {
                    throw 'POSITION accessor exceeds its buffer view.'
                }
                for ($i = 0; $i -lt $accessor.count; $i++) {
                    $offset = $start + $i * $stride
                    $v = [Numerics.Vector3]::new(
                        [BitConverter]::ToSingle($bytes, $offset),
                        [BitConverter]::ToSingle($bytes, $offset + 4),
                        [BitConverter]::ToSingle($bytes, $offset + 8))
                    $v = [Numerics.Vector3]::Transform($v, $world * $Rotation)
                    Assert-FiniteVector @($v.X, $v.Y, $v.Z)
                    $bounds.min = [Numerics.Vector3]::Min($bounds.min, $v)
                    $bounds.max = [Numerics.Vector3]::Max($bounds.max, $v)
                }
                $count = if ($primitive.Contains('indices')) {
                    $Document.accessors[$primitive.indices].count
                } else { $accessor.count }
                if ($count % 3 -ne 0) { throw 'Incomplete triangle list.' }
                $bounds.vertices += $accessor.count
                $bounds.triangles += $count / 3
            }
        }
        if ($node.Contains('children')) {
            foreach ($child in $node.children) { Visit-Node $child $world ($Depth + 1) }
        }
    }
    $sceneIndex = if ($Document.Contains('scene')) { [int]$Document.scene } else { 0 }
    foreach ($index in $Document.scenes[$sceneIndex].nodes) {
        Visit-Node $index ([Numerics.Matrix4x4]::Identity) 1
    }
    if (-not $bounds.vertices) { throw 'No mesh vertices in the selected scene.' }
    return $bounds
}

if ($Asset -match '^https://polyhaven\.com/a/([A-Za-z0-9_-]+)/?$') { $Asset = $Matches[1] }
if ($Asset -notmatch '^[A-Za-z0-9_-]+$') { throw 'Use an asset id or https://polyhaven.com/a/<id>.' }
if (-not [double]::IsFinite($YawDegrees)) { throw 'Yaw must be finite.' }
$hasSize = $PSBoundParameters.ContainsKey('Size')
if ($hasSize) {
    Assert-FiniteVector $Size
    if (@($Size | Where-Object { $_ -le 0 -or $_ -gt [float]::MaxValue }).Count) {
        throw 'Size must contain three positive finite dimensions in metres.'
    }
}
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
if (Test-Path -LiteralPath $destination) { throw "Output already exists; choose a new directory: $destination" }
$parent = [IO.Path]::GetDirectoryName($destination)
[void][IO.Directory]::CreateDirectory($parent)
$stage = Join-Path $parent ('.polyhaven-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
try {
    $info = Invoke-RestMethod "https://api.polyhaven.com/info/$Asset" -TimeoutSec 60 -MaximumRedirection 0
    if ($info.type -ne 2) { throw 'The asset is not a model.' }
    $catalog = Invoke-RestMethod "https://api.polyhaven.com/files/$Asset" -TimeoutSec 60 -MaximumRedirection 0
    $catalog = $catalog | ConvertTo-Json -Depth 100 | ConvertFrom-Json -AsHashtable
    $entry = $catalog.gltf[$Resolution].gltf
    if (-not $entry) { throw "No glTF download at resolution $Resolution." }
    $sourceName = "$Asset.gltf"
    Save-AssetFile $entry (Join-Path $stage $sourceName)
    $document = Get-Content -LiteralPath (Join-Path $stage $sourceName) -Raw | ConvertFrom-Json -AsHashtable
    if ($document.asset.version -ne '2.0') { throw 'Expected glTF 2.0.' }
    if ($document.Contains('extensionsRequired')) {
        foreach ($extension in $document.extensionsRequired) {
            if ($extension -notmatch '^(KHR_materials_|KHR_texture_|EXT_texture_|KHR_lights_punctual$)') {
                throw "Unsupported required extension: $extension"
            }
        }
    }
    $files = [Collections.Generic.List[object]]::new()
    $files.Add(@{ path=$sourceName; url=$entry.url; md5=$entry.md5; size=$entry.size })
    $references = @($document.buffers | ForEach-Object { $_.uri })
    if ($document.Contains('images')) {
        $references += @($document.images | Where-Object { $_.Contains('uri') } | ForEach-Object { $_.uri })
    }
    foreach ($relative in ($references | Select-Object -Unique)) {
        $path = Get-AssetPath $stage $relative
        if ($relative -in @($sourceName, 'model.gltf', 'provenance.json')) { throw "Reserved path: $relative" }
        if (-not $entry.include.Contains($relative)) { throw "Missing dependency metadata: $relative" }
        $dependency = $entry.include[$relative]
        Save-AssetFile $dependency $path
        $files.Add(@{ path=$relative; url=$dependency.url; md5=$dependency.md5; size=$dependency.size })
    }
    $rotation = [Numerics.Matrix4x4]::CreateRotationY([float]($YawDegrees * [Math]::PI / 180))
    $bounds = Measure-Geometry $document $stage $rotation
    $extent = $bounds.max - $bounds.min
    if ($extent.X -le 0 -or $extent.Y -le 0 -or $extent.Z -le 0) { throw 'Mesh has no volume.' }
    $scale = [Numerics.Vector3]::One
    if ($hasSize) { $scale = [Numerics.Vector3]::new($Size[0] / $extent.X, $Size[1] / $extent.Y, $Size[2] / $extent.Z) }
    Assert-FiniteVector @($scale.X, $scale.Y, $scale.Z)
    if ($scale.X -le 0 -or $scale.Y -le 0 -or $scale.Z -le 0) { throw 'Target size cannot be represented as a positive FLOAT scale.' }
    $center = ($bounds.min + $bounds.max) * 0.5
    $matrix = $rotation * [Numerics.Matrix4x4]::CreateScale($scale) *
        [Numerics.Matrix4x4]::CreateTranslation(-$center * $scale)
    $sceneIndex = if ($document.Contains('scene')) { [int]$document.scene } else { 0 }
    $wrapper = @{
        name = 'flex_polyhaven_root'
        children = @($document.scenes[$sceneIndex].nodes)
        matrix = @($matrix.M11, $matrix.M12, $matrix.M13, $matrix.M14,
            $matrix.M21, $matrix.M22, $matrix.M23, $matrix.M24,
            $matrix.M31, $matrix.M32, $matrix.M33, $matrix.M34,
            $matrix.M41, $matrix.M42, $matrix.M43, $matrix.M44)
    }
    $wrapperIndex = $document.nodes.Count
    $document.nodes = @($document.nodes) + @($wrapper)
    $document.scenes[$sceneIndex].nodes = @($wrapperIndex)
    $document | ConvertTo-Json -Depth 100 | Set-Content -LiteralPath (Join-Path $stage 'model.gltf') -Encoding utf8NoBOM
    foreach ($file in $files) {
        $file.sha256 = (Get-FileHash -LiteralPath (Get-AssetPath $stage $file.path) -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $preparedSize = $extent * $scale
    $manifest = [ordered]@{
        asset = $Asset
        source = "https://polyhaven.com/a/$Asset"
        license = 'CC0-1.0'
        license_url = 'https://polyhaven.com/license'
        downloaded_utc = [DateTime]::UtcNow.ToString('o')
        resolution = $Resolution
        authors = $info.authors
        files = @($files.ToArray())
        prepared = @{
            path = 'model.gltf'
            sha256 = (Get-FileHash -LiteralPath (Join-Path $stage 'model.gltf') -Algorithm SHA256).Hash.ToLowerInvariant()
            size_m = @($preparedSize.X, $preparedSize.Y, $preparedSize.Z)
            yaw_degrees = $YawDegrees
            centered = $true
            vertices = $bounds.vertices
            triangles = $bounds.triangles
        }
    }
    $manifest | ConvertTo-Json -Depth 20 | Set-Content -LiteralPath (Join-Path $stage 'provenance.json') -Encoding utf8NoBOM
    [IO.Directory]::Move($stage, $destination)
    $manifest | ConvertTo-Json -Depth 20
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
