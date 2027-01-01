#Requires -Version 5.1
<#
.SYNOPSIS
    Downloads, SHA-256 verifies, and launches LunqDebloater (with automatic UAC elevation).

.DESCRIPTION
    One-line launcher (WinUtil-style) for LunqDebloater:
        irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1" | iex

    Downloads the latest Windows x86_64 release binary and SHA256SUMS.txt from GitHub Releases,
    caches it under %LOCALAPPDATA%\LunqDebloater\bin, verifies its SHA-256 checksum, and opens
    LunqDebloater as Administrator (unless -NoElevate is passed).

.PARAMETER CommandArgs
    Optional arguments forwarded directly to lunq-debloater.exe.
    When omitted, lunq-debloater.exe opens its interactive main menu.

.PARAMETER Install
    Adds %LOCALAPPDATA%\LunqDebloater\bin to the current user's PATH and exits (unless CommandArgs are provided).

.PARAMETER NoElevate
    Runs lunq-debloater.exe in the current terminal without requesting UAC elevation (useful for scan/preflight/dry-run).

.PARAMETER ForceDownload
    Re-downloads lunq-debloater.exe even if the cached binary matches SHA256SUMS.txt.

.PARAMETER Version
    Release tag to download (e.g. "v0.4.0"), or "latest" (default).

.EXAMPLE
    irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1" | iex

.EXAMPLE
    & ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -Install

.EXAMPLE
    & ([scriptblock]::Create((irm "https://raw.githubusercontent.com/Lunqasd1337/LunqDebloater/main/scripts/run.ps1"))) -NoElevate -CommandArgs "remove", "--preset", "safe_bloat", "--dry-run"
#>
[CmdletBinding()]
param(
    [string[]]$CommandArgs = @(),
    [switch]$Install,
    [switch]$NoElevate,
    [switch]$ForceDownload,
    [string]$Version = "latest"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function ConvertTo-PsSingleQuoted {
    param([Parameter(Mandatory = $true)][string]$Value)
    return "'" + ($Value -replace "'", "''") + "'"
}

function Get-ExpectedExeSha256 {
    param([Parameter(Mandatory = $true)][string]$SumsUrl)

    $tmpSums = Join-Path ([IO.Path]::GetTempPath()) ("lunq-debloater-sums-" + [Guid]::NewGuid().ToString("N") + ".txt")
    try {
        try {
            Invoke-WebRequest -Uri $SumsUrl -OutFile $tmpSums -UseBasicParsing
        } catch {
            throw "Failed to download SHA256SUMS.txt from '$SumsUrl'. Ensure a GitHub Release exists at https://github.com/Lunqasd1337/LunqDebloater/releases. Details: $($_.Exception.Message)"
        }

        $lines = Get-Content -Path $tmpSums -Encoding Ascii
        foreach ($line in $lines) {
            if ($line -match '^\s*([a-fA-F0-9]{64})\s+\*?lunq-debloater\.exe\s*$') {
                return $Matches[1].ToLowerInvariant()
            }
        }
        throw "Could not find a SHA-256 entry for lunq-debloater.exe in SHA256SUMS.txt."
    } finally {
        if (Test-Path -LiteralPath $tmpSums) {
            Remove-Item -LiteralPath $tmpSums -Force -ErrorAction SilentlyContinue
        }
    }
}

# Ensure TLS 1.2 for Windows PowerShell 5.1
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
}

$arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if (-not [Environment]::Is64BitOperatingSystem -or $arch -ne 'AMD64') {
    throw "LunqDebloater currently ships Windows x86_64 binaries only (detected architecture: $arch)."
}

$repo = "Lunqasd1337/LunqDebloater"
if ($Version -eq "latest") {
    $baseUrl = "https://github.com/$repo/releases/latest/download"
} else {
    $normalizedTag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
    if ($normalizedTag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+([\-+][0-9A-Za-z.\-]+)?$') {
        throw "Invalid Version '$Version'. Expected 'latest' or a semantic release tag such as 'v0.4.0'."
    }
    $baseUrl = "https://github.com/$repo/releases/download/$normalizedTag"
}

$binDir = Join-Path $env:LOCALAPPDATA "LunqDebloater\bin"
$exePath = Join-Path $binDir "lunq-debloater.exe"
New-Item -ItemType Directory -Force -Path $binDir | Out-Null

Write-Host "Checking LunqDebloater release ($Version)..." -ForegroundColor Cyan
$expectedHash = Get-ExpectedExeSha256 -SumsUrl "$baseUrl/SHA256SUMS.txt"

$needsDownload = $ForceDownload.IsPresent -or (-not (Test-Path -LiteralPath $exePath))
if (-not $needsDownload) {
    $cachedHash = (Get-FileHash -LiteralPath $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($cachedHash -ne $expectedHash) {
        $needsDownload = $true
    }
}

if ($needsDownload) {
    $tmpExe = "$exePath.tmp"
    Write-Host "Downloading lunq-debloater.exe..." -ForegroundColor Cyan
    try {
        Invoke-WebRequest -Uri "$baseUrl/lunq-debloater.exe" -OutFile $tmpExe -UseBasicParsing
        $actualHash = (Get-FileHash -LiteralPath $tmpExe -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 checksum mismatch! Expected $expectedHash, got $actualHash."
        }
        Move-Item -LiteralPath $tmpExe -Destination $exePath -Force
        Write-Host "Verified SHA-256: $actualHash" -ForegroundColor Green
    } catch {
        if (Test-Path -LiteralPath $tmpExe) {
            Remove-Item -LiteralPath $tmpExe -Force -ErrorAction SilentlyContinue
        }
        throw
    }
} else {
    Write-Host "Using cached lunq-debloater.exe (SHA-256 verified)." -ForegroundColor Green
}

if ($Install) {
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @($userPath -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    $alreadyInPath = $false
    foreach ($entry in $entries) {
        if ($entry.TrimEnd('\').Equals($binDir.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase)) {
            $alreadyInPath = $true
            break
        }
    }
    if (-not $alreadyInPath) {
        $newUserPath = ($entries + $binDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $newUserPath, "User")
        Write-Host "Added '$binDir' to User PATH." -ForegroundColor Green
    } else {
        Write-Host "'$binDir' is already in User PATH." -ForegroundColor Green
    }

    if ($env:PATH -notlike "*$binDir*") {
        $env:PATH = "$binDir;$env:PATH"
    }

    if ($CommandArgs.Count -eq 0) {
        Write-Host "Installation complete. Run 'lunq-debloater' from any terminal." -ForegroundColor Cyan
        return
    }
}

$isAdmin = Test-IsAdministrator
if ($isAdmin -or $NoElevate) {
    try {
        & $exePath @CommandArgs
    } catch {
        throw "Failed to launch '$exePath'. If Defender or SmartScreen blocked the unsigned binary, see https://github.com/$repo/blob/main/SECURITY.md. Details: $($_.Exception.Message)"
    }
    return
}

Write-Host "Requesting Administrator privileges (UAC)..." -ForegroundColor Yellow
try {
    if ($CommandArgs.Count -eq 0) {
        Start-Process -FilePath $exePath -Verb RunAs
    } else {
        $quotedExe = ConvertTo-PsSingleQuoted -Value $exePath
        $quotedArgs = ($CommandArgs | ForEach-Object { ConvertTo-PsSingleQuoted -Value $_ }) -join ' '
        $commandText = "& $quotedExe $quotedArgs"
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($commandText))
        Start-Process -FilePath "powershell.exe" -ArgumentList @("-NoProfile", "-NoExit", "-EncodedCommand", $encoded) -Verb RunAs
    }
} catch {
    $win32 = if ($_.Exception -is [System.ComponentModel.Win32Exception]) {
        $_.Exception
    } elseif ($_.Exception.InnerException -is [System.ComponentModel.Win32Exception]) {
        $_.Exception.InnerException
    } else {
        $null
    }
    if ($null -ne $win32 -and $win32.NativeErrorCode -eq 1223) {
        Write-Warning "UAC elevation was cancelled by the user. Re-run with -NoElevate for read-only/dry-run commands."
        return
    }
    throw "Failed to start LunqDebloater as Administrator. If Defender or SmartScreen blocked the unsigned binary, see https://github.com/$repo/blob/main/SECURITY.md. Details: $($_.Exception.Message)"
}
