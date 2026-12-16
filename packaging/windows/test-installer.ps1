#Requires -Version 7.0
# Exercise NSIS registration and file replacement only on a disposable GitHub runner.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$IsWindows) {
    throw 'Requires a GitHub-hosted Windows runner'
}
$root = Join-Path $env:RUNNER_TEMP 'Guardian acceptance'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SZU Network Guardian'
$profileRoot = Join-Path $env:APPDATA 'szu-net'
$config = Join-Path $profileRoot 'config.toml'
if ((Test-Path $root) -or (Test-Path $key) -or (Test-Path $config)) { throw 'Unexpected existing installation' }
$version = (Get-Content apps/desktop/package.json -Raw | ConvertFrom-Json).version
$setup = (Get-Item "windows-release/SZU Network Guardian_${version}_x64-setup.exe").FullName
# Build a lower NSIS version with a distinct test CLI to verify executable replacement.
$fixtureVersion = '2.0.0-0'
$fixtureConfig = Join-Path $env:RUNNER_TEMP 'fixture.json'
$fixtureSetup = Join-Path $env:RUNNER_TEMP 'fixture.exe'
Push-Location apps/desktop
try {
    $sidecar = (Get-Item 'src-tauri/binaries/szu-net-x86_64-pc-windows-msvc.exe').FullName
    $saved = Join-Path $env:RUNNER_TEMP 'current-cli.exe'
    Copy-Item $sidecar $saved
    $source = Join-Path $env:RUNNER_TEMP 'fixture.rs'
    'fn main() { println!("2.0.0-0"); }' | Set-Content $source
    rustc $source -o $sidecar
    if ($LASTEXITCODE) { throw 'Fixture CLI build failed' }
    $oldHash = (Get-FileHash $sidecar).Hash
    $newHash = (Get-FileHash $saved).Hash
    @{version=$fixtureVersion} | ConvertTo-Json -Depth 4 | Set-Content $fixtureConfig
    pnpm tauri bundle --ci --config src-tauri/bundle.conf.json --config $fixtureConfig --bundles nsis
    if ($LASTEXITCODE) { throw 'Fixture build failed' }
    Move-Item -LiteralPath "src-tauri/target/release/bundle/nsis/SZU Network Guardian_${fixtureVersion}_x64-setup.exe" -Destination $fixtureSetup
} finally { if ($saved -and (Test-Path $saved)) { Copy-Item $saved $sidecar -Force }; Pop-Location }
function Invoke-Setup([string]$File,[string]$Flags) {
    $proc = Start-Process -FilePath $File -WindowStyle Hidden -ArgumentList $Flags -PassThru -Wait
    if ($proc.ExitCode -ne 0) { throw "NSIS failed with exit code $($proc.ExitCode)" }
}
function Assert-Install([string]$Expected) {
    $registered = Get-ItemProperty -LiteralPath $key
    if ($registered.DisplayVersion -ne $Expected -or $registered.InstallLocation.Trim('"') -ne $root) { throw "Wrong registration for $Expected" }
    foreach ($file in 'szu-net.exe','szu-netd.exe','szu-net-desktop.exe','uninstall.exe') {
        if (!(Test-Path -LiteralPath "$root/$file")) { throw "Missing $file" }
    }
    $expectedHash = if ($Expected -eq $fixtureVersion) { $oldHash } else { $newHash }
    if ((Get-FileHash "$root/szu-net.exe").Hash -ne $expectedHash) { throw 'Wrong CLI installed' }
    if ($baseline -and (Get-FileHash $config).Hash -ne $baseline) { throw 'Settings changed' }
    Write-Host "Verified NSIS $Expected"
}
try {
    Invoke-Setup $fixtureSetup "/S /D=$root"
    Assert-Install $fixtureVersion
    Invoke-Setup $setup "/S /UPDATE /D=$root"
    Assert-Install $version
    & "$PSScriptRoot/test-recovery.ps1" -Directory $root
    Set-Content -LiteralPath $config -Value 'auto_guard = false'
    $baseline = (Get-FileHash $config).Hash
    Invoke-Setup $fixtureSetup "/S /UPDATE /D=$root"
    Assert-Install $fixtureVersion
    Invoke-Setup $setup "/S /UPDATE /D=$root"
    Assert-Install $version
} finally {
    if (Test-Path "$root/uninstall.exe") { Invoke-Setup "$root/uninstall.exe" '/S' }
}
if ((Test-Path $key) -or (Get-ChildItem $root -Filter *.exe -ErrorAction SilentlyContinue)) { throw 'Uninstall incomplete' }
if ((Get-FileHash $config).Hash -ne $baseline) { throw 'Uninstall removed settings' }
Write-Host 'PASS registration, upgrade, recovery, rollback, re-upgrade, uninstall and settings retention'
