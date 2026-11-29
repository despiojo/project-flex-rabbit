param(
    [Parameter(Mandatory = $true)]
    [string] $SourceCache
)

$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'prepare-rapier.ps1'
$patch = Join-Path (Get-Location).Path 'friction-harness\solver-final.patch'
$temp = Join-Path ([IO.Path]::GetTempPath()) ("flex-rapier-test-" + [guid]::NewGuid())
$oldLocalAppData = $env:LOCALAPPDATA
$oldConfigCount = $env:GIT_CONFIG_COUNT
$oldConfigKey = $env:GIT_CONFIG_KEY_0
$oldConfigValue = $env:GIT_CONFIG_VALUE_0

function Assert-Git {
    if ($LASTEXITCODE -ne 0) { throw 'Falló la preparación de la prueba Git.' }
}

try {
    $env:LOCALAPPDATA = Join-Path $temp 'localappdata'
    $cache = Join-Path $env:LOCALAPPDATA 'project-flex-rabbit\rapier-v0.36.1.git'
    New-Item -ItemType Directory -Force -Path (Split-Path $cache) | Out-Null
    git clone --bare --no-hardlinks $SourceCache $cache
    Assert-Git
    $env:GIT_CONFIG_COUNT = '1'
    $env:GIT_CONFIG_KEY_0 = 'protocol.https.allow'
    $env:GIT_CONFIG_VALUE_0 = 'never'

    $fixture = Join-Path $temp 'worktree'
    New-Item -ItemType Directory -Force -Path (Join-Path $fixture 'friction-harness') | Out-Null
    Copy-Item -LiteralPath $patch -Destination (Join-Path $fixture 'friction-harness\solver-final.patch')
    git -C $fixture init -q
    Assert-Git

    Push-Location $fixture
    try {
        & $script
        $fork = Join-Path $fixture 'third_party\rapier'
        $marker = Join-Path $fork 'keep-test.txt'
        Set-Content -LiteralPath $marker -Value 'preservar'
        $before = @(git -C $fork status --porcelain --untracked-files=all)
        Assert-Git
        $beforeDiff = @(git -C $fork diff --binary HEAD)
        Assert-Git
        & $script
        $after = @(git -C $fork status --porcelain --untracked-files=all)
        Assert-Git
        $afterDiff = @(git -C $fork diff --binary HEAD)
        Assert-Git
        if (($before -join "`n") -ne ($after -join "`n") -or
            ($beforeDiff -join "`n") -ne ($afterDiff -join "`n") -or
            (Get-Content -LiteralPath $marker) -ne 'preservar') {
            throw 'Reutilizar el checkout modificó su estado.'
        }
        $common = git -C $fork rev-parse --git-common-dir
        Assert-Git
        if ($common -ne '.git') { throw 'El checkout no es independiente.' }

        git -C $fork apply --reverse $patch
        Assert-Git
        $before = @(git -C $fork status --porcelain --untracked-files=all)
        Assert-Git
        $rejected = $false
        try { & $script } catch { $rejected = $_.Exception.Message -like '*apply --reverse --check*' }
        if (-not $rejected) { throw 'Se aceptó un checkout sin parche.' }
        $after = @(git -C $fork status --porcelain --untracked-files=all)
        Assert-Git
        if (($before -join "`n") -ne ($after -join "`n")) {
            throw 'El checkout rechazado fue modificado.'
        }
    } finally {
        Pop-Location
    }

    $otherFixture = Join-Path $temp 'worktree-alternates'
    New-Item -ItemType Directory -Force -Path (Join-Path $otherFixture 'friction-harness') | Out-Null
    Copy-Item -LiteralPath $patch -Destination (Join-Path $otherFixture 'friction-harness\solver-final.patch')
    git -C $otherFixture init -q
    Assert-Git
    [IO.File]::WriteAllText(
        (Join-Path $cache 'objects\info\alternates'),
        "$(Join-Path $SourceCache 'objects')`n",
        [Text.UTF8Encoding]::new($false)
    )
    Push-Location $otherFixture
    try {
        $rejected = $false
        try { & $script } catch { $rejected = $_.Exception.Message -like '*depende de objetos externos*' }
        if (-not $rejected -or (Test-Path 'third_party\rapier')) {
            throw 'Se aceptó una caché con objetos externos.'
        }
    } finally {
        Pop-Location
    }
    Write-Host 'Preparación offline, reutilización y rechazos: correctos.'
} finally {
    $env:LOCALAPPDATA = $oldLocalAppData
    $env:GIT_CONFIG_COUNT = $oldConfigCount
    $env:GIT_CONFIG_KEY_0 = $oldConfigKey
    $env:GIT_CONFIG_VALUE_0 = $oldConfigValue
    if (Test-Path -LiteralPath $temp) {
        Remove-Item -LiteralPath $temp -Recurse -Force
    }
}
