param(
    [string]$ExePath = (Join-Path $PSScriptRoot "..\app\build\windows\x64\runner\Release\aether_app.exe"),
    [int]$SettleSeconds = 4,
    [string]$DbPath = ""
)
$ErrorActionPreference = "Stop"
if (-not (Test-Path $ExePath)) {
    throw "Release binary not found at $ExePath. Run 'flutter build windows --release' first."
}

$sw = [System.Diagnostics.Stopwatch]::StartNew()
if ($DbPath -ne "") {
    $proc = Start-Process -FilePath $ExePath -ArgumentList "--db=$DbPath" -PassThru
} else {
    $proc = Start-Process -FilePath $ExePath -PassThru
}
$windowReadyMs = $null
while ($sw.Elapsed.TotalSeconds -lt 15) {
    $proc.Refresh()
    if ($proc.HasExited) {
        throw "Process exited prematurely with code $($proc.ExitCode)"
    }
    if ($proc.MainWindowHandle -ne 0) {
        $windowReadyMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        break
    }
    Start-Sleep -Milliseconds 15
}

Start-Sleep -Seconds $SettleSeconds
$proc.Refresh()
$wsMb = [math]::Round($proc.WorkingSet64 / 1MB, 2)
$privMb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 2)
$peakWsMb = [math]::Round($proc.PeakWorkingSet64 / 1MB, 2)

Write-Host "Binary:          $ExePath"
Write-Host "Window ready:    $windowReadyMs ms"
Write-Host "Idle WorkingSet: $wsMb MB"
Write-Host "Idle PrivateMem: $privMb MB"
Write-Host "Peak WorkingSet: $peakWsMb MB"

if (-not $proc.HasExited) {
    $proc.CloseMainWindow() | Out-Null
    if (-not $proc.WaitForExit(3000)) {
        $proc.Kill()
    }
}
