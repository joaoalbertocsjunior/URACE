# install-recommended.ps1 — PowerShell installer for URACE's recommended helper tools.
#
# Windows twin of scripts/install-recommended.sh. Logical parity enforced
# by the script-parity integration test under tests/.
#
# Tools (optional, not required for URACE to run):
#   * serena   — symbol-first code navigation (uvx)
#   * ast-grep — bulk pattern refactor (cargo)
#   * caveman  — terse-voice helper (uvx)
#
# Flags:
#   -SerenaOnly     install only serena
#   -AstGrepOnly    install only ast-grep
#   -CavemanOnly    install only caveman
#
# Exit code is non-zero only when the user asked for a specific tool and the
# install failed. --recommended (no flags) is best-effort.

[CmdletBinding()]
param(
    [switch]$SerenaOnly,
    [switch]$AstGrepOnly,
    [switch]$CavemanOnly
)

$ErrorActionPreference = 'Continue'

function Test-CommandExists {
    param([string]$Name)
    $null -ne (Get-Command $Name -ErrorAction SilentlyContinue)
}

function Check-Prereq {
    param([string]$Bin, [string]$Url)
    if (-not (Test-CommandExists $Bin)) {
        Write-Warning "prerequisite '$Bin' missing — install from $Url"
        return $false
    }
    return $true
}

function Install-IfAbsent {
    param(
        [string]$Bin,
        [string]$Display,
        [string]$Program,
        [string[]]$ProgramArgs
    )
    if (Test-CommandExists $Bin) {
        Write-Host "  [skip] $Display — already installed"
        return $true
    }
    Write-Host "  [install] $Display — $Program $($ProgramArgs -join ' ')"
    & $Program @ProgramArgs
    if ($LASTEXITCODE -eq 0) {
        Write-Host "  [ok]   $Display installed"
        return $true
    }
    Write-Warning "$Display install exited with $LASTEXITCODE"
    return $false
}

function Install-Serena {
    if (-not (Check-Prereq 'uv' 'https://docs.astral.sh/uv/getting-started/installation/')) { return $false }
    return Install-IfAbsent -Bin 'serena' -Display 'serena' -Program 'uvx' -ProgramArgs @('install', 'git+https://github.com/oraios/serena')
}

function Install-AstGrep {
    if (-not (Check-Prereq 'cargo' 'https://rustup.rs')) { return $false }
    return Install-IfAbsent -Bin 'sg' -Display 'ast-grep' -Program 'cargo' -ProgramArgs @('install', 'ast-grep', '--locked')
}

function Install-Caveman {
    if (-not (Check-Prereq 'uv' 'https://docs.astral.sh/uv/getting-started/installation/')) { return $false }
    return Install-IfAbsent -Bin 'caveman' -Display 'caveman' -Program 'uvx' -ProgramArgs @('install', 'caveman')
}

Write-Host 'URACE recommended-tool installer'

$specificRequested = @($SerenaOnly, $AstGrepOnly, $CavemanOnly).Where({ $_ }).Count
$batchFailures = 0
$specificFailure = $false

if ($specificRequested -eq 0) {
    if (-not (Install-Serena))   { $batchFailures++ }
    if (-not (Install-AstGrep))  { $batchFailures++ }
    if (-not (Install-Caveman))  { $batchFailures++ }
} else {
    if ($SerenaOnly  -and -not (Install-Serena))   { $specificFailure = $true }
    if ($AstGrepOnly -and -not (Install-AstGrep))  { $specificFailure = $true }
    if ($CavemanOnly -and -not (Install-Caveman))  { $specificFailure = $true }
}

if ($specificFailure) {
    exit 1
}

if ($batchFailures -gt 0) {
    Write-Host "(batch run: $batchFailures tool(s) failed — see output above)"
}

exit 0
