#Requires -Version 7.0
# Read-only sampling. Never starts or resumes the daemon.
param(
    [Parameter(Mandatory)][string]$Directory,
    [ValidateRange(1,1209600)][int]$DurationSeconds = 604800,
    [ValidateRange(1,3600)][int]$IntervalSeconds = 60,
    [string]$Report = (Join-Path $PWD ("guardian-soak-" + (Get-Date -Format yyyyMMdd-HHmmss) + ".csv"))
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Directory).Path
$cli = Join-Path $root 'szu-net.exe'
$daemon = Join-Path $root 'szu-netd.exe'
if (!(Test-Path -LiteralPath $cli -PathType Leaf)) { throw 'Missing CLI' }
if (Test-Path -LiteralPath $Report) { throw 'Use a new report path' }
$clock = [Diagnostics.Stopwatch]::StartNew()
do {
    $process = Get-Process -Name szu-netd -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $daemon } | Select-Object -First 1
    $state = 'Missing'
    $active = $false
    $latency = $null
    $age = $null
    if ($process) {
        $state = 'Unavailable'
        try {
            $raw = & $cli status --json 2>$null
            if ($LASTEXITCODE -eq 0) {
                $value = $raw | ConvertFrom-Json
                if ($value.state -cmatch '^[A-Za-z]{1,32}$') { $state = $value.state }
                $active = [bool]$value.active
                $latency = [Nullable[long]]$value.latency_ms
                if ($value.last_check) {
                    $age = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - [long]$value.last_check
                }
            }
        } catch { $state = 'Unavailable' }
    }
    [pscustomobject]@{
        utc = [DateTimeOffset]::UtcNow.ToString('o')
        state = $state
        active = $active
        lastCheckAgeSec = $age
        latencyMs = $latency
        processId = $process.Id
        privateBytes = $process.PrivateMemorySize64
        workingSet = $process.WorkingSet64
        handles = $process.HandleCount
        cpuSeconds = $process.CPU
    } | Export-Csv -LiteralPath $Report -Append -Encoding utf8
    $remaining = $DurationSeconds - $clock.Elapsed.TotalSeconds
    if ($remaining -gt 0) { Start-Sleep -Milliseconds ([int](1000 * [Math]::Min([double]$IntervalSeconds, $remaining))) }
} while ($clock.Elapsed.TotalSeconds -lt $DurationSeconds)
Write-Host "Saved $Report"
