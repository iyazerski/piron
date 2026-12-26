# pi only offers Node.js and Git Bash when it can read an interactive console.
# Keep the parent on Piron's progress pipes and wait for the visible installer.
$ErrorActionPreference = "Stop"
Write-Output "Piron: Downloading pi's Windows installer..."
$dir = Join-Path ([IO.Path]::GetTempPath()) ("piron-pi-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    $script = Join-Path $dir "install.ps1"
    Invoke-WebRequest -UseBasicParsing -TimeoutSec 45 -Uri https://pi.dev/install.ps1 -OutFile $script
    Write-Output "Piron: Follow the prompts in PowerShell..."
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + $script + '"'
    $installer = Start-Process -FilePath "$PSHOME\powershell.exe" -ArgumentList $arguments -WorkingDirectory $dir -Wait -PassThru
    if ($installer.ExitCode -ne 0) {
        throw "pi's installer exited with code $($installer.ExitCode)."
    }
    Write-Output "Piron: Checking pi's version..."
} finally {
    Remove-Item -LiteralPath $dir -Recurse -Force
}
