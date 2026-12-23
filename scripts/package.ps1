# Native Windows release packaging. Never launches the GUI or accesses a monitor.
[CmdletBinding()]
param(
    [string]$Out = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'),
    [ValidateSet('installer', 'zip')]
    [string]$Format = 'installer',
    [string]$Icon,
    [ValidateSet('stable', 'dev')]
    [string]$Channel = 'stable',
    [string]$AppVersion,
    [string]$Build,
    [string]$SignIdentity,
    [switch]$DryRun,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($Help) {
    Write-Host @'
Usage: .\scripts\package.ps1 [options]
  -Out DIR               Output directory (default: <repo>\dist)
  -Format installer|zip  Per-user Inno Setup installer + portable ZIP (default),
                         or portable ZIP only
  -Icon PATH             Square PNG passed to nsh package
                         (default: packaging\icon\app-icon-square.png)
  -Channel stable|dev    Update channel the app follows (default: stable)
  -AppVersion VERSION    Package version (default: nsh.json's); stable must equal it,
                         dev needs X.Y.Z-dev.N
  -Build N               Build number (default: nsh.json's)
  -SignIdentity SUBJECT  Authenticode certificate subject for signtool.exe
  -DryRun                Print every step without builds, tool/host requirements
                         or output writes
  -Help                  Show this help

Run on Windows with Windows PowerShell 5.1 or PowerShell 7+, cargo and nsh 0.11.0.
Installers need Inno Setup 6 (iscc.exe); signing also needs signtool.exe.
MONCONTROL_TIMESTAMP_URL overrides http://timestamp.digicert.com for signing.
Only the offline CLI catalog is smoke-tested; the GUI and hardware are never used.
Also writes the self-update archive NAME-VERSION-windows-ARCH.zip for nsh update-manifest.
From Git Bash, scripts/package.sh windows delegates to this script.
'@
    exit 0
}

if (-not $DryRun -and $env:OS -ne 'Windows_NT') {
    throw 'Windows packaging requires a Windows host; use -DryRun to preview elsewhere.'
}

$buildOverride = $Build
$root = Split-Path -Parent $PSScriptRoot
$appDir = Join-Path $root 'crates/moncontrol-app'
$metadata = Get-Content -LiteralPath (Join-Path $appDir 'nsh.json') -Raw | ConvertFrom-Json
$name = [string]$metadata.name
$appId = [string]$metadata.id
$version = [string]$metadata.version
$build = [string]$metadata.build
$coreVersion = $version
if ($name -notmatch '^[a-zA-Z0-9_-]+$') { throw 'Invalid nsh name.' }
if ($appId -notmatch '^[a-zA-Z0-9.-]+$') { throw 'Invalid nsh id.' }
if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Expected a numeric x.y.z version.' }
if ($build -notmatch '^[0-9]+$') { throw 'Invalid nsh build.' }

function Get-ManifestVersion {
    param([string]$Path)
    # Parse only explicit release metadata in [package], not dependency versions.
    $manifest = Get-Content -LiteralPath $Path -Raw
    $package = [regex]::Match($manifest, '(?ms)^\[package\]\s*\r?\n(.*?)(?=^\[|\z)')
    $match = [regex]::Match($package.Groups[1].Value, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw "Missing explicit package version in $Path" }
    return $match.Groups[1].Value
}

foreach ($manifest in @(
    (Join-Path $appDir 'Cargo.toml'),
    (Join-Path $root 'crates/moncontrol-cli/Cargo.toml')
)) {
    if ((Get-ManifestVersion $manifest) -ne $version) {
        throw "Version in $manifest does not match nsh.json ($version)."
    }
}
if ($Channel -eq 'dev') {
    $devVersion = [regex]::Match([string]$AppVersion, '^([0-9]+\.[0-9]+\.[0-9]+)-dev\.[0-9]+$')
    if (-not $devVersion.Success) { throw 'The dev channel needs -AppVersion X.Y.Z-dev.N.' }
    $version = $AppVersion
    $coreVersion = $devVersion.Groups[1].Value
}
elseif ($AppVersion -and $AppVersion -ne $version) {
    throw "A stable package's version must be nsh.json's ($version), not $AppVersion."
}
if ($buildOverride) {
    if ($buildOverride -notmatch '^[1-9][0-9]*$') { throw "Invalid -Build: $buildOverride" }
    $build = $buildOverride
}

$architecture = $env:PROCESSOR_ARCHITECTURE
if (-not $architecture) {
    $architecture = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
}
switch ($architecture.ToLowerInvariant()) {
    'arm64' { $arch = 'arm64'; $rustArch = 'aarch64' }
    'amd64' { $arch = 'x86_64'; $rustArch = 'x86_64' }
    'x64' { $arch = 'x86_64'; $rustArch = 'x86_64' }
    'x86_64' { $arch = 'x86_64'; $rustArch = 'x86_64' }
    default { throw "Unsupported host architecture: $architecture" }
}
# Keep both builds native and the CLI lookup consistent with the artifact name.
if ($env:CARGO_BUILD_TARGET) { throw 'Unset CARGO_BUILD_TARGET for native packaging.' }

$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
if (-not $Icon) { $Icon = Join-Path $root 'packaging\icon\app-icon-square.png' }
if ($Icon) {
    $Icon = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Icon)
    if (-not (Test-Path -LiteralPath $Icon -PathType Leaf)) { throw "Icon does not exist: $Icon" }
    if ([System.IO.Path]::GetExtension($Icon) -ine '.png') { throw 'Icon must be PNG.' }
}
$cliTargetDir = $env:CARGO_TARGET_DIR
if (-not $cliTargetDir) { $cliTargetDir = Join-Path $root 'target' }
if (-not [System.IO.Path]::IsPathRooted($cliTargetDir)) {
    $cliTargetDir = Join-Path $root $cliTargetDir
}
$cli = Join-Path ([System.IO.Path]::GetFullPath($cliTargetDir)) 'release/moncontrol.exe'

$tools = @('cargo', 'nsh')
if ($Format -eq 'installer') { $tools += 'iscc.exe' }
if ($SignIdentity) { $tools += 'signtool.exe' }
if (-not $DryRun) {
    foreach ($tool in $tools) {
        if (-not (Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
            throw "Required tool not found: $tool"
        }
    }
}

function Invoke-PackageStep {
    param([string]$Description, [scriptblock]$Action)
    Write-Host "+ $Description"
    if (-not $DryRun) { & $Action }
}

function Invoke-PackageCommand {
    param([string]$Command, [string[]]$Arguments, [string]$Directory)
    $quoted = @($Arguments | ForEach-Object { "'" + $_.Replace("'", "''") + "'" })
    $description = "$Command " + ($quoted -join ' ')
    if ($Directory) { $description = "(in '$Directory') $description" }
    Write-Host "+ $description"
    if ($DryRun) { return }
    if ($Directory) { Push-Location -LiteralPath $Directory }
    try {
        & $Command @Arguments
        if ($LASTEXITCODE -ne 0) { throw "$Command failed with exit code $LASTEXITCODE." }
    }
    finally {
        if ($Directory) { Pop-Location }
    }
}

$timestampUrl = 'http://timestamp.digicert.com'
if ($env:MONCONTROL_TIMESTAMP_URL) { $timestampUrl = $env:MONCONTROL_TIMESTAMP_URL }
function Sign-Artifact {
    param([string]$Path)
    if ($SignIdentity) {
        Invoke-PackageCommand -Command 'signtool.exe' -Arguments @(
            'sign', '/a', '/fd', 'SHA256', '/td', 'SHA256',
            '/tr', $timestampUrl, '/n', $SignIdentity, $Path
        )
    }
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ('moncontrol-package-' + [guid]::NewGuid().ToString('N'))
$nshOut = Join-Path $stage 'nsh'
$bundle = Join-Path $nshOut $name
$bin = Join-Path $bundle 'bin'
$stagedCli = Join-Path $bin 'moncontrol.exe'
$appExe = Join-Path $bundle "$name.exe"
$base = "$name-$version-$build-windows-$arch"
$updateArchive = "$name-$version-windows-$rustArch.zip"
$artifacts = @("$base-portable.zip", $updateArchive)
$previousChannel = $env:MONCONTROL_UPDATE_CHANNEL
$utf8NoBom = New-Object System.Text.UTF8Encoding -ArgumentList $false

try {
    Invoke-PackageStep "New-Item -ItemType Directory: $stage" {
        New-Item -ItemType Directory -Path $stage | Out-Null
    }
    Invoke-PackageStep "New-Item -ItemType Directory -Force: $Out" {
        New-Item -ItemType Directory -Path $Out -Force | Out-Null
    }
    Invoke-PackageCommand -Directory $root -Command 'cargo' -Arguments @(
        'build', '--release', '--locked', '-p', 'moncontrol-cli'
    )
    $nshArguments = @('package', '--target', 'windows', '--app-version', $version, '--build', $build, '-o', $nshOut)
    if ($Icon) { $nshArguments += @('--icon', $Icon) }
    $updateChannel = ''
    if ($Channel -eq 'dev') { $updateChannel = 'dev' }
    Invoke-PackageStep "`$env:MONCONTROL_UPDATE_CHANNEL = '$updateChannel'" {
        $env:MONCONTROL_UPDATE_CHANNEL = $updateChannel
    }
    Invoke-PackageCommand -Directory $appDir -Command 'nsh' -Arguments $nshArguments

    Invoke-PackageStep "New-Item -ItemType Directory -Force: $bin" {
        if (-not (Test-Path -LiteralPath $appExe -PathType Leaf)) {
            throw "NSH did not produce the expected app: $appExe"
        }
        New-Item -ItemType Directory -Path $bin -Force | Out-Null
    }
    Invoke-PackageStep "Copy-Item -Force: $cli -> $stagedCli" {
        Copy-Item -LiteralPath $cli -Destination $stagedCli -Force
    }
    Invoke-PackageStep "& '$stagedCli' settings --json | Out-Null (offline catalog only)" {
        & $stagedCli settings --json | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Offline CLI smoke test failed with exit code $LASTEXITCODE." }
    }
    Sign-Artifact $stagedCli
    Sign-Artifact $appExe

    $zip = Join-Path $Out "$base-portable.zip"
    Invoke-PackageStep "Compress-Archive -LiteralPath '$bundle' -DestinationPath '$zip' -Force" {
        Compress-Archive -LiteralPath $bundle -DestinationPath $zip -Force
    }
    $update = Join-Path $Out $updateArchive
    Invoke-PackageStep "ZipFile.CreateFromDirectory('$bundle', '$update', includeBaseDirectory)" {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        if (Test-Path -LiteralPath $update) { Remove-Item -LiteralPath $update -Force }
        [System.IO.Compression.ZipFile]::CreateFromDirectory(
            $bundle, $update, [System.IO.Compression.CompressionLevel]::Optimal, $true
        )
    }
    if ($Format -eq 'installer') {
        $template = Join-Path $root 'packaging/windows/moncontrol.iss.in'
        $installerScript = Join-Path $stage 'moncontrol.iss'
        Invoke-PackageStep "Render $template -> $installerScript (literal token replacements)" {
            $installer = Get-Content -LiteralPath $template -Raw
            $installer = $installer.Replace('@NAME@', $name)
            $installer = $installer.Replace('@ID@', $appId)
            $installer = $installer.Replace('@VERSION@', $version)
            $installer = $installer.Replace('@CORE_VERSION@', $coreVersion)
            $installer = $installer.Replace('@BUILD@', $build)
            $installer = $installer.Replace('@SOURCE@', $bundle)
            $installer = $installer.Replace('@OUT@', $Out)
            $installer = $installer.Replace('@BASE@', "$base-setup")
            # Inno Setup recognizes the BOM, including for non-ASCII Windows paths.
            [System.IO.File]::WriteAllText($installerScript, $installer, [System.Text.Encoding]::UTF8)
        }
        Invoke-PackageCommand -Command 'iscc.exe' -Arguments @($installerScript)
        Sign-Artifact (Join-Path $Out "$base-setup.exe")
        $artifacts += "$base-setup.exe"
    }

    $sums = Join-Path $Out 'SHA256SUMS'
    Invoke-PackageStep "Get-FileHash -Algorithm SHA256 -> $sums (UTF-8 without BOM, LF)" {
        $lines = foreach ($artifact in $artifacts) {
            (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $Out $artifact)).Hash.ToLowerInvariant() + "  " + $artifact
        }
        [System.IO.File]::WriteAllText($sums, (($lines -join "`n") + "`n"), $utf8NoBom)
    }
    Write-Host "package: $name $version ($build), windows/$Format, $Channel channel -> $Out"
}
finally {
    $env:MONCONTROL_UPDATE_CHANNEL = $previousChannel
    Invoke-PackageStep "Remove-Item -Recurse -Force: $stage" {
        if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    }
}
