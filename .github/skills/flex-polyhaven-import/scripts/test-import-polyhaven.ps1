#requires -Version 7.0
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$importer = Join-Path $PSScriptRoot 'import-polyhaven.ps1'
$root = Join-Path ([IO.Path]::GetTempPath()) ('flex-polyhaven-test-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$fixture = @{
    requests=0; badHash=$false; unsafePath=$false; failNetwork=$false
    badGeometry=$false; unsupportedExtension=$false; published=@{}
}
$binary = [IO.MemoryStream]::new()
$writer = [IO.BinaryWriter]::new($binary)
foreach ($v in @(1,2,3, 3,2,3, 1,4,3, 1,2,5)) { $writer.Write([float]$v) }
foreach ($index in @(0,2,1, 0,1,3, 0,3,2, 1,2,3)) { $writer.Write([uint16]$index) }
$writer.Flush()
$fixture.bufferBytes = $binary.ToArray()
$writer.Dispose()

function Assert($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Register-File([string]$Name, [byte[]]$Bytes) {
    $url = "https://dl.polyhaven.org/file/ph-assets/Models/gltf/1k/fixture/$Name"
    $fixture.published[$url] = $Bytes
    return @{
        url = $url
        size = $Bytes.Length
        md5 = [Convert]::ToHexString([Security.Cryptography.MD5]::HashData($Bytes)).ToLowerInvariant()
    }
}

function Invoke-RestMethod([string]$Uri, $TimeoutSec, $MaximumRedirection) {
    $fixture.requests++
    if ($fixture.failNetwork) { throw 'Fixture network failure.' }
    if ($Uri -eq 'https://api.polyhaven.com/info/fixture') {
        return [pscustomobject]@{ type=2; authors=@{ Artist='All' } }
    }
    Assert ($Uri -eq 'https://api.polyhaven.com/files/fixture') "Unexpected API call: $Uri"
    $bufferName = if ($fixture.unsafePath) { '%2e%2e/escape.bin' } else { 'mesh.bin' }
    $document = @{
        asset = @{ version='2.0' }
        scene = 0
        scenes = @(@{ nodes=@(0) })
        nodes = @(
            @{ name='parent'; translation=@(5,0,0); scale=@(2,3,4); children=@(1) },
            @{ name='piece'; mesh=0; matrix=@(1,0,0,0, 0,1,0,0, 0,0,1,0, 1,0,0,1) }
        )
        meshes = @(@{ primitives=@(@{ attributes=@{ POSITION=0 }; indices=1 }) })
        accessors = @(
            @{ bufferView=0; componentType=5126; type='VEC3'; count=4 },
            @{ bufferView=1; componentType=5123; type='SCALAR'; count=12 }
        )
        bufferViews = @(
            @{ buffer=0; byteOffset=0; byteLength=48 },
            @{ buffer=0; byteOffset=48; byteLength=24 }
        )
        buffers = @(@{ uri=$bufferName; byteLength=$fixture.bufferBytes.Length })
        images = @(@{ uri='textures/color.jpg' })
        materials = @(@{ pbrMetallicRoughness=@{ baseColorTexture=@{ index=0 } } })
    }
    if ($fixture.badGeometry) { $document.accessors[0].componentType = 5123 }
    if ($fixture.unsupportedExtension) { $document.extensionsRequired = @('KHR_draco_mesh_compression') }
    $bytes = [Text.Encoding]::UTF8.GetBytes(($document | ConvertTo-Json -Depth 20))
    $entry = Register-File 'fixture.gltf' $bytes
    $entry.include = @{
        $bufferName = (Register-File 'mesh.bin' $fixture.bufferBytes)
        'textures/color.jpg' = (Register-File 'color.jpg' ([byte[]]@(1,2,3)))
    }
    if ($fixture.badHash) { $entry.include[$bufferName].md5 = '00000000000000000000000000000000' }
    return @{ gltf=@{ '1k'=@{ gltf=$entry } } }
}

function Invoke-WebRequest([string]$Uri, [string]$OutFile, $TimeoutSec, $MaximumRedirection) {
    $fixture.requests++
    Assert ($fixture.published.ContainsKey($Uri)) "Unexpected download: $Uri"
    [IO.File]::WriteAllBytes($OutFile, $fixture.published[$Uri])
}

function Expect-Failure([string]$Name, [string]$Pattern) {
    $destination = Join-Path $root $Name
    $failed = $false
    try { & $importer -Asset fixture -OutputDirectory $destination | Out-Null }
    catch {
        $failed = $true
        Assert ($_.Exception.Message -like $Pattern) "$Name returned unexpected error: $_"
    }
    Assert $failed "$Name should have failed."
    Assert (-not (Test-Path -LiteralPath $destination)) "$Name published partial output."
    Assert (@(Get-ChildItem -LiteralPath $root -Directory -Filter '.polyhaven-*').Count -eq 0) "$Name leaked staging files."
}

try {
    $destination = Join-Path $root 'prepared'
    $result = & $importer -Asset 'https://polyhaven.com/a/fixture' -OutputDirectory $destination -Size 2,3,4 -YawDegrees 90 |
        ConvertFrom-Json
    $prepared = Get-Content (Join-Path $destination 'model.gltf') -Raw | ConvertFrom-Json
    Assert ($prepared.nodes.Count -eq 3) 'Lost original nodes.'
    Assert ($prepared.materials.Count -eq 1) 'Lost materials.'
    Assert (Test-Path (Join-Path $destination 'textures\color.jpg')) 'Lost texture dependency.'
    Assert ($result.prepared.vertices -eq 4 -and $result.prepared.triangles -eq 4) 'Wrong geometry counts.'
    $m = $prepared.nodes[2].matrix
    # Before normalization: X=[9,13], Y=[6,12], Z=[12,20].
    foreach ($pair in @(@(0,0), @(2,-1), @(5,0.5), @(8,0.25), @(12,-4), @(13,-4.5), @(14,11))) {
        Assert ([Math]::Abs($m[$pair[0]] - $pair[1]) -lt 0.00001) "Wrong normalized matrix element $($pair[0])."
    }
    $original = Get-Content (Join-Path $destination 'fixture.gltf') -Raw | ConvertFrom-Json
    Assert ($original.nodes.Count -eq 2) 'Original document was modified.'
    foreach ($file in $result.files) {
        $actual = (Get-FileHash (Join-Path $destination $file.path) -Algorithm SHA256).Hash
        Assert ($actual -ieq $file.sha256) 'Incorrect provenance checksum.'
    }
    $natural = & $importer -Asset fixture -OutputDirectory (Join-Path $root 'natural') | ConvertFrom-Json
    Assert (($natural.prepared.size_m -join ',') -eq '4,6,8') 'Omitting Size changed the original dimensions.'
    $hashBefore = (Get-FileHash (Join-Path $destination 'model.gltf')).Hash
    $requestsBefore = $fixture.requests
    $rejected = $false
    try { & $importer -Asset fixture -OutputDirectory $destination | Out-Null }
    catch { $rejected = $_.Exception.Message -like '*already exists*' }
    Assert $rejected 'Existing directory was not rejected.'
    Assert ($fixture.requests -eq $requestsBefore) 'Existing output triggered network access.'
    Assert ((Get-FileHash (Join-Path $destination 'model.gltf')).Hash -eq $hashBefore) 'Existing asset was overwritten.'

    $fixture.badHash = $true
    Expect-Failure 'bad-hash' '*integrity*'
    $fixture.badHash = $false
    $fixture.unsafePath = $true
    Expect-Failure 'traversal' '*Unsafe asset path*'
    $fixture.unsafePath = $false
    $fixture.failNetwork = $true
    Expect-Failure 'network' '*network failure*'
    $fixture.failNetwork = $false
    $fixture.badGeometry = $true
    Expect-Failure 'geometry' '*FLOAT VEC3*'
    $fixture.badGeometry = $false
    $fixture.unsupportedExtension = $true
    Expect-Failure 'compression' '*Unsupported required extension*'
    $fixture.unsupportedExtension = $false
    $rejected = $false
    try { & $importer -Asset fixture -OutputDirectory (Join-Path $root 'invalid-size') -Size -1,2,3 | Out-Null }
    catch { $rejected = $_.Exception.Message -like '*positive*' }
    Assert $rejected 'Negative target dimensions accepted.'
    $rejected = $false
    try { & $importer -Asset fixture -OutputDirectory (Join-Path $root 'zero-size') -Size 0 | Out-Null }
    catch { $rejected = $_.Exception.Message -like '*three finite numbers*' }
    Assert $rejected 'A single zero bypassed Size validation.'
    Write-Output 'PASS: hierarchy, normalization, materials/textures, provenance, no overwrite, integrity, path traversal, network errors, unsupported geometry and size.'
} finally {
    Remove-Item -LiteralPath $root -Recurse -Force
}
