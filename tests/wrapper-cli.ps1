param(
    [Parameter(Mandatory)]
    [ValidateSet('Build', 'Cargo', 'Scoop', 'WinGet', 'ZIP')]
    [string]$Installer,
    [string]$Cli
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$out = Join-Path $root 'out'
$test = Join-Path $out ('wrapper-cli-test-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($test) | Out-Null
[IO.File]::WriteAllLines((Join-Path $test 'codex.cmd'), @(
    '@echo off'
    'if not "%~1"=="--no-daemon" goto unwrapped'
    'set Y_TEST_NO_DAEMON=1'
    'powershell.exe -NoProfile -File "%Y_TEST_CODEX_FIXTURE%" %2 %3 %4'
    'exit /b %errorlevel%'
    ':unwrapped'
    'powershell.exe -NoProfile -File "%Y_TEST_CODEX_FIXTURE%" %*'
))

function Test-YWrapper([string]$Label, [string]$Cli, [string]$Arguments = 'codex', [string]$Path, [int]$ExpectedExit = 0, [string]$InputText) {
    $Cli = (Resolve-Path -LiteralPath $Cli).Path
    $priorPath = $env:Path
    if (!$Path) { $Path = "$(Split-Path -Parent $Cli);$priorPath" }
    $env:Path = "$test;$Path"
    try {
        $resolved = (Get-Command y -CommandType Application | Select-Object -First 1).Source
        if ($resolved -ne $Cli) { throw "$Label resolved y.exe to '$resolved' instead of '$Cli'." }

        if ($Arguments -ceq 'codex') {
            $reported = & y --version
            if ($LASTEXITCODE -ne 0 -or $reported -cne "y $version") {
                throw "$Label expected y $version but resolved '$reported' at '$resolved'."
            }
        }

        $info = [Diagnostics.ProcessStartInfo]::new($env:ComSpec, "/d /c y $Arguments")
        $info.WorkingDirectory = $test
        $info.UseShellExecute = $false
        $info.RedirectStandardInput = $true
        $info.RedirectStandardOutput = $true
        $info.RedirectStandardError = $true
        $info.EnvironmentVariables.Remove('Y_PTY_CLI')
        $info.EnvironmentVariables.Remove('Y_PTY_CONTROL')
        $info.EnvironmentVariables.Remove('Y_APPROVAL_LOG')
        $approvalLog = Join-Path $test ([Guid]::NewGuid().ToString('N') + '.jsonl')
        if ($Arguments -ceq 'codex') { $info.EnvironmentVariables['Y_APPROVAL_LOG'] = $approvalLog }
        $info.EnvironmentVariables['Y_TEST_CODEX_FIXTURE'] = Join-Path $PSScriptRoot 'fixtures\codex.ps1'
        $process = [Diagnostics.Process]::Start($info)
        try {
            $stdout = $process.StandardOutput.ReadToEndAsync()
            $stderr = $process.StandardError.ReadToEndAsync()
            if ($PSBoundParameters.ContainsKey('InputText')) {
                $process.StandardInput.Write($InputText)
                $process.StandardInput.Close()
            }
            $timedOut = !$process.WaitForExit(30000)
            if ($timedOut -and !$process.HasExited) { $process.Kill($true) }
            if (![Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($stdout, $stderr), 2000)) {
                throw "$Label left its output streams open."
            }
            $output = $stdout.Result
            if ($timedOut) { throw "$Label timed out after 30 seconds. $output $($stderr.Result)" }
            if ($process.ExitCode -ne $ExpectedExit -or !$output.Contains('Y_WRAPPER_TEST_PASSED')) {
                throw "$Label failed ($($process.ExitCode)). $output $($stderr.Result)"
            }
            if ($Arguments -ceq 'codex') {
                $entries = @(Get-Content -LiteralPath $approvalLog | ConvertFrom-Json)
                if ($entries.Count -ne 1 -or $entries[0].event -cne 'approval_submitted' -or $entries[0].source -cne 'automatic') {
                    throw "$Label did not log exactly one automatic approval from plain y codex."
                }
            }
        } finally {
            $process.Dispose()
        }
        "$Label passed."
    } finally {
        $env:Path = $priorPath
    }
}

function Test-PackageManagerWrapper([string]$Label, [string]$Cli) {
    $bin = Split-Path -Parent $Cli
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($userPath -split ';' | ForEach-Object { $_.TrimEnd('\') }) -notcontains $bin) {
        throw "$Label did not add '$bin' to the user PATH."
    }
    if (!(Test-Path -LiteralPath (Join-Path $bin 'y-desktop.exe') -PathType Leaf)) {
        throw "$Label did not install the y-desktop alias."
    }
    Test-YWrapper "$Label y codex" $Cli
}

function Test-ApprovalScenarios([string]$Label, [string]$Cli) {
    Test-YWrapper "$Label y codex" $Cli
    Test-YWrapper "$Label console output with redirected input" $Cli 'codex console'
    Test-YWrapper "$Label Y all on at launch and session control" $Cli 'codex approvals "words with spaces"'
    Test-YWrapper "$Label explicit --to-all and --no-daemon" $Cli 'codex --to-all --no-daemon approvals "words with spaces"'
    Test-YWrapper "$Label exact line prompt" $Cli 'run --yes-prompt "Continue? [y/N]" -- codex line'
    Test-YWrapper "$Label Windows child exit code" $Cli 'codex status' -ExpectedExit 3010
    $readAll = 'run -- python.exe -c "import sys; data=sys.stdin.read(); print(''Y_WRAPPER_TEST_PASSED'' if data.splitlines() == [''hello''] else repr(data))"'
    Test-YWrapper "$Label redirected input EOF" $Cli $readAll -InputText "hello`r`n"
    Test-YWrapper "$Label redirected input with a partial final line" $Cli $readAll -InputText 'hello'
}

if ($Installer -eq 'Build') {
    if (!$Cli) { $Cli = Join-Path $out 'rust-target\release\y.exe' }
    Test-ApprovalScenarios 'Local build' $Cli
    return
}

if ($Installer -eq 'Cargo') {
    $revision = git -C $root rev-parse HEAD
    if ($LASTEXITCODE) { throw 'Could not identify the commit to install with Cargo.' }
    $gitUrl = if ($env:GITHUB_REPOSITORY) {
        "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY.git"
    } else {
        ([uri]$root).AbsoluteUri
    }
    $cargo = Join-Path $test 'cargo'
    cargo install --locked --git $gitUrl --rev $revision --root $cargo --target-dir (Join-Path $out 'rust-target')
    if ($LASTEXITCODE) { throw 'Cargo Git install failed.' }
    $cargoCli = Join-Path $cargo 'bin\y.exe'
    if (!(Test-Path -LiteralPath (Join-Path $cargo 'bin\y-desktop.exe') -PathType Leaf)) {
        throw 'Cargo did not install y-desktop.'
    }
    Test-ApprovalScenarios 'Cargo install' $cargoCli
    return
}

$zip = Join-Path $out 'Y-Windows.zip'
if ($Installer -eq 'ZIP') {
    $portable = Join-Path $test 'zip'
    Expand-Archive -LiteralPath $zip -DestinationPath $portable
    $portableSetup = Join-Path $portable 'y-windows\setup.ps1'
    $portableCli = Join-Path $portable 'y-windows\out\y.exe'
    $portableBin = Split-Path -Parent $portableCli
    try {
        & $portableSetup -Cli
        & $portableSetup -Cli
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (@($userPath -split ';' | Where-Object { $_ -eq $portableBin }).Count -ne 1) {
            throw 'ZIP setup must save one copy of the bundle path in the user PATH.'
        }
        $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
        Test-YWrapper 'ZIP install y codex in a fresh shell' $portableCli -Path "$machinePath;$userPath"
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
    return
}

$releaseUrl = "https://github.com/seaweed8888/y/releases/download/v$version"
$downloads = Join-Path $test 'downloads'
[IO.Directory]::CreateDirectory($downloads) | Out-Null
$info = [Diagnostics.ProcessStartInfo]::new((Get-Command python.exe).Source)
$info.WorkingDirectory = $downloads
$info.UseShellExecute = $false
$info.CreateNoWindow = $true
$info.RedirectStandardOutput = $true
$info.ArgumentList.Add('-u')
$info.ArgumentList.Add('-c')
$info.ArgumentList.Add(@"
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

with ThreadingHTTPServer(('127.0.0.1', 0), SimpleHTTPRequestHandler) as server:
    print(server.server_port)
    server.serve_forever()
"@)
$server = [Diagnostics.Process]::Start($info)
try {
    $port = $server.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(10)).GetAwaiter().GetResult()
    if ($port -notmatch '^[0-9]+$') { throw 'The package download server did not report its port.' }
    $downloadUrl = "http://127.0.0.1:$port"

    # Serve the candidate ZIPs through HTTP before their release URLs exist.
    if ($Installer -eq 'Scoop') {
        $scoop = Get-Content -Raw -LiteralPath (Join-Path $out 'y-windows.json') | ConvertFrom-Json
        if ($scoop.version -cne $version -or $scoop.architecture.'64bit'.url -cne "$releaseUrl/Y-Windows.zip") {
            throw 'Scoop manifest must point to the Windows ZIP for the Cargo version.'
        }
        Copy-Item -LiteralPath $zip -Destination $downloads
        $scoop.architecture.'64bit'.url = "$downloadUrl/Y-Windows.zip"
        [IO.File]::WriteAllText((Join-Path $downloads 'y-windows.json'), ($scoop | ConvertTo-Json -Depth 10))

        $bootstrap = Join-Path $test 'scoop-install.ps1'
        Invoke-WebRequest -Uri 'https://get.scoop.sh' -OutFile $bootstrap -MaximumRetryCount 2 -RetryIntervalSec 2
        $scoopRoot = Join-Path $test 'scoop'
        pwsh -NoProfile -ExecutionPolicy Bypass -File $bootstrap -ScoopDir $scoopRoot -RunAsAdmin
        if ($LASTEXITCODE) { throw 'Scoop bootstrap failed.' }
        & (Join-Path $scoopRoot 'shims\scoop.ps1') install --no-update-scoop "$downloadUrl/y-windows.json"
        if ($LASTEXITCODE) { throw 'Scoop install failed.' }
        Test-PackageManagerWrapper 'Scoop install' (Join-Path $scoopRoot 'shims\y.exe')
        return
    }

    $wingetManifests = Join-Path $test 'winget-manifests'
    Expand-Archive -LiteralPath (Join-Path $out 'Y-WinGet.zip') -DestinationPath $wingetManifests
    winget validate --manifest $wingetManifests --disable-interactivity
    if ($LASTEXITCODE) { throw 'WinGet manifest validation failed.' }
    $installerYaml = Join-Path $wingetManifests 'Seaweed8888.Y.installer.yaml'
    $wingetManifest = [IO.File]::ReadAllText($installerYaml)
    $wingetUrl = [regex]::Match($wingetManifest, '(?m)^    InstallerUrl: ([^\r\n]+)\r?$')
    if ($wingetUrl.Groups[1].Value -cne "$releaseUrl/Y-Windows-WinGet.zip") {
        throw 'WinGet manifest must point to the WinGet ZIP for the Cargo version.'
    }
    Copy-Item -LiteralPath (Join-Path $out 'Y-Windows-WinGet.zip') -Destination $downloads
    [IO.File]::WriteAllText($installerYaml, $wingetManifest.Replace($wingetUrl.Groups[1].Value, "$downloadUrl/Y-Windows-WinGet.zip"))

    $settings = winget settings export | Out-String
    if ($LASTEXITCODE) { throw 'Could not read WinGet settings.' }
    $enableLocalManifests = $settings -notmatch '"LocalManifestFiles"\s*:\s*true'
    if ($enableLocalManifests) {
        winget settings --enable LocalManifestFiles
        if ($LASTEXITCODE) { throw 'Could not enable WinGet local manifests.' }
    }
    try {
        winget install --manifest $wingetManifests --accept-package-agreements --accept-source-agreements --disable-interactivity
        if ($LASTEXITCODE) { throw 'WinGet install failed.' }
        $cli = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\y.exe'
        if (!(Test-Path -LiteralPath $cli -PathType Leaf)) {
            # WinGet can register the nested executable directory on PATH without creating links.
            $registration = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Seaweed8888.Y__DefaultSource'
            $cli = Join-Path $registration.InstallLocation 'y-windows\out\y.exe'
        }
        Test-PackageManagerWrapper 'WinGet install' $cli
    } finally {
        if ($enableLocalManifests) {
            winget settings --disable LocalManifestFiles
            if ($LASTEXITCODE) { throw 'Could not restore the WinGet local manifest setting.' }
        }
    }
} finally {
    if (!$server.HasExited) {
        $server.Kill()
        $server.WaitForExit()
    }
    $server.Dispose()
}
