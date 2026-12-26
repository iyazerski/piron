# Build an unsigned package for Partner Center, not for direct installation.
param(
    [Parameter(Mandatory)][version]$Version,
    [ValidateSet("release", "debug")][string]$BuildProfile = "release"
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/.."

# Store versions must start above zero and leave the revision for Microsoft.
# Offset every major so 1.0.0 still upgrades 0.x packages.
$packageVersion = [version]::new($Version.Major + 1, $Version.Minor, $Version.Build, 0)
$stage = "target/msix"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory "$stage/Assets", "$stage/wsl" | Out-Null
Copy-Item "target/$BuildProfile/piron.exe" "$stage/Piron.exe"
Copy-Item -Recurse target/pi "$stage/pi"
Copy-Item LICENSE, THIRD_PARTY_LICENSES.md $stage
Copy-Item "assets/windows/msix/*.png" "$stage/Assets"
foreach ($arch in "x86_64", "aarch64") {
    Copy-Item "target/wsl/piron-engine-linux-$arch.tar.gz" "$stage/wsl"
}

# Use the same attested Sten release as scripts/sten.sh, without the model.
$archive = "target/v0.2.0-sten-windows-x64.zip"
if (!(Test-Path $archive)) {
    curl.exe -fsSL --retry 3 "https://github.com/iyazerski/sten/releases/download/v0.2.0/sten-windows-x64.zip" -o $archive
}
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne "12c1632dc450445f0506308fce20613fe0aefe2137795b88685d7565dfe494a9") {
    throw "Unexpected checksum for $archive"
}
Expand-Archive $archive -DestinationPath target/sten-windows -Force
Copy-Item target/sten-windows/sten.exe $stage
Copy-Item target/sten-windows/NOTICES.txt "$stage/sten-notices.txt"

$manifest = Get-Content -Raw assets/windows/msix/AppxManifest.xml
$manifest.Replace("@VERSION@", $packageVersion.ToString()) | Set-Content -Encoding utf8NoBOM "$stage/AppxManifest.xml"

$sdk = "${env:ProgramFiles(x86)}/Windows Kits/10/bin"
$makeappx = Get-Item "$sdk/10.*/x64/makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$makeappx) { throw "Install the Windows SDK to build Piron.msix" }
& $makeappx.FullName pack /o /d $stage /p target/Piron.msix
