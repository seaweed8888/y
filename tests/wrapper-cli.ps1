param(
    [Parameter(Mandatory)]
    [ValidateSet('Build', 'Cargo', 'Scoop', 'WinGet', 'ZIP')]
    [string]$Installer,
    [string]$Cli,
    [version]$UpgradeFrom,
    # Installs the release that users download instead of the local build.
    [switch]$Published
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$out = Join-Path $root 'out'
$previousRelease = Join-Path $out 'previous-release'
if ($UpgradeFrom -and $UpgradeFrom -ge [version]$version) {
    throw "Upgrade baseline $UpgradeFrom must be older than $version."
}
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
[IO.File]::WriteAllLines((Join-Path $test 'claude.cmd'), @(
    '@echo off'
    'powershell.exe -NoProfile -File "%Y_TEST_CLAUDE_FIXTURE%" %*'
))

function Test-YWrapper([string]$Label, [string]$Cli, [string]$Arguments = 'codex', [string]$Path, [int]$ExpectedExit = 0, [string]$InputText) {
    $Cli = (Resolve-Path -LiteralPath $Cli).Path
    $priorPath = $env:Path
    if (!$Path) { $Path = "$(Split-Path -Parent $Cli);$priorPath" }
    $env:Path = "$test;$Path"
    try {
        $resolved = (Get-Command y -CommandType Application | Select-Object -First 1).Source
        if ($resolved -ne $Cli) { throw "$Label resolved y.exe to '$resolved' instead of '$Cli'." }

        $plain = $Arguments -cin @('codex', 'claude')
        if ($plain) {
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
        if ($plain) { $info.EnvironmentVariables['Y_APPROVAL_LOG'] = $approvalLog }
        $info.EnvironmentVariables['Y_TEST_CODEX_FIXTURE'] = Join-Path $PSScriptRoot 'fixtures\codex.ps1'
        $info.EnvironmentVariables['Y_TEST_CLAUDE_FIXTURE'] = Join-Path $PSScriptRoot 'fixtures\claude.ps1'
        # A shell inside Codex passes this on, and y claude must not.
        $info.EnvironmentVariables['CODEX_THREAD_ID'] = 'test-thread'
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
            if ($plain) {
                $entries = @(Get-Content -LiteralPath $approvalLog | ConvertFrom-Json)
                if ($entries.Count -ne 1 -or $entries[0].event -cne 'approval_submitted' -or $entries[0].source -cne 'automatic') {
                    throw "$Label did not log exactly one automatic approval from plain y $Arguments."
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

function Test-Agents([string]$Label, [string]$Cli, [string]$Path) {
    foreach ($agent in 'codex', 'claude') {
        Test-YWrapper "$Label y $agent" $Cli $agent -Path $Path
    }
}

function Get-RegisteredPath {
    $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    "$machinePath;$userPath"
}

function Get-UpgradePath([string]$Cli, [string]$Path) {
    $priorPath = $env:Path
    try {
        $env:Path = $Path
        $resolved = (Get-Command y -CommandType Application | Select-Object -First 1).Source
        if ($resolved -ne (Resolve-Path -LiteralPath $Cli).Path) {
            throw "Before upgrading, PATH resolved '$resolved' instead of '$Cli'."
        }
        $reported = & y --version
        if ($LASTEXITCODE -ne 0 -or $reported -cne "y $UpgradeFrom") {
            throw "Before upgrading, expected y $UpgradeFrom but resolved '$reported' at '$resolved'."
        }
        $Path
    } finally {
        $env:Path = $priorPath
    }
}

function Get-WinGetCli {
    $cli = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\y.exe'
    if (Test-Path -LiteralPath $cli -PathType Leaf) { return $cli }

    # WinGet can register the nested executable directory on PATH without creating links.
    $registration = Get-ItemProperty -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Seaweed8888.Y__DefaultSource'
    Join-Path $registration.InstallLocation 'y-windows\out\y.exe'
}

function Test-PackageManagerWrapper([string]$Label, [string]$Cli, [string]$UpgradePath) {
    $bin = Split-Path -Parent $Cli
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($userPath -split ';' | ForEach-Object { $_.TrimEnd('\') }) -notcontains $bin) {
        throw "$Label did not add '$bin' to the user PATH."
    }
    if (!(Test-Path -LiteralPath (Join-Path $bin 'y-desktop.exe') -PathType Leaf)) {
        throw "$Label did not install the y-desktop alias."
    }
    if ($UpgradePath) {
        Test-Agents "$Label on the existing PATH" $Cli $UpgradePath
        Test-Agents "$Label in a fresh shell" $Cli (Get-RegisteredPath)
    } else {
        Test-Agents $Label $Cli
    }
}

function Test-ApprovalScenarios([string]$Label, [string]$Cli) {
    Test-Agents $Label $Cli
    Test-YWrapper "$Label y claude approvals, questions, levels, and session control" $Cli 'claude approvals "words with spaces"'
    Test-YWrapper "$Label y claude with explicit --to-all" $Cli 'claude --to-all approvals "words with spaces"'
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
    $gitUrl = if ($Published) {
        'https://github.com/seaweed8888/y.git'
    } elseif ($env:GITHUB_REPOSITORY) {
        "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY.git"
    } else {
        ([uri]$root).AbsoluteUri
    }
    $cargo = Join-Path $test 'cargo'
    $cargoCli = Join-Path $cargo 'bin\y.exe'
    $targetDir = Join-Path $out 'rust-target'
    if ($UpgradeFrom) {
        cargo install --locked --git $gitUrl --tag "v$UpgradeFrom" --root $cargo --target-dir $targetDir
        if ($LASTEXITCODE) { throw 'Cargo install of the previous release failed.' }
        $cargoPath = Get-UpgradePath $cargoCli "$(Split-Path -Parent $cargoCli);$env:Path"
    }
    $sourceRevision = if ($Published) { '--tag', "v$version" } elseif ($UpgradeFrom) { @() } else { '--rev', $revision }
    cargo install --locked --git $gitUrl @sourceRevision --root $cargo --target-dir $targetDir
    if ($LASTEXITCODE) { throw 'Cargo Git install failed.' }
    if ($UpgradeFrom) {
        Test-Agents 'Cargo upgrade on the existing PATH' $cargoCli $cargoPath
    }
    if (!(Test-Path -LiteralPath (Join-Path $cargo 'bin\y-desktop.exe') -PathType Leaf)) {
        throw 'Cargo did not install y-desktop.'
    }
    Test-ApprovalScenarios 'Cargo install' $cargoCli
    return
}

$packages = $out
if ($Published) {
    $packages = Join-Path $test 'published'
    [IO.Directory]::CreateDirectory($packages) | Out-Null
    foreach ($file in 'Y-Windows.zip', 'Y-Windows-WinGet.zip', 'y-windows.json', 'Y-WinGet.zip') {
        Invoke-WebRequest -Uri "https://github.com/seaweed8888/y/releases/latest/download/$file" -OutFile (Join-Path $packages $file) -MaximumRetryCount 4 -RetryIntervalSec 15
    }
}
$zip = Join-Path $packages 'Y-Windows.zip'
if ($Installer -eq 'ZIP') {
    $portable = Join-Path $test 'zip'
    $initialZip = if ($UpgradeFrom) { Join-Path $previousRelease 'Y-Windows.zip' } else { $zip }
    Expand-Archive -LiteralPath $initialZip -DestinationPath $portable
    $portableSetup = Join-Path $portable 'y-windows\setup.ps1'
    $portableCli = Join-Path $portable 'y-windows\out\y.exe'
    $portableBin = Split-Path -Parent $portableCli
    try {
        & $portableSetup -Cli
        if ($UpgradeFrom) {
            $portablePath = Get-UpgradePath $portableCli (Get-RegisteredPath)
            Expand-Archive -LiteralPath $zip -DestinationPath $portable -Force
            Test-Agents 'ZIP upgrade on the existing PATH' $portableCli $portablePath
        }
        & $portableSetup -Cli
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (@($userPath -split ';' | Where-Object { $_ -eq $portableBin }).Count -ne 1) {
            throw 'ZIP setup must save one copy of the bundle path in the user PATH.'
        }
        Test-Agents 'ZIP install in a fresh shell' $portableCli (Get-RegisteredPath)
    } finally {
        & $portableSetup -Cli -Remove
    }
    if (([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $portableBin) {
        throw 'ZIP removal left the bundle on the user PATH.'
    }

    foreach ($agent in 'codex', 'claude') {
        $skills = Join-Path $portable "skills\$agent"
        foreach ($skill in Get-ChildItem -LiteralPath (Join-Path $root "skills\$agent") -Directory) {
            $packaged = Join-Path $skills "$($skill.Name)\SKILL.md"
            if ((Get-FileHash -LiteralPath $packaged).Hash -ne (Get-FileHash -LiteralPath (Join-Path $skill.FullName 'SKILL.md')).Hash) {
                throw "The ZIP does not contain the current $agent $($skill.Name) skill."
            }
        }
        $instructions = Get-Content -Raw -LiteralPath (Join-Path $skills 'y-to-all\SKILL.md')
        if ($instructions -cnotmatch '(?m)^name: y-to-all\r?$' -or
            !$instructions.Contains('& $env:Y_PTY_CLI to-all') -or !$instructions.Contains('to-all off')) {
            throw "The packaged $agent y-to-all skill must identify itself and document enabling and disabling Y all."
        }
    }
    'Packaged skills passed.'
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
    # Serve the candidate ZIPs through HTTP before their release URLs exist.
    $downloadUrl = if ($Published) { $releaseUrl } else { "http://127.0.0.1:$port" }
    if ($Installer -eq 'Scoop') {
        $scoop = Get-Content -Raw -LiteralPath (Join-Path $packages 'y-windows.json') | ConvertFrom-Json
        if ($scoop.version -cne $version -or $scoop.architecture.'64bit'.url -cne "$releaseUrl/Y-Windows.zip") {
            throw 'Scoop manifest must point to the Windows ZIP for the Cargo version.'
        }
        Copy-Item -LiteralPath $zip -Destination $downloads
        $scoop.architecture.'64bit'.url = "$downloadUrl/Y-Windows.zip"
        $scoopManifest = Join-Path $downloads 'y-windows.json'
        $initialManifest = $scoop
        if ($UpgradeFrom) {
            $initialManifest = Get-Content -Raw -LiteralPath (Join-Path $previousRelease 'y-windows.json') | ConvertFrom-Json
            Copy-Item -LiteralPath (Join-Path $previousRelease 'Y-Windows.zip') -Destination (Join-Path $downloads 'Y-Windows-previous.zip')
            $initialManifest.architecture.'64bit'.url = "$downloadUrl/Y-Windows-previous.zip"
        }
        [IO.File]::WriteAllText($scoopManifest, ($initialManifest | ConvertTo-Json -Depth 10))

        $bootstrap = Join-Path $test 'scoop-install.ps1'
        Invoke-WebRequest -Uri 'https://get.scoop.sh' -OutFile $bootstrap -MaximumRetryCount 2 -RetryIntervalSec 2
        $scoopRoot = Join-Path $test 'scoop'
        $scoopShims = Join-Path $scoopRoot 'shims'
        $priorScoop = $env:SCOOP
        $priorConfigHome = $env:XDG_CONFIG_HOME
        $priorPath = $env:Path
        try {
            $env:SCOOP = $scoopRoot
            $env:XDG_CONFIG_HOME = Join-Path $test 'config'
            pwsh -NoProfile -ExecutionPolicy Bypass -File $bootstrap -ScoopDir $scoopRoot -RunAsAdmin
            if ($LASTEXITCODE) { throw 'Scoop bootstrap failed.' }
            & (Join-Path $scoopShims 'scoop.ps1') install --no-update-scoop "$downloadUrl/y-windows.json"
            if ($LASTEXITCODE) { throw 'Scoop install failed.' }
            $scoopCli = Join-Path $scoopShims 'y.exe'
            $scoopPath = $null
            if ($UpgradeFrom) {
                $scoopPath = Get-UpgradePath $scoopCli (Get-RegisteredPath)
                [IO.File]::WriteAllText($scoopManifest, ($scoop | ConvertTo-Json -Depth 10))
                & (Join-Path $scoopShims 'scoop.ps1') update y-windows
                if ($LASTEXITCODE) { throw 'Scoop upgrade failed.' }
            }
            Test-PackageManagerWrapper 'Scoop install' $scoopCli $scoopPath
        } finally {
            $env:SCOOP = $priorScoop
            $env:XDG_CONFIG_HOME = $priorConfigHome
            $env:Path = $priorPath
            $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
            $restoredPath = ($userPath -split ';' | Where-Object { $_.TrimEnd('\') -ne $scoopShims }) -join ';'
            if ($restoredPath -cne $userPath) {
                [Environment]::SetEnvironmentVariable('Path', $restoredPath, 'User')
            }
        }
        return
    }

    $wingetManifests = Join-Path $test 'winget-manifests'
    Expand-Archive -LiteralPath (Join-Path $packages 'Y-WinGet.zip') -DestinationPath $wingetManifests
    winget validate --manifest $wingetManifests --disable-interactivity
    if ($LASTEXITCODE) { throw 'WinGet manifest validation failed.' }
    $installerYaml = Join-Path $wingetManifests 'Seaweed8888.Y.installer.yaml'
    $wingetManifest = [IO.File]::ReadAllText($installerYaml)
    $wingetUrl = [regex]::Match($wingetManifest, '(?m)^    InstallerUrl: ([^\r\n]+)\r?$')
    if ($wingetUrl.Groups[1].Value -cne "$releaseUrl/Y-Windows-WinGet.zip") {
        throw 'WinGet manifest must point to the WinGet ZIP for the Cargo version.'
    }
    Copy-Item -LiteralPath (Join-Path $packages 'Y-Windows-WinGet.zip') -Destination $downloads
    [IO.File]::WriteAllText($installerYaml, $wingetManifest.Replace($wingetUrl.Groups[1].Value, "$downloadUrl/Y-Windows-WinGet.zip"))

    $settings = winget settings export | Out-String
    if ($LASTEXITCODE) { throw 'Could not read WinGet settings.' }
    $enableLocalManifests = $settings -notmatch '"LocalManifestFiles"\s*:\s*true'
    if ($enableLocalManifests) {
        winget settings --enable LocalManifestFiles
        if ($LASTEXITCODE) { throw 'Could not enable WinGet local manifests.' }
    }
    try {
        $wingetPath = $null
        $wingetCommand = 'install'
        if ($UpgradeFrom) {
            $previousManifests = Join-Path $test 'winget-previous'
            Expand-Archive -LiteralPath (Join-Path $previousRelease 'Y-WinGet.zip') -DestinationPath $previousManifests
            winget install --manifest $previousManifests --accept-package-agreements --accept-source-agreements --disable-interactivity
            if ($LASTEXITCODE) { throw 'WinGet install of the previous release failed.' }
            $wingetPath = Get-UpgradePath (Get-WinGetCli) (Get-RegisteredPath)
            $wingetCommand = 'upgrade'
        }
        winget $wingetCommand --manifest $wingetManifests --accept-package-agreements --accept-source-agreements --disable-interactivity
        if ($LASTEXITCODE) { throw "WinGet $wingetCommand failed." }
        Test-PackageManagerWrapper "WinGet $wingetCommand" (Get-WinGetCli) $wingetPath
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
