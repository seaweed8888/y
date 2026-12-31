$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'out'
$test = Join-Path $out ('wrapper-cli-test-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($test) | Out-Null
[IO.File]::WriteAllLines((Join-Path $test 'codex.cmd'), @(
    '@echo off'
    'powershell.exe -NoProfile -File "%Y_TEST_CODEX_FIXTURE%" %*'
))

function Test-YWrapper([string]$Label, [string]$Cli, [string]$Arguments = 'codex', [string]$Path) {
    $Cli = (Resolve-Path -LiteralPath $Cli).Path
    $priorPath = $env:Path
    if (!$Path) { $Path = "$(Split-Path -Parent $Cli);$priorPath" }
    $env:Path = "$test;$Path"
    try {
        $resolved = (Get-Command y -CommandType Application | Select-Object -First 1).Source
        if ($resolved -ne $Cli) { throw "$Label resolved y.exe to '$resolved' instead of '$Cli'." }

        $info = [Diagnostics.ProcessStartInfo]::new($env:ComSpec, "/d /c y $Arguments")
        $info.WorkingDirectory = $test
        $info.UseShellExecute = $false
        $info.RedirectStandardInput = $true
        $info.RedirectStandardOutput = $true
        $info.RedirectStandardError = $true
        $info.EnvironmentVariables.Remove('Y_PTY_CLI')
        $info.EnvironmentVariables.Remove('Y_PTY_CONTROL')
        $info.EnvironmentVariables['Y_TEST_CODEX_FIXTURE'] = Join-Path $PSScriptRoot 'fixtures\codex.ps1'
        $process = [Diagnostics.Process]::Start($info)
        try {
            $stdout = $process.StandardOutput.ReadToEndAsync()
            $stderr = $process.StandardError.ReadToEndAsync()
            $timedOut = !$process.WaitForExit(30000)
            if ($timedOut -and !$process.HasExited) { $process.Kill($true) }
            if (![Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($stdout, $stderr), 2000)) {
                throw "$Label left its output streams open."
            }
            $output = $stdout.Result
            if ($timedOut) { throw "$Label timed out after 30 seconds. $output $($stderr.Result)" }
            if ($process.ExitCode -ne 0 -or !$output.Contains('Y_WRAPPER_TEST_PASSED')) {
                throw "$Label failed ($($process.ExitCode)). $output $($stderr.Result)"
            }
        } finally {
            $process.Dispose()
        }
        "$Label passed."
    } finally {
        $env:Path = $priorPath
    }
}

$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$releaseUrl = "https://github.com/seaweed8888/y/releases/download/v$version"
$scoop = Get-Content -Raw -LiteralPath (Join-Path $out 'y-windows.json') | ConvertFrom-Json
if ($scoop.version -cne $version -or $scoop.architecture.'64bit'.url -cne "$releaseUrl/Y-Windows.zip") {
    throw 'Scoop manifest must point to the Windows ZIP for the Cargo version.'
}
$zip = Join-Path $out 'Y-Windows.zip'
$portable = Join-Path $test 'scoop'
Expand-Archive -LiteralPath $zip -DestinationPath $portable
if ($scoop.architecture.'64bit'.hash -ne (Get-FileHash -LiteralPath $zip).Hash) {
    throw 'Scoop manifest checksum does not match the ZIP.'
}
$scoopAlias = @($scoop.bin.Where({ $_[1] -ceq 'y' }))
if ($scoopAlias.Count -ne 1) { throw 'Scoop must declare one y alias.' }
$scoopCli = Join-Path (Join-Path $portable $scoop.extract_dir) $scoopAlias[0][0]
Test-YWrapper 'Scoop package y codex' $scoopCli

$portableSetup = Join-Path (Join-Path $portable $scoop.extract_dir) 'setup.ps1'
$portableBin = Split-Path -Parent $scoopCli
try {
    & $portableSetup -Cli
    & $portableSetup -Cli
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (@($userPath -split ';' | Where-Object { $_ -eq $portableBin }).Count -ne 1) {
        throw 'ZIP setup must save one copy of the bundle path in the user PATH.'
    }
    $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    Test-YWrapper 'ZIP install y codex in a fresh shell' $scoopCli -Path "$machinePath;$userPath"
} finally {
    & $portableSetup -Cli -Remove
}
if (([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $portableBin) {
    throw 'ZIP removal left the bundle on the user PATH.'
}

$skill = Join-Path $portable 'y-to-all\SKILL.md'
if ((Get-FileHash -LiteralPath $skill).Hash -ne (Get-FileHash -LiteralPath (Join-Path $root '.agents\skills\y-to-all\SKILL.md')).Hash) {
    throw 'The ZIP does not contain the current y-to-all skill.'
}
$instructions = Get-Content -Raw -LiteralPath $skill
if ($instructions -cnotmatch '(?m)^name: y-to-all\r?$' -or
    !$instructions.Contains('& $env:Y_PTY_CLI to-all') -or !$instructions.Contains('to-all off')) {
    throw 'The packaged y-to-all skill must identify itself and document enabling and disabling Y all.'
}
'Packaged y-to-all skill passed.'

$wingetManifests = Join-Path $test 'winget-manifests'
Expand-Archive -LiteralPath (Join-Path $out 'Y-WinGet.zip') -DestinationPath $wingetManifests
winget validate --manifest $wingetManifests --disable-interactivity
if ($LASTEXITCODE) { throw 'WinGet manifest validation failed.' }
$wingetManifest = Get-Content -Raw -LiteralPath (Join-Path $wingetManifests 'Seaweed8888.Y.installer.yaml')
$wingetUrl = [regex]::Match($wingetManifest, '(?m)^    InstallerUrl: ([^\r\n]+)\r?$')
if ($wingetUrl.Groups[1].Value -cne "$releaseUrl/Y-Windows-WinGet.zip") {
    throw 'WinGet manifest must point to the WinGet ZIP for the Cargo version.'
}
$wingetAlias = [regex]::Match($wingetManifest, '(?m)^  - RelativeFilePath: ([^\r\n]+)\r?\n    PortableCommandAlias: y\r?$')
$wingetZip = Join-Path $out 'Y-Windows-WinGet.zip'
if (!$wingetAlias.Success -or !$wingetManifest.Contains((Get-FileHash -LiteralPath $wingetZip).Hash)) {
    throw 'WinGet manifest y alias or ZIP checksum is incorrect.'
}
$winget = Join-Path $test 'winget'
Expand-Archive -LiteralPath $wingetZip -DestinationPath $winget
Test-YWrapper 'WinGet package y codex' (Join-Path $winget $wingetAlias.Groups[1].Value)

$cargo = Join-Path $test 'cargo'
cargo install --locked --path $root --root $cargo --target-dir (Join-Path $out 'rust-target')
if ($LASTEXITCODE -ne 0) { throw 'Cargo install failed.' }
$cargoCli = Join-Path $cargo 'bin\y.exe'
Test-YWrapper 'Cargo install y codex' $cargoCli
Test-YWrapper 'Y all enable, disable, and clarification behavior' $cargoCli 'codex approvals "words with spaces"'
Test-YWrapper 'Y all enabled at plain Codex launch' $cargoCli 'codex armed "words with spaces"'
Test-YWrapper 'Explicit --to-all still works' $cargoCli 'codex --to-all armed "words with spaces"'
