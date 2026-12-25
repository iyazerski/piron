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

$manifest = Get-Content -Raw assets/windows/msix/AppxManifest.xml
$manifest.Replace("@VERSION@", $packageVersion.ToString()) | Set-Content -Encoding utf8NoBOM "$stage/AppxManifest.xml"

$sdk = "${env:ProgramFiles(x86)}/Windows Kits/10/bin"
$makeappx = Get-Item "$sdk/10.*/x64/makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$makeappx) { throw "Install the Windows SDK to build Piron.msix" }
& $makeappx.FullName pack /o /d $stage /p target/Piron.msix
