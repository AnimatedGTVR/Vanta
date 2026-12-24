# Installs the Vanta toolchain on Windows (x86-64).
#
# From an extracted release archive:
#     powershell -ExecutionPolicy Bypass -File .\install.ps1
# Or download a release, verify its SHA-256 checksum and install it:
#     irm https://raw.githubusercontent.com/AnimatedGTVR/Vanta/main/scripts/install.ps1 | iex
#
# Options (environment variables):
#     VANTA_VERSION   release to download (default: 0.1.0)
#     VANTA_PREFIX    install directory (default: %LOCALAPPDATA%\Programs\Vanta)
#
# The script copies files and adds <prefix>\bin to the user PATH. It runs no
# code from the archive.
$ErrorActionPreference = 'Stop'

$Version = if ($env:VANTA_VERSION) { $env:VANTA_VERSION } else { '0.1.0' }
$Prefix = if ($env:VANTA_PREFIX) { $env:VANTA_PREFIX } else { Join-Path $env:LOCALAPPDATA 'Programs\Vanta' }
$Repo = 'https://github.com/AnimatedGTVR/Vanta'
$Target = 'x86_64-windows'

if (-not [Environment]::Is64BitOperatingSystem) { throw 'Vanta requires 64-bit Windows.' }

$Here = if ($PSScriptRoot) { $PSScriptRoot } else { $null }
$Temp = $null
if ($Here -and (Test-Path (Join-Path $Here 'bin\vanta.exe')) -and (Test-Path (Join-Path $Here 'stdlib'))) {
    $Source = $Here
} else {
    $Temp = Join-Path ([IO.Path]::GetTempPath()) ("vanta-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $Temp | Out-Null
    $Archive = "vanta-$Version-$Target.zip"
    Write-Host "Downloading Vanta $Version for $Target"
    Invoke-WebRequest -UseBasicParsing -Uri "$Repo/releases/download/v$Version/$Archive" -OutFile (Join-Path $Temp $Archive)
    Invoke-WebRequest -UseBasicParsing -Uri "$Repo/releases/download/v$Version/SHA256SUMS" -OutFile (Join-Path $Temp 'SHA256SUMS')
    $Line = Get-Content (Join-Path $Temp 'SHA256SUMS') | Where-Object { $_ -match "\s\*?$([Regex]::Escape($Archive))$" } | Select-Object -First 1
    if (-not $Line) { throw "SHA256SUMS has no entry for $Archive" }
    $Expected = ($Line -split '\s+')[0].ToLower()
    $Actual = (Get-FileHash -Algorithm SHA256 (Join-Path $Temp $Archive)).Hash.ToLower()
    if ($Expected -ne $Actual) { throw "checksum verification failed for $Archive" }
    Write-Host 'Checksum verified'
    Expand-Archive -Path (Join-Path $Temp $Archive) -DestinationPath $Temp
    $Source = Join-Path $Temp "vanta-$Version-$Target"
}

Write-Host "Installing to $Prefix"
if (Test-Path $Prefix) { Remove-Item -Recurse -Force $Prefix }
New-Item -ItemType Directory -Path $Prefix | Out-Null
Copy-Item -Recurse -Path (Join-Path $Source '*') -Destination $Prefix
if ($Temp) { Remove-Item -Recurse -Force $Temp }

$Bin = Join-Path $Prefix 'bin'
$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not (($UserPath -split ';') -contains $Bin)) {
    [Environment]::SetEnvironmentVariable('Path', ($(if ($UserPath) { "$UserPath;" } else { '' }) + $Bin), 'User')
    Write-Host "Added $Bin to your user PATH (open a new terminal to use it)."
}
& (Join-Path $Bin 'vanta.exe') version
if (-not (Get-Command gcc -ErrorAction SilentlyContinue) -and -not (Get-Command clang -ErrorAction SilentlyContinue)) {
    Write-Host 'Vanta needs a C compiler: install MinGW-w64 GCC (for example `winget install BrechtSanders.WinLibs.POSIX.UCRT`) or LLVM (`winget install LLVM.LLVM`).'
}
Write-Host 'Done. Try: vanta new hello; cd hello; vanta run'
