#Requires -Version 7.0
# Assemble only the files on the distribution list. Never archive a working tree.
param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$version = (Get-Content -LiteralPath (Join-Path $root 'apps/desktop/package.json') -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') { throw 'Invalid package version' }
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") { throw 'Tag does not match package version' }
$release = Join-Path $root 'apps/desktop/src-tauri/target/release'
$cli = Join-Path $root 'target/release/szu-net.exe'
$cliVersion = & $cli version --json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $cliVersion.version -ne $version) { throw 'CLI version mismatch' }
$setup = "SZU Network Guardian_${version}_x64-setup.exe"
$installer = Join-Path $release "bundle/nsis/$setup"
if (!(Test-Path -LiteralPath $installer -PathType Leaf)) { throw "Missing $setup" }
$output = [IO.Path]::GetFullPath($OutputDirectory, $PWD.Path)
if (Test-Path -LiteralPath $output) { throw 'Choose a new output directory to avoid mixing releases' }
$files = [ordered]@{
    'szu-net-desktop.exe' = Join-Path $release 'szu-net-desktop.exe'
    'szu-net.exe' = $cli
    'szu-netd.exe' = Join-Path $root 'target/release/szu-netd.exe'
    'memory-trend.ps1' = Join-Path $PSScriptRoot 'memory-trend.ps1'
    'measure-guardian.ps1' = Join-Path $PSScriptRoot 'measure-guardian.ps1'
}
$loader = Join-Path $release 'WebView2Loader.dll'
if (Test-Path -LiteralPath $loader) { $files['WebView2Loader.dll'] = $loader }
foreach ($name in 'README.md','README_zh.md','README_v1.md','README_v1_zh.md','LICENSE','CHANGELOG.md','assets/guardian-v2.png','packaging/linux/README.md','packaging/windows/README.md','apps/desktop/README.md','.github/workflows/guardian.yml') {
    $files[$name] = Join-Path $root $name
}
foreach ($source in $files.Values) {
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing file $source" }
}
New-Item -ItemType Directory -Path $output | Out-Null
$archive = Join-Path $output "SZU-Guardian-$version-windows-x64.zip"
$zip = [IO.Compression.ZipFile]::Open($archive, 'Create')
try {
    foreach ($item in $files.GetEnumerator()) {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $item.Value, $item.Key) | Out-Null
    }
} finally { $zip.Dispose() }
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected package contents' }
    foreach ($entry in $zip.Entries) {
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $files[$entry.FullName]).Hash) {
                throw "Archive verification failed for $($entry.FullName)"
            }
        } finally { $stream.Dispose() }
    }
} finally { $zip.Dispose() }
Copy-Item -LiteralPath $installer -Destination (Join-Path $output "SZU-Guardian-$version-windows-x64-setup.exe")
Get-ChildItem -LiteralPath $output -File | Get-FileHash -Algorithm SHA256 |
    ForEach-Object { $_.Hash.ToLowerInvariant() + '  ' + (Split-Path $_.Path -Leaf) } |
    Set-Content -LiteralPath (Join-Path $output 'SHA256SUMS') -Encoding ascii
Write-Host "Verified $($files.Count) portable files for Guardian $version"
