<#
.SYNOPSIS
    Unified NanoDock Windows x64 build & installer packaging pipeline.

.DESCRIPTION
    Builds tray_tap.dll, nanosearch-svc.exe, nanodock-bridge.exe, nanodock-tools.exe,
    and nanodock-app (branded as NanoDock.exe with embedded icon, version info, and
    embedded tray_tap.dll), compiles the single Inno Setup Windows installer
    (NanoDock-<version>-x64-Setup.exe), packages the portable zip, and generates
    SHA256SUMS.txt + RELEASE_NOTES.md + latest.json in dist/.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File packaging\windows\build-release.ps1
    powershell -ExecutionPolicy Bypass -File packaging\windows\build-release.ps1 -Version v0.3.2
    powershell -ExecutionPolicy Bypass -File packaging\windows\build-release.ps1 -Profile shell-only
    powershell -ExecutionPolicy Bypass -File packaging\windows\build-release.ps1 -SkipBuild -BinDir rune-mac-shell\target\release-verify\release
#>
[CmdletBinding()]
param(
    [string]$Version = "",
    [ValidateSet("full", "shell-only")]
    [string]$Profile = "full",
    [string]$TargetDir = "target\release-verify",
    [string]$TargetTriple = "",
    [string]$BinDir = "",
    [string]$OutputDir = "dist",
    [switch]$SkipBuild,
    [switch]$PortableOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$WorkspaceRoot = Join-Path $RepoRoot "rune-mac-shell"
$IssScript = Join-Path $PSScriptRoot "NanoDock.iss"

function Get-WorkspaceVersion {
    param([string]$CargoTomlPath)
    $content = Get-Content -Path $CargoTomlPath -Raw -Encoding utf8
    if ($content -match '(?m)^\s*version\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    throw "Failed to parse workspace version from $CargoTomlPath"
}

function Resolve-CargoPrefix {
    $cfgPath = Join-Path $env:USERPROFILE ".cargo\config.toml"
    if (Test-Path $cfgPath) {
        $cfg = Get-Content -Path $cfgPath -Raw -ErrorAction SilentlyContinue
        if ($cfg -match '(?m)^\s*gc\s*=') {
            return @("gc")
        }
    }
    return @()
}

function Get-LockedShellExePaths {
    $paths = @()
    try {
        $procs = Get-CimInstance Win32_Process -Filter "Name='shell-app.exe' OR Name='nanodock-app.exe' OR Name='nanodock-tools.exe' OR Name='NanoDock.exe'" -ErrorAction SilentlyContinue
        foreach ($p in $procs) {
            if (-not [string]::IsNullOrWhiteSpace($p.ExecutablePath)) {
                $paths += $p.ExecutablePath.ToLowerInvariant()
            }
        }
    } catch {
        # Best-effort lock detection only.
    }
    return $paths
}

function Resolve-BuildTargetSlot {
    param(
        [string]$BaseTargetDir,
        [string]$RequestedTriple
    )
    $absTargetDir = if ([System.IO.Path]::IsPathRooted($BaseTargetDir)) {
        $BaseTargetDir
    } else {
        Join-Path $WorkspaceRoot $BaseTargetDir
    }

    if (-not [string]::IsNullOrWhiteSpace($RequestedTriple)) {
        return @{
            TargetDir = $BaseTargetDir
            Triple    = $RequestedTriple
            BinDir    = Join-Path $absTargetDir "$RequestedTriple\release"
        }
    }

    $locked = Get-LockedShellExePaths
    $defaultAppExe = (Join-Path $absTargetDir "release\nanodock-app.exe").ToLowerInvariant()
    $defaultToolsExe = (Join-Path $absTargetDir "release\nanodock-tools.exe").ToLowerInvariant()
    if ((-not ($locked -contains $defaultAppExe)) -and (-not ($locked -contains $defaultToolsExe))) {
        return @{
            TargetDir = $BaseTargetDir
            Triple    = ""
            BinDir    = Join-Path $absTargetDir "release"
        }
    }

    $tripleAppExe = (Join-Path $absTargetDir "x86_64-pc-windows-msvc\release\nanodock-app.exe").ToLowerInvariant()
    $tripleToolsExe = (Join-Path $absTargetDir "x86_64-pc-windows-msvc\release\nanodock-tools.exe").ToLowerInvariant()
    if ((-not ($locked -contains $tripleAppExe)) -and (-not ($locked -contains $tripleToolsExe))) {
        Write-Host "[NanoDock] Default release slot is locked by a running instance; switching to x86_64-pc-windows-msvc slot." -ForegroundColor Yellow
        return @{
            TargetDir = $BaseTargetDir
            Triple    = "x86_64-pc-windows-msvc"
            BinDir    = Join-Path $absTargetDir "x86_64-pc-windows-msvc\release"
        }
    }

    $altTargetDir = "target\release-pack"
    $absAlt = Join-Path $WorkspaceRoot $altTargetDir
    Write-Host "[NanoDock] Both release-verify slots are locked; using $altTargetDir." -ForegroundColor Yellow
    return @{
        TargetDir = $altTargetDir
        Triple    = ""
        BinDir    = Join-Path $absAlt "release"
    }
}

function Find-IsccExe {
    if (-not [string]::IsNullOrWhiteSpace($env:ISCC_PATH) -and (Test-Path $env:ISCC_PATH)) {
        return (Resolve-Path $env:ISCC_PATH).Path
    }
    $cmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 7\ISCC.exe"),
        "C:\Program Files\Inno Setup 7\ISCC.exe"
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) {
            return $c
        }
    }
    return $null
}

$workspaceVersion = Get-WorkspaceVersion -CargoTomlPath (Join-Path $WorkspaceRoot "Cargo.toml")
$rawVersion = if (-not [string]::IsNullOrWhiteSpace($Version)) { $Version.Trim() } else { "v$workspaceVersion" }
$safeLabel = ($rawVersion -replace '[^A-Za-z0-9._-]', '-')
if ([string]::IsNullOrWhiteSpace($safeLabel)) {
    $safeLabel = "v$workspaceVersion"
}

$numericVersion = if ($rawVersion -match '(\d+\.\d+\.\d+)') { $Matches[1] } else { $workspaceVersion }

Write-Host "=== NanoDock Release Packaging ===" -ForegroundColor Cyan
Write-Host "Product        : NanoDock"
Write-Host "Version Label  : $safeLabel (numeric: $numericVersion)"
Write-Host "Shell Profile  : $Profile (with out-of-process nanodock-tools.exe)"

if (-not $SkipBuild) {
    $prepareScript = Join-Path $RepoRoot "scripts\prepare-rune-submodule.ps1"
    if (Test-Path $prepareScript) {
        & $prepareScript
        if ($LASTEXITCODE -ne 0) {
            throw "prepare-rune-submodule.ps1 failed with exit code $LASTEXITCODE"
        }
    }

    $slot = Resolve-BuildTargetSlot -BaseTargetDir $TargetDir -RequestedTriple $TargetTriple
    $resolvedBinDir = $slot.BinDir
    $cargoPrefix = Resolve-CargoPrefix

    Push-Location $WorkspaceRoot
    try {
        $commonArgs = @()
        $commonArgs += $cargoPrefix
        $commonArgs += @("build", "--release", "--target-dir", $slot.TargetDir)
        if (-not [string]::IsNullOrWhiteSpace($slot.Triple)) {
            $commonArgs += @("--target", $slot.Triple)
        }

        Write-Host "[1/7] Building tray-tap-dll..." -ForegroundColor Cyan
        & cargo @commonArgs -p tray-tap-dll
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build tray-tap-dll failed with exit code $LASTEXITCODE"
        }

        $dllPath = (Resolve-Path (Join-Path $resolvedBinDir "tray_tap.dll")).Path
        $env:RUNE_EMBED_TRAY_TAP_DLL_PATH = $dllPath

        Write-Host "[2/7] Building nanosearch-svc.exe (privileged read-only NTFS/USN service)..." -ForegroundColor Cyan
        & cargo @commonArgs -p nanosearch-svc
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build nanosearch-svc failed with exit code $LASTEXITCODE"
        }

        Write-Host "[3/7] Building nanodock-bridge.exe (NanoIsland AI/CLI hook bridge)..." -ForegroundColor Cyan
        & cargo @commonArgs -p nanodock-bridge
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build nanodock-bridge failed with exit code $LASTEXITCODE"
        }

        Write-Host "[4/7] Building nanodock-tools.exe (on-demand out-of-process tool suite)..." -ForegroundColor Cyan
        & cargo @commonArgs -p nanodock-tools
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build nanodock-tools failed with exit code $LASTEXITCODE"
        }

        Write-Host "[5/7] Building nanodock-app (NanoDock.exe, --no-default-features --features $Profile)..." -ForegroundColor Cyan
        & cargo @commonArgs -p nanodock-app --no-default-features --features $Profile
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build nanodock-app failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
} else {
    if (-not [string]::IsNullOrWhiteSpace($BinDir)) {
        $resolvedBinDir = if ([System.IO.Path]::IsPathRooted($BinDir)) {
            $BinDir
        } else {
            Join-Path $RepoRoot $BinDir
        }
    } else {
        $slot = Resolve-BuildTargetSlot -BaseTargetDir $TargetDir -RequestedTriple $TargetTriple
        $resolvedBinDir = $slot.BinDir
    }
    Write-Host "[1-2/4] Skipping Cargo build; using binaries from $resolvedBinDir" -ForegroundColor Yellow
}

$exeSrc = Join-Path $resolvedBinDir "nanodock-app.exe"
if (-not (Test-Path $exeSrc)) {
    throw "Missing compiled binary: $exeSrc"
}
$toolsSrc = Join-Path $resolvedBinDir "nanodock-tools.exe"
if (-not (Test-Path $toolsSrc)) {
    throw "Missing compiled binary: $toolsSrc"
}

$absOutputDir = if ([System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir
} else {
    Join-Path $RepoRoot $OutputDir
}

if (Test-Path $absOutputDir) {
    Remove-Item -Recurse -Force $absOutputDir
}
New-Item -ItemType Directory -Force -Path $absOutputDir | Out-Null

$stageDir = Join-Path $absOutputDir "_stage_nanodock"
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

Write-Host "[6/7] Staging NanoDock payload (NanoDock.exe + nanodock-tools.exe + nanosearch-svc.exe + nanodock-bridge.exe)..." -ForegroundColor Cyan
Copy-Item -Path $exeSrc -Destination (Join-Path $stageDir "NanoDock.exe") -Force
Copy-Item -Path $toolsSrc -Destination (Join-Path $stageDir "nanodock-tools.exe") -Force
$svcSrc = Join-Path $resolvedBinDir "nanosearch-svc.exe"
if (Test-Path $svcSrc) {
    Copy-Item -Path $svcSrc -Destination (Join-Path $stageDir "nanosearch-svc.exe") -Force
}
$bridgeSrc = Join-Path $resolvedBinDir "nanodock-bridge.exe"
if (-not (Test-Path $bridgeSrc)) {
    throw "Missing compiled binary: $bridgeSrc"
}
Copy-Item -Path $bridgeSrc -Destination (Join-Path $stageDir "nanodock-bridge.exe") -Force
foreach ($doc in @("README.md", "README.zh-CN.md", "CHANGELOG.md", "LICENSE")) {
    $docSrc = Join-Path $RepoRoot $doc
    if (-not (Test-Path $docSrc)) {
        throw "Missing required documentation file: $docSrc"
    }
    Copy-Item -Path $docSrc -Destination $stageDir -Force
}

$versionedZip = Join-Path $absOutputDir "NanoDock-$safeLabel-x64-portable.zip"
$latestZip = Join-Path $absOutputDir "NanoDock-x64-portable.zip"
Compress-Archive -Path "$stageDir\*" -DestinationPath $versionedZip -CompressionLevel Optimal
Copy-Item -Path $versionedZip -Destination $latestZip -Force

$artifactsToHash = [System.Collections.Generic.List[string]]::new()

if (-not $PortableOnly) {
    $iscc = Find-IsccExe
    if (-not $iscc) {
        throw "Inno Setup compiler (ISCC.exe) not found. Install Inno Setup 6 or set `$env:ISCC_PATH."
    }

    $setupBase = "NanoDock-$safeLabel-x64-Setup"
    Write-Host "[7/7] Compiling Windows installer ($setupBase.exe) with $iscc..." -ForegroundColor Cyan
    & $iscc `
        "/DMyAppVersion=$numericVersion" `
        "/DMyAppVersionLabel=$safeLabel" `
        "/DMyStageDir=$stageDir" `
        "/DMyOutputDir=$absOutputDir" `
        "/DMyOutputBaseFilename=$setupBase" `
        $IssScript
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }

    $versionedSetup = Join-Path $absOutputDir "$setupBase.exe"
    $latestSetup = Join-Path $absOutputDir "NanoDock-x64-Setup.exe"
    if (-not (Test-Path $versionedSetup)) {
        throw "Expected installer was not produced: $versionedSetup"
    }
    Copy-Item -Path $versionedSetup -Destination $latestSetup -Force
    $artifactsToHash.Add($versionedSetup)
    $artifactsToHash.Add($latestSetup)
}

$artifactsToHash.Add($versionedZip)
$artifactsToHash.Add($latestZip)

Remove-Item -Recurse -Force $stageDir

$sumsPath = Join-Path $absOutputDir "SHA256SUMS.txt"
$artifactHashes = @{}
$sumLines = $artifactsToHash | ForEach-Object {
    $hash = (Get-FileHash -Path $_ -Algorithm SHA256).Hash.ToLowerInvariant()
    $name = [System.IO.Path]::GetFileName($_)
    $artifactHashes[$name] = $hash
    "$hash  $name"
}
Set-Content -Path $sumsPath -Value $sumLines -Encoding ascii

$notesPath = Join-Path $absOutputDir "RELEASE_NOTES.md"
$notesBody = $null
$changelogPath = Join-Path $RepoRoot "CHANGELOG.md"
if (Test-Path $changelogPath) {
    $clLines = Get-Content -Path $changelogPath -Encoding utf8
    $escapedVer = [regex]::Escape($rawVersion)
    $escapedNum = [regex]::Escape($numericVersion)
    $startIdx = -1
    for ($idx = 0; $idx -lt $clLines.Count; $idx++) {
        if ($clLines[$idx] -match "^## \[($escapedVer|v?$escapedNum)\]") {
            $startIdx = $idx
            break
        }
    }
    if ($startIdx -ge 0) {
        $section = [System.Collections.Generic.List[string]]::new()
        for ($idx = $startIdx + 1; $idx -lt $clLines.Count; $idx++) {
            if ($clLines[$idx] -match '^## \[') { break }
            $section.Add($clLines[$idx])
        }
        while ($section.Count -gt 0 -and ([string]::IsNullOrWhiteSpace($section[$section.Count - 1]) -or $section[$section.Count - 1].Trim() -eq '---')) {
            $section.RemoveAt($section.Count - 1)
        }
        $notesBody = ($section -join "`n").Trim()
    }
}
if ([string]::IsNullOrWhiteSpace($notesBody)) {
    $notesBody = "NanoDock $safeLabel release build for Windows 11 x64.`n`nSee [CHANGELOG.md](CHANGELOG.md) for detailed release notes."
}
Set-Content -Path $notesPath -Value $notesBody -Encoding utf8

# Generate machine-readable auto-update manifest (dist/latest.json) for NanoDock built-in updater.
$repoSlug = if (-not [string]::IsNullOrWhiteSpace($env:GITHUB_REPOSITORY)) {
    $env:GITHUB_REPOSITORY
} else {
    "DimoADE/NanoDock"
}
$releaseBaseUrl = "https://github.com/$repoSlug/releases/download/$safeLabel"
$portableName = [System.IO.Path]::GetFileName($versionedZip)
$portableObj = [ordered]@{
    filename        = $portableName
    latest_filename = "NanoDock-x64-portable.zip"
    url             = "$releaseBaseUrl/$portableName"
    sha256          = $artifactHashes[$portableName]
    size_bytes      = (Get-Item -Path $versionedZip).Length
}

$installerObj = $null
if (-not $PortableOnly -and $versionedSetup -and (Test-Path $versionedSetup)) {
    $setupName = [System.IO.Path]::GetFileName($versionedSetup)
    $installerObj = [ordered]@{
        filename        = $setupName
        latest_filename = "NanoDock-x64-Setup.exe"
        url             = "$releaseBaseUrl/$setupName"
        sha256          = $artifactHashes[$setupName]
        size_bytes      = (Get-Item -Path $versionedSetup).Length
    }
}

$manifestObj = [ordered]@{
    schema_version = 1
    version        = $numericVersion
    tag            = $safeLabel
    published_at   = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    release_url    = "https://github.com/$repoSlug/releases/tag/$safeLabel"
    notes          = $notesBody
    installer      = $installerObj
    portable       = $portableObj
}
$manifestPath = Join-Path $absOutputDir "latest.json"
$manifestJson = $manifestObj | ConvertTo-Json -Depth 5
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($manifestPath, $manifestJson + "`n", $utf8NoBom)

Write-Host ""
Write-Host "=== NanoDock Release Artifacts Ready ===" -ForegroundColor Green
Get-ChildItem -Path $absOutputDir -File | Sort-Object Name | ForEach-Object {
    $mb = [Math]::Round($_.Length / 1MB, 2)
    Write-Host ("  {0,-40} {1,12:N0} B ({2,6:N2} MB)" -f $_.Name, $_.Length, $mb)
}
