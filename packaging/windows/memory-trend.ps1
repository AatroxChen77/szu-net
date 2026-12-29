#Requires -Version 7.0
# Analyze private bytes without combining separate process lifetimes.
param([Parameter(Mandatory)][string]$Report)
$ErrorActionPreference = 'Stop'
$rows = @(Import-Csv -LiteralPath $Report)
function Write-MemoryTrend($Run, $Role) {
    if (!$Run.Count) { return }
    $span = ($Run[-1].Time - $Run[0].Time).TotalHours
    $window = [int][math]::Max(1, [math]::Min(60, [math]::Floor($Run.Count / 4)))
    $head = ($Run[0..($window-1)] | Measure-Object Bytes -Average).Average
    $tail = ($Run[(-$window)..-1] | Measure-Object Bytes -Average).Average
    [pscustomobject]@{
        Role = $Role
        ProcessId = $Run[0].Id
        First = $Run[0].Time.ToLocalTime().ToString('s')
        Hours = [math]::Round($span, 2)
        Samples = $Run.Count
        WindowSamples = $window
        FirstMiB = [math]::Round($head / 1MB, 2)
        LastMiB = [math]::Round($tail / 1MB, 2)
        PeakMiB = [math]::Round(($Run | Measure-Object Bytes -Maximum).Maximum / 1MB, 2)
        HandleDelta = $Run[-1].Handles - $Run[0].Handles
    }
}
foreach ($role in 'daemon','desktop') {
    $run = [Collections.Generic.List[object]]::new()
    foreach ($row in $rows) {
        $processId, $bytes, $handles = if ($role -eq 'daemon') {
            $row.processId, $row.privateBytes, $row.handles
        } else {
            $row.desktopId, $row.desktopPrivateBytes, $row.desktopHandles
        }
        $at = [datetimeoffset]::Parse($row.utc)
        if ($run.Count -and ($run[-1].Id -ne $processId -or $at -le $run[-1].Time -or !$bytes)) {
            Write-MemoryTrend $run $role
            $run.Clear()
        }
        if ($processId -and $bytes) {
            $run.Add([pscustomobject]@{Time=$at; Id=$processId; Bytes=[long]$bytes; Handles=[int]$handles})
        }
    }
    Write-MemoryTrend $run $role
}
