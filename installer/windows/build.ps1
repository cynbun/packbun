# Builds the release programs and the Windows installer.
# Usage (from anywhere): powershell -ExecutionPolicy Bypass -File installer\windows\build.ps1
# Output in dist\: packbun-<version>-setup.exe, packbun-<version>-portable.zip
# and SHA256SUMS.txt

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = (Resolve-Path (Join-Path $here '..\..')).Path
Set-Location $root

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Building packbun $version"

# Keep this PC's paths (and with them the user name) out of the programs.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    "--remap-path-prefix=$cargoHome=cargo"
    "--remap-path-prefix=$rustup=rustup"
    "--remap-path-prefix=$root=src"
) -join [char]0x1f
cargo build --release --bins
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
foreach ($name in 'packbun.exe', 'packbun-gui.exe') {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Join-Path $root "target\release\$name")))
    foreach ($p in $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/')) {
        if ($text.IndexOf($p, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$name contains a path from this PC" }
    }
}

$candidates = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
)
$iscc = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
}
if (-not $iscc) {
    throw 'Inno Setup 6 (ISCC.exe) not found. Install it with: winget install JRSoftware.InnoSetup'
}

New-Item -ItemType Directory -Force -Path (Join-Path $root 'dist') | Out-Null
& $iscc "/DAppVersion=$version" (Join-Path $here 'packbun.iss')
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }

# The portable zip: both programs and a portable.txt that keeps everything in that folder.
$setup = "packbun-$version-setup.exe"
$zip = "packbun-$version-portable.zip"
$stage = Join-Path $root 'dist\portable'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item 'target\release\packbun.exe', 'target\release\packbun-gui.exe', 'README.md', 'LICENSE' $stage
[IO.File]::WriteAllText((Join-Path $stage 'portable.txt'), "While this file is here, Packbun keeps its settings and cache in packbun-data next to it.`r`n")
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath (Join-Path $root "dist\$zip") -Force
Remove-Item $stage -Recurse -Force

# LF, so sha256sum -c reads it on Linux too.
$sums = foreach ($f in $setup, $zip) {
    (Get-FileHash -Algorithm SHA256 (Join-Path $root "dist\$f")).Hash.ToLowerInvariant() + "  $f`n"
}
[IO.File]::WriteAllText((Join-Path $root 'dist\SHA256SUMS.txt'), ($sums -join ''))
Write-Host "Done: dist\$setup, dist\$zip"
