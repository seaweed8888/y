[CmdletBinding()]
param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$out = Join-Path $root 'out'
$cargo = [IO.File]::ReadAllText((Join-Path $root 'Cargo.toml'))
if ($cargo -notmatch ('(?m)^version = "' + [regex]::Escape($Version) + '"\r?$')) {
    throw "Release version $Version does not match Cargo.toml."
}
& (Join-Path $root 'package.ps1')
& (Join-Path $root 'package.ps1') -WinGet
$wingetAsset = 'Y-Windows-WinGet.zip'
$wingetHash = (Get-FileHash -LiteralPath (Join-Path $out $wingetAsset) -Algorithm SHA256).Hash
$asset = 'Y-Windows.zip'
$hash = (Get-FileHash -LiteralPath (Join-Path $out $asset) -Algorithm SHA256).Hash
$repo = 'https://github.com/seaweed8888/y'
$url = "$repo/releases/download/v$Version/$asset"
$wingetUrl = "$repo/releases/download/v$Version/$wingetAsset"
$encoding = [Text.UTF8Encoding]::new($false)

$scoop = [ordered]@{
    version = $Version
    description = 'Windows tray app and CLI for Codex and Claude Code approvals'
    homepage = $repo
    license = 'MIT'
    architecture = @{
        '64bit' = @{
            url = $url
            hash = $hash.ToLowerInvariant()
        }
    }
    extract_dir = 'y-windows'
    bin = @(
        @('out\y.exe','y'),
        @('out\y-desktop.exe','y-desktop')
    )
    notes = 'Run y codex or y claude to start the Y wrapper. Run y setup codex or y setup claude to opt in to agent hooks.'
}
[IO.File]::WriteAllText((Join-Path $out 'y-windows.json'), ($scoop | ConvertTo-Json -Depth 10) + "`n", $encoding)

$manifestDir = Join-Path $out "winget\$Version"
[IO.Directory]::CreateDirectory($manifestDir) | Out-Null
$identifier = 'Seaweed8888.Y'
$manifestVersion = '1.9.0'
$versionYaml = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.1.9.0.schema.json
PackageIdentifier: $identifier
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $manifestVersion
"@
$installer = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.1.9.0.schema.json
PackageIdentifier: $identifier
PackageVersion: $Version
InstallerType: zip
NestedInstallerType: portable
NestedInstallerFiles:
  - RelativeFilePath: y-windows/out/y.exe
    PortableCommandAlias: y
  - RelativeFilePath: y-windows/out/y-desktop.exe
    PortableCommandAlias: y-desktop
MinimumOSVersion: 10.0.22000.0
Installers:
  - Architecture: x64
    InstallerUrl: $wingetUrl
    InstallerSha256: $wingetHash
ManifestType: installer
ManifestVersion: $manifestVersion
"@
$locale = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.1.9.0.schema.json
PackageIdentifier: $identifier
PackageVersion: $Version
PackageLocale: en-US
Publisher: seaweed8888
PublisherUrl: https://github.com/seaweed8888
PackageName: Y for Windows
PackageUrl: $repo
License: MIT
LicenseUrl: $repo/blob/main/LICENSE
ShortDescription: Windows tray app and CLI for Codex and Claude Code approvals
ManifestType: defaultLocale
ManifestVersion: $manifestVersion
"@
foreach ($file in @(
    @{ Name = "$identifier.yaml"; Content = $versionYaml },
    @{ Name = "$identifier.installer.yaml"; Content = $installer },
    @{ Name = "$identifier.locale.en-US.yaml"; Content = $locale }
)) {
    [IO.File]::WriteAllText((Join-Path $manifestDir $file.Name), $file.Content + "`n", $encoding)
}
Compress-Archive -LiteralPath @(
    (Join-Path $manifestDir "$identifier.yaml"),
    (Join-Path $manifestDir "$identifier.installer.yaml"),
    (Join-Path $manifestDir "$identifier.locale.en-US.yaml")
) -DestinationPath (Join-Path $out 'Y-WinGet.zip') -Force
Write-Output "Created Scoop and WinGet manifests for v$Version."
