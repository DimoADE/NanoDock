<#
.SYNOPSIS
    Verifies the rune submodule checkout and idempotently applies vendor-rune-perf.patch.

.DESCRIPTION
    Shared dependency preparation script used by local builds, packaging/windows/build-release.ps1,
    GitHub Actions CI (.github/workflows/ci.yml), and Release (.github/workflows/release.yml)
    so fresh checkouts, daily builds, and releases always build against the exact same rune tree.

.PARAMETER InitSubmodules
    When set, automatically runs `git submodule update --init --recursive` if the rune submodule
    checkout is missing.
#>
[CmdletBinding()]
param(
    [switch]$InitSubmodules
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$RuneDir = Join-Path $RepoRoot "rune-mac-shell\vendor\rune"
$RuneCargoToml = Join-Path $RuneDir "crates\rune\Cargo.toml"
$PatchFile = Join-Path $RepoRoot "vendor-rune-perf.patch"

if (-not (Test-Path $RuneCargoToml)) {
    if ($InitSubmodules) {
        Write-Host "[NanoDock] Initializing git submodules..." -ForegroundColor Cyan
        git -C $RepoRoot submodule update --init --recursive
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to initialize git submodules (exit code $LASTEXITCODE)."
        }
    }
    if (-not (Test-Path $RuneCargoToml)) {
        throw "Missing rune submodule checkout at '$RuneDir'. Run 'git submodule update --init --recursive' or re-run with -InitSubmodules."
    }
}

if (Test-Path $PatchFile) {
    $patchPath = (Resolve-Path $PatchFile).Path

    # Check whether the patch is already applied (reverse check succeeds cleanly).
    git -C $RuneDir apply --reverse --check $patchPath 2>$null
    if ($LASTEXITCODE -eq 0) {
        Write-Host "[NanoDock] vendor-rune-perf.patch is already applied to rune submodule." -ForegroundColor DarkGray
        exit 0
    }

    git -C $RuneDir apply --check $patchPath
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to verify vendor-rune-perf.patch against '$RuneDir'."
    }
    git -C $RuneDir apply $patchPath
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to apply vendor-rune-perf.patch to '$RuneDir'."
    }
    Write-Host "[NanoDock] Applied vendor-rune-perf.patch to rune submodule." -ForegroundColor Green
} else {
    Write-Host "[NanoDock] No vendor-rune-perf.patch found; rune submodule is ready." -ForegroundColor DarkGray
}
