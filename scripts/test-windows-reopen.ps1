param([Parameter(Mandatory)][string]$App, [switch]$Hidden)

$ErrorActionPreference = "Stop"
$previousState = $env:PIRON_DIR
$env:PIRON_DIR = Join-Path ([IO.Path]::GetTempPath()) ("piron-reopen-" + [Guid]::NewGuid())
$first = $null
$second = $null
$stderr = Join-Path $env:PIRON_DIR "app.stderr"

# MainWindowHandle can switch to an untitled helper after Piron's window closes.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class PironReopenWindow {
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    private static extern bool PostMessageW(IntPtr window, uint message, UIntPtr wParam, IntPtr lParam);

    public static IntPtr Find(int processId) {
        IntPtr window = IntPtr.Zero;
        while ((window = FindWindowExW(IntPtr.Zero, window, null, "Piron")) != IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == (uint)processId && IsWindowVisible(window)) return window;
        }
        return IntPtr.Zero;
    }

    public static bool Close(IntPtr window) {
        return PostMessageW(window, 0x0010, UIntPtr.Zero, IntPtr.Zero);
    }
}
'@

function Wait-For([scriptblock]$Condition, [string]$Failure) {
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    do {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    throw $Failure
}

try {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    New-Item -ItemType Directory -Path $env:PIRON_DIR | Out-Null
    $options = @{}
    if ($Hidden) { $options.ArgumentList = "--hidden" }
    $first = Start-Process $App @options -RedirectStandardError $stderr -PassThru
    # Windows PowerShell needs a retained process handle to read ExitCode after a crash.
    $null = $first.Handle
    if (!$first.WaitForInputIdle(30000)) { throw "The app did not finish starting its message loop" }
    if ($Hidden) {
        if ([PironReopenWindow]::Find($first.Id) -ne [IntPtr]::Zero) {
            throw "Startup showed the main window"
        }
        $second = Start-Process $App -PassThru
        if (!$second.WaitForExit(30000) -or $second.ExitCode -ne 0) {
            throw "Couldn't open the hidden instance"
        }
        $second.Dispose()
        $second = $null
    }
    Wait-For {
        $first.Refresh()
        if ($first.HasExited) { throw "First launch exited with $($first.ExitCode)" }
        [PironReopenWindow]::Find($first.Id) -ne [IntPtr]::Zero
    } "The main window didn't open"
    Write-Output "First window: $($timer.ElapsedMilliseconds) ms, PID $($first.Id), handle $([PironReopenWindow]::Find($first.Id)), title Piron"

    for ($cycle = 1; $cycle -le 3; $cycle++) {
        $window = [PironReopenWindow]::Find($first.Id)
        if ($window -eq [IntPtr]::Zero -or ![PironReopenWindow]::Close($window)) {
            throw "Couldn't send the close request to Piron's window"
        }
        Wait-For {
            $first.Refresh()
            if ($first.HasExited) { throw "Closing the window ended the app" }
            [PironReopenWindow]::Find($first.Id) -eq [IntPtr]::Zero
        } "The main window didn't close"

        $timer.Restart()
        $second = Start-Process $App -PassThru
        if (!$second.WaitForExit(30000)) { throw "A second app instance stayed running" }
        $second.WaitForExit()
        if ($second.ExitCode -ne 0) { throw "The second launch exited with $($second.ExitCode)" }
        Wait-For {
            $first.Refresh()
            if ($first.HasExited) { throw "The original app exited during reopen" }
            [PironReopenWindow]::Find($first.Id) -ne [IntPtr]::Zero
        } "Launching again didn't restore the original app's window"
        Write-Output "Reopen cycle ${cycle}: $($timer.ElapsedMilliseconds) ms, original PID $($first.Id)"
        $second.Dispose()
        $second = $null
    }
} catch {
    if ($null -ne $first) {
        $first.Refresh()
        if ($first.HasExited) {
            Write-Output "App at failure: PID $($first.Id), exit code $($first.ExitCode)"
        } else {
            Write-Output "Window at failure: PID $($first.Id), visible Piron handle $([PironReopenWindow]::Find($first.Id)), .NET candidate handle $($first.MainWindowHandle), title $($first.MainWindowTitle), responding $($first.Responding)"
        }
    }
    # Piron redirects stderr to app.log once it claims the instance.
    foreach ($log in @($stderr, (Join-Path $env:PIRON_DIR "app.log"))) {
        if (Test-Path $log) { Get-Content $log -Tail 120 }
    }
    throw
} finally {
    foreach ($process in @($second, $first)) {
        if ($null -ne $process) {
            if (!$process.HasExited) {
                & taskkill.exe /PID $process.Id /T /F | Out-Null
                $process.WaitForExit()
            }
            $process.Dispose()
        }
    }
    Remove-Item -Recurse -Force $env:PIRON_DIR -ErrorAction SilentlyContinue
    $env:PIRON_DIR = $previousState
}
