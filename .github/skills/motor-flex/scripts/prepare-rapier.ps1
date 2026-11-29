$ErrorActionPreference = 'Stop'

function Invoke-Git {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]] $GitArgs)
    & git @GitArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Falló git: $($GitArgs -join ' ')"
    }
}

$base = '3406750a38286a0d3c7d0f4be2f9d53153e81d90'
$root = (Get-Location).Path
$gitRoot = Invoke-Git rev-parse --show-toplevel
if ([IO.Path]::GetFullPath($root) -ne [IO.Path]::GetFullPath($gitRoot)) {
    throw 'Ejecuta este script desde la raíz del worktree.'
}
$patch = Join-Path $root 'friction-harness\solver-final.patch'
if (-not (Test-Path -LiteralPath $patch -PathType Leaf)) {
    throw "No existe el parche: $patch"
}
$fork = Join-Path $root 'third_party\rapier'

if (-not (Test-Path -LiteralPath $fork)) {
    if (-not $env:LOCALAPPDATA) {
        throw 'LOCALAPPDATA no está definido; sigue el procedimiento de README.md.'
    }
    $cacheParent = Join-Path $env:LOCALAPPDATA 'project-flex-rabbit'
    $cache = Join-Path $cacheParent 'rapier-v0.36.1.git'
    New-Item -ItemType Directory -Force -Path $cacheParent | Out-Null

    if (-not (Test-Path -LiteralPath $cache)) {
        $temporary = Join-Path $cacheParent ("rapier-download-" + [guid]::NewGuid())
        try {
            Invoke-Git clone --bare --branch v0.36.1 --depth 1 https://github.com/dimforge/rapier.git $temporary
            $downloaded = Invoke-Git "--git-dir=$temporary" rev-parse --verify "$base^{commit}"
            if ($downloaded -ne $base) { throw 'La base descargada no coincide con la validada.' }
            try {
                [IO.Directory]::Move($temporary, $cache)
            } catch [IO.IOException] {
                if (-not (Test-Path -LiteralPath $cache -PathType Container)) { throw }
            }
        } finally {
            if (Test-Path -LiteralPath $temporary) {
                Remove-Item -LiteralPath $temporary -Recurse -Force
            }
        }
    }

    if (Test-Path -LiteralPath (Join-Path $cache 'objects\info\alternates')) {
        throw "La caché de Rapier depende de objetos externos: $cache"
    }
    $bare = Invoke-Git "--git-dir=$cache" rev-parse --is-bare-repository
    $cached = Invoke-Git "--git-dir=$cache" rev-parse --verify "$base^{commit}"
    if ($bare -ne 'true' -or $cached -ne $base) {
        throw "La caché de Rapier no es válida: $cache"
    }
    Invoke-Git clone --no-hardlinks --no-checkout $cache $fork
    Invoke-Git -C $fork checkout --detach $base
    Invoke-Git -C $fork apply $patch
}

$forkRoot = Invoke-Git -C $fork rev-parse --show-toplevel
if ([IO.Path]::GetFullPath($forkRoot) -ne [IO.Path]::GetFullPath($fork)) {
    throw "El directorio no es un checkout independiente de Rapier: $fork"
}
$actualBase = Invoke-Git -C $fork rev-parse HEAD
if ($actualBase -ne $base) { throw "La base de Rapier no coincide: $actualBase" }
Invoke-Git -C $fork apply --reverse --check $patch
Write-Host 'Rapier: base validada y parche presente. Estado del checkout:'
Invoke-Git -C $fork status --short --untracked-files=all
