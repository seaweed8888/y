[CmdletBinding()]
param([string]$Cli)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$Cli) { $Cli = Join-Path $root 'out\YHook.exe' }
$Cli = (Resolve-Path -LiteralPath $Cli).Path
$test = Join-Path $root ('out\cli setup test ' + [Guid]::NewGuid().ToString('N'))
$profile = Join-Path $test 'profile'
$codex = Join-Path $test 'codex'
$claude = Join-Path $test 'claude'
$appData = Join-Path $test 'local'
foreach ($directory in @($profile, $codex, $claude, $appData)) {
    [IO.Directory]::CreateDirectory($directory) | Out-Null
}
$codexFile = Join-Path $codex 'hooks.json'
$claudeFile = Join-Path $claude 'settings.json'
$skill = Join-Path $profile '.agents\skills\y-windows\SKILL.md'
$claudeSkill = Join-Path $claude 'skills\y-windows\SKILL.md'
$claudeCli = Join-Path $test 'claude.cmd'
[IO.File]::WriteAllText($codexFile, '{"hooks":{"PermissionRequest":[{"hooks":[{"type":"command","command":"existing"}]}]}}')
[IO.File]::WriteAllText($claudeFile, '{"preserve":"existing"}')

function Invoke-Setup([string]$Arguments, [string]$Executable = $Cli) {
    $info = [Diagnostics.ProcessStartInfo]::new($Executable, $Arguments)
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['USERPROFILE'] = $profile
    $info.EnvironmentVariables['CODEX_HOME'] = $codex
    $info.EnvironmentVariables['CLAUDE_CONFIG_DIR'] = $claude
    $info.EnvironmentVariables['LOCALAPPDATA'] = $appData
    $info.EnvironmentVariables['PATH'] = "$test;$env:Path"
    $process = [Diagnostics.Process]::Start($info)
    try {
        if (!$process.WaitForExit(15000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "Y timed out: $Arguments"
        }
        if ($process.ExitCode -ne 0) { throw "Y failed: $Arguments ($($process.ExitCode))" }
    } finally {
        $process.Dispose()
    }
}

Invoke-Setup 'setup codex --no-start'
$hook = Join-Path $appData 'Y\YHook.exe'
if (!(Test-Path -LiteralPath $skill -PathType Leaf) -or !(Test-Path -LiteralPath $hook -PathType Leaf)) {
    throw 'The embedded skill or stable hook was not installed.'
}
$cliHash = (Get-FileHash -LiteralPath $Cli).Hash
if ((Get-FileHash -LiteralPath $hook).Hash -ne $cliHash) {
    throw 'The stable hook differs from the installed CLI.'
}
$original = [IO.File]::ReadAllText($codexFile)
$config = $original | ConvertFrom-Json
$legacyCommand = '"' + $hook.Replace('\','/') + '" codex'
$expected = $config.hooks.PermissionRequest[1].hooks[0].command
$prefix = 'powershell.exe -NoProfile -NonInteractive -EncodedCommand '
if (!$expected.StartsWith($prefix, [StringComparison]::Ordinal) -or
    $config.hooks.PermissionRequest[0].hooks[0].command -cne 'existing') {
    throw 'Codex setup did not register a PowerShell launcher alongside the existing handler.'
}
$invocation = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($expected.Substring($prefix.Length)))
if ($invocation -cne ("& '" + $hook.Replace("'", "''") + "' codex; exit " + '$LASTEXITCODE')) {
    throw 'The Codex launcher does not invoke the installed hook.'
}

$config.hooks.PermissionRequest[1].hooks[0].command = $legacyCommand
[IO.File]::WriteAllText($codexFile, ($config | ConvertTo-Json -Depth 100))
Invoke-Setup 'setup codex --no-start'
if ([IO.File]::ReadAllText($codexFile) -cne $original) {
    throw 'Codex setup did not replace the legacy hook in place.'
}
if ((Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json).hooks) {
    throw 'Codex setup changed Claude settings.'
}

[IO.File]::AppendAllText($skill, "`nUser edit.`n")
Invoke-Setup 'setup codex --no-start'
if ([IO.File]::ReadAllText($codexFile) -cne $original -or [IO.File]::ReadAllText($skill) -notlike '*User edit.*') {
    throw 'Repeating setup changed an existing hook or user-edited skill.'
}
$setup = Join-Path $root 'setup.ps1'
$withoutFileHash = @"
function Get-FileHash { throw 'Get-FileHash is unavailable for this test.' }
& '$($setup.Replace("'", "''"))' -Agent Codex -ManagedFrom '$($Cli.Replace("'", "''"))'
"@
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($withoutFileHash))
$windowsPowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$setupArguments = "-NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $encoded"
[IO.File]::SetLastWriteTimeUtc($hook, [DateTime]::UtcNow.AddYears(-1))
$lastWrite = [IO.File]::GetLastWriteTimeUtc($hook)
Invoke-Setup $setupArguments $windowsPowerShell
if ([IO.File]::GetLastWriteTimeUtc($hook) -ne $lastWrite) {
    throw 'Setup replaced an identical hook without Get-FileHash.'
}
$oldHook = [IO.File]::ReadAllBytes($hook)
$oldHook[0] = $oldHook[0] -bxor 1
[IO.File]::WriteAllBytes($hook, $oldHook)
Invoke-Setup $setupArguments $windowsPowerShell
if ((Get-FileHash -LiteralPath $hook).Hash -ne $cliHash) {
    throw 'Setup did not replace a changed hook without Get-FileHash.'
}

if (Test-Path -LiteralPath $claudeSkill) { throw 'Codex setup installed the Claude Code skill.' }
$claudeEvents = 'SessionStart', 'UserPromptSubmit', 'PermissionRequest', 'PostToolUse', 'PostToolUseFailure', 'Stop', 'StopFailure', 'SessionEnd'
# Claude Code warns at every start about a hook event that it does not know.
foreach ($release in @(@('2.1.334', @()), @('2.1.335', @('Interrupt')))) {
    [IO.File]::WriteAllText($claudeCli, "@echo $($release[0]) (Claude Code)")
    Invoke-Setup 'setup claude --no-start'
    $config = Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json
    $expected = @($claudeEvents + $release[1] | Sort-Object)
    $registered = @($config.hooks.PSObject.Properties.Name | Sort-Object)
    if (($registered -join ' ') -cne ($expected -join ' ')) {
        throw "Claude Code $($release[0]) setup registered '$registered' instead of '$expected'."
    }
    foreach ($event in $expected) {
        $handlers = @($config.hooks.$event.hooks)
        if ($handlers.Count -ne 1 -or $handlers[0].command -cne ($legacyCommand -replace ' codex$', ' claude')) {
            throw "Claude Code does not use the shared stable hook once for $event."
        }
    }
}
$claudeGuide = Join-Path $root 'skills\claude\y-windows\SKILL.md'
if ((Get-FileHash -LiteralPath $claudeSkill).Hash -ne (Get-FileHash -LiteralPath $claudeGuide).Hash) {
    throw 'Claude setup did not install the Claude Code skill.'
}
$original = [IO.File]::ReadAllText($claudeFile)
[IO.File]::AppendAllText($claudeSkill, "`nUser edit.`n")
Invoke-Setup 'setup claude --no-start'
if ([IO.File]::ReadAllText($claudeFile) -cne $original -or [IO.File]::ReadAllText($claudeSkill) -notlike '*User edit.*') {
    throw 'Repeating setup changed an existing hook or user-edited skill.'
}

Invoke-Setup 'setup codex --remove'
$config = Get-Content -LiteralPath $codexFile -Raw | ConvertFrom-Json
if ($config.hooks.PermissionRequest.Count -ne 1 -or $config.hooks.PermissionRequest[0].hooks[0].command -cne 'existing') {
    throw 'Codex removal changed an unrelated hook.'
}
Invoke-Setup 'setup claude --remove'
$config = Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json
if (@($config.hooks.PSObject.Properties).Count -or $config.preserve -cne 'existing') {
    throw 'Claude removal left a Y hook or changed unrelated configuration.'
}
'CLI setup passed for Codex and Claude Code, including repeat setup and removal.'
