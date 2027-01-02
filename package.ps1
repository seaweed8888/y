[CmdletBinding()]
param([switch]$WinGet)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
$out = Join-Path $PSScriptRoot 'out'
$entries = [ordered]@{
    'y-windows/LICENSE' = 'LICENSE'
    'y-windows/README.md' = 'README.md'
    'y-windows/out/y.exe' = 'out/YHook.exe'
    'y-windows/out/y-desktop.exe' = 'out/Y.exe'
}
if (!$WinGet) {
    foreach ($agent in 'codex', 'claude') {
        foreach ($skill in Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot "skills/$agent") -Directory) {
            $entries["skills/$agent/$($skill.Name)/SKILL.md"] = "skills/$agent/$($skill.Name)/SKILL.md"
        }
    }
    $entries['y-windows/setup.ps1'] = 'setup.ps1'
}
foreach ($source in $entries.Values) {
    if (!(Test-Path -LiteralPath (Join-Path $PSScriptRoot $source) -PathType Leaf)) {
        throw "Missing $source. Run build.ps1 from the repository before packaging."
    }
}

$destination = Join-Path $out $(if ($WinGet) { 'Y-Windows-WinGet.zip' } else { 'Y-Windows.zip' })
$temp = Join-Path $out ('y-package-' + [Guid]::NewGuid().ToString('N') + '.tmp')
try {
    $archive = [IO.Compression.ZipFile]::Open($temp, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($entry in $entries.GetEnumerator()) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $archive, (Join-Path $PSScriptRoot $entry.Value), $entry.Key, [IO.Compression.CompressionLevel]::Optimal
            )
        }
    } finally {
        $archive.Dispose()
    }
    if ([IO.File]::Exists($destination)) {
        Move-Item -LiteralPath $temp -Destination $destination -Force
    } else {
        [IO.File]::Move($temp, $destination)
    }
} finally {
    if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) }
}
Write-Output "Packaged $destination"
