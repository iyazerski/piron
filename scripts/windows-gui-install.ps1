# Piron owns the MCP configuration. Don't connect any other agents or run a demo.
$ErrorActionPreference = 'Stop'
switch ($env:PIRON_GUI_INSTALL) {
    'browse' {
        $script = Invoke-RestMethod -UseBasicParsing -TimeoutSec 45 -Uri https://opencode.ai/browse/install.ps1
        & ([scriptblock]::Create($script)) --no-setup
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }
    'cua-driver' {
        $script = Invoke-RestMethod -UseBasicParsing -TimeoutSec 45 -Uri https://cua.ai/driver/install.ps1
        & ([scriptblock]::Create($script)) -NoConnect -NoTest
    }
    default { throw 'Unknown GUI tool.' }
}
