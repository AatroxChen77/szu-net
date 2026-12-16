#Requires -Version 7.0
# Sign only a reviewed Windows x64 setup file. Private material stays in CurrentUser DPAPI.
[CmdletBinding(DefaultParameterSetName='Sign')]
param(
    [Parameter(Mandatory,ParameterSetName='Initialize')][switch]$Initialize,
    [Parameter(Mandatory,ParameterSetName='Sign')][string]$Installer
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows DPAPI is required' }
$keyDir = Join-Path $env:LOCALAPPDATA 'SZU-Guardian-Signing'
$private = Join-Path $keyDir 'update-v1.dpapi'
$public = Join-Path $PSScriptRoot 'update-v1.pub'
$key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
function Get-PublicPoint {
    $q = $key.ExportParameters($false).Q
    [Convert]::ToBase64String([byte[]](@(4) + $q.X + $q.Y))
}
try {
    if ($Initialize) {
        if ((Test-Path $private) -or (Test-Path $public)) { throw 'Refusing to replace an existing key' }
        New-Item -ItemType Directory -Path $keyDir -Force | Out-Null
        $bytes = $key.ExportPkcs8PrivateKey()
        $sealed = [Security.Cryptography.ProtectedData]::Protect($bytes,$null,'CurrentUser')
        [IO.File]::WriteAllBytes($private,$sealed)
        Set-Content -LiteralPath $public -Encoding ascii -Value (Get-PublicPoint)
        Write-Host 'Created a local user-protected signing key and public verification point'
    } else {
        $path = (Resolve-Path -LiteralPath $Installer).Path
        if ((Split-Path $path -Leaf) -cnotmatch '^SZU-Guardian-([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)-windows-x64-setup\.exe$') { throw 'Unexpected asset name' }
        $version = $Matches[1]
        $bytes = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($private),$null,'CurrentUser')
        $read = 0
        $key.ImportPkcs8PrivateKey($bytes,[ref]$read)
        if ((Get-PublicPoint) -cne (Get-Content -LiteralPath $public -Raw).Trim()) { throw 'Signing key mismatch' }
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        $payload = [Text.Encoding]::ASCII.GetBytes("szu-net/windows-x64/$version/$hash")
        $sig = $key.SignData($payload,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)
        if (!$key.VerifyData($payload,$sig,[Security.Cryptography.HashAlgorithmName]::SHA256)) { throw 'Signature verification failed' }
        [IO.File]::WriteAllBytes("$path.sig",$sig)
        Write-Host "Signed $version for Guardian's update verifier"
    }
} finally {
    if ($bytes) { [Array]::Clear($bytes,0,$bytes.Length) }
    $key.Dispose()
}
