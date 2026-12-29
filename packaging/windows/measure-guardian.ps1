#Requires -Version 7.0
# Read-only sampling. Never starts or resumes the daemon.
param(
    [Parameter(Mandatory)][string]$Directory,
    [ValidateRange(1,1209600)][int]$DurationSeconds = 604800,
    [ValidateRange(1,3600)][int]$IntervalSeconds = 60,
    [switch]$Resume,
    [DateTimeOffset]$UntilUtc,
    [string]$Report = (Join-Path $PWD ("guardian-soak-" + (Get-Date -Format yyyyMMdd-HHmmss) + ".csv"))
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Directory).Path
$cli = Join-Path $root 'szu-net.exe'
$daemon = Join-Path $root 'szu-netd.exe'
if (!(Test-Path -LiteralPath $cli -PathType Leaf)) { throw 'Missing CLI' }
if ($UntilUtc -and $UntilUtc -le [DateTimeOffset]::UtcNow) { return }
if (!$Resume -and (Test-Path -LiteralPath $Report)) { throw 'Use a new report path' }
$clock = [Diagnostics.Stopwatch]::StartNew()
do {
    $process = Get-Process -Name szu-netd -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $daemon } | Select-Object -First 1
    $desktop = Get-Process -Name szu-net-desktop -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq (Join-Path $root 'szu-net-desktop.exe') } | Select-Object -First 1
    $value = $null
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
        version = if ($value.version -cmatch '^[0-9]+[.][0-9]+[.][0-9]+(-[a-z]+[.][0-9]+)?$') { $value.version }
        physical = $value.diagnostics.physical -eq $true
        tunnel = $value.diagnostics.tunnel -eq $true
        campusFallback = $value.diagnostics.campus_fallback -eq $true
        campusPath = if ($value.diagnostics.campus_path -cin 'resolved','virtual','dns','timeout','transport','unknown') { $value.diagnostics.campus_path }
        viaTunnel = $value.diagnostics.via_tunnel -eq $true
        adapterDns = $value.diagnostics.adapter_dns -eq $true
        systemDns = $value.diagnostics.system_dns -eq $true
        fakeIp = $value.diagnostics.fake -eq $true
        recent = $value.diagnostics.recent -eq $true
        primary = if ($value.diagnostics.primary -cin 'ok','dns','timeout','transport','srun','portal','redirect','response','skipped') { $value.diagnostics.primary }
        secondary = if ($value.diagnostics.secondary -cin 'ok','dns','timeout','transport','srun','portal','redirect','response','skipped') { $value.diagnostics.secondary }
        retry = if ($value.diagnostics.retry -cin 'ok','dns','timeout','transport','srun','portal','redirect','response','skipped') { $value.diagnostics.retry }
        session = if ($value.diagnostics.session -cin 'online','offline','skipped','unknown','conflict','unverified','limited','verified','mismatch') { $value.diagnostics.session }
        desktopId = $desktop.Id
        desktopPrivateBytes = $desktop.PrivateMemorySize64
        desktopHandles = $desktop.HandleCount
        desktopCpuSeconds = $desktop.CPU
        processId = $process.Id
        privateBytes = $process.PrivateMemorySize64
        workingSet = $process.WorkingSet64
        handles = $process.HandleCount
        cpuSeconds = $process.CPU
    } | Export-Csv -LiteralPath $Report -Append -Encoding utf8
    $remaining = $DurationSeconds - $clock.Elapsed.TotalSeconds
    if ($UntilUtc) { $remaining = [Math]::Min($remaining, ($UntilUtc - [DateTimeOffset]::UtcNow).TotalSeconds) }
    if ($remaining -gt 0) { Start-Sleep -Milliseconds ([int](1000 * [Math]::Min([double]$IntervalSeconds, $remaining))) }
} while ($clock.Elapsed.TotalSeconds -lt $DurationSeconds -and (!$UntilUtc -or [DateTimeOffset]::UtcNow -lt $UntilUtc))
Write-Host "Saved $Report"
