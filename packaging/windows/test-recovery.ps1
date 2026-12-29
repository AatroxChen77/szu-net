# Run only against a freshly staged build on an unconfigured Windows profile.
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Directory).Path
$cli = Join-Path $root 'szu-net.exe'
$desktop = Join-Path $root 'szu-net-desktop.exe'
$daemon = Join-Path $root 'szu-netd.exe'
foreach ($path in $cli, $daemon, $desktop) {
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing $path" }
}
if ((Test-Path (Join-Path $env:APPDATA 'szu-net/config.toml')) -or
    (Get-Process -Name szu-netd,szu-net-desktop -ErrorAction SilentlyContinue)) {
    throw 'Use an unconfigured Windows profile without a running Guardian v2 instance.'
}
function Get-TestMonitor {
    Get-Process -Name szu-net -ErrorAction SilentlyContinue | Where-Object {
        $_.Path -eq $cli -and $_.CommandLine -match 'watch-desktop'
    }
}
function Get-TestDaemon {
    Get-Process -Name szu-netd -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $daemon }
}
function Wait-TestDaemon {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 300
        if ($app.HasExited) { throw 'Desktop exited unexpectedly' }
        $process = @(Get-TestDaemon)
        if ($process.Count -eq 1) {
            $result = & $cli status --json 2>$null
            if ($LASTEXITCODE -eq 0) {
                $state = $result | ConvertFrom-Json
                if ($state.state -ne 'Paused' -or $state.configured -or $state.active) {
                    throw 'Background process must be paused and unconfigured'
                }
                Write-Host "Paused daemon $($process[0].Id) ready after $($timer.ElapsedMilliseconds) ms"
                return $process[0]
            }
        }
    } while ($timer.Elapsed.TotalSeconds -lt 35)
    throw 'Daemon did not become ready'
}
$app = Start-Process -WindowStyle Hidden -FilePath $desktop -WorkingDirectory $root -PassThru
try {
    $first = Wait-TestDaemon
    if ($first.HasExited -or $first.Path -ne $daemon) { throw 'Unexpected daemon path' }
    $csv = Join-Path ([IO.Path]::GetTempPath()) ("guardian-test-" + [guid]::NewGuid() + ".csv")
    try {
        & "$PSScriptRoot/measure-guardian.ps1" -Directory $root -Report $csv -DurationSeconds 1
        & "$PSScriptRoot/measure-guardian.ps1" -Directory $root -Report $csv -DurationSeconds 1 -Resume
        $rows = @(Import-Csv -LiteralPath $csv)
        $runs = @(& "$PSScriptRoot/memory-trend.ps1" -Report $csv)
        if ($runs.Count -ne 2 -or $runs[0].Samples -ne $rows.Count) { throw 'Memory trend grouping failed' }
        if ($rows.Count -lt 2 -or $rows[0].state -ne 'Paused' -or !$rows[0].desktopId -or !$rows[0].version -or
            ($rows[0].PSObject.Properties.Name -match 'username|password|network_id|detail')) { throw 'Unexpected soak data' }
    } finally { Remove-Item -LiteralPath $csv -ErrorAction SilentlyContinue }
    $first.Kill()
    if (!$first.WaitForExit(5000)) { throw 'Test daemon did not exit' }
    $second = Wait-TestDaemon
    if ($first.Id -eq $second.Id) { throw 'Expected a new daemon' }
    # A second unexpected exit exercises backoff with the WebView hidden.
    if ($second.HasExited -or $second.Path -ne $daemon) { throw 'Unexpected replacement daemon' }
    $second.Kill()
    if (!$second.WaitForExit(5000)) { throw 'Replacement daemon did not exit' }
    $third = Wait-TestDaemon
    if ($second.Id -eq $third.Id) { throw 'Expected a second recovery' }
    1..25 | ForEach-Object {
        $status = & $cli status --json | ConvertFrom-Json
        if ($status.state -ne 'Paused' -or $status.last_check -or $status.active) {
            throw 'Unexpected network activity or unavailable daemon'
        }
    }
    if (@(Get-TestDaemon).Count -ne 1) { throw 'Expected exactly one daemon' }
    $monitors = @(Get-TestMonitor)
    if ($monitors.Count -ne 1) { throw 'Expected one desktop monitor' }
    $oldId = $app.Id
    $app.Kill()
    $third.Kill()
    if (!$app.WaitForExit(5000) -or !$third.WaitForExit(5000)) { throw 'Test pair did not exit' }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 300
        $pair = @(Get-Process -Name szu-net-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $desktop })
    } while (!$pair.Count -and $timer.Elapsed.TotalSeconds -lt 30)
    if ($pair.Count -ne 1 -or $pair[0].Id -eq $oldId) { throw 'Desktop did not recover' }
    $app = $pair[0]
    $fourth = Wait-TestDaemon
    if ($fourth.Id -eq $third.Id -or @(Get-TestMonitor).Count -ne 1) { throw 'Recovery did not restore the pair and its monitor' }
    $journal = Join-Path $env:LOCALAPPDATA 'org.szu-net.guardian/lifecycle.log'
    if (!(Select-String -LiteralPath $journal -SimpleMatch "desktop-unexpected desktop=$oldId ")) { throw 'Missing exit diagnostics' }
    Write-Host 'PASS Windows desktop and daemon recovery, exit diagnostics and 25 IPC checks'
} finally {
    foreach ($monitor in @(Get-TestMonitor)) {
        if (!$monitor.HasExited) { $monitor.Kill(); $monitor.WaitForExit() }
    }
    if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    if (Get-TestDaemon) { & $cli shutdown --json | Out-Null }
    Get-TestDaemon | Wait-Process -Timeout 10
}
