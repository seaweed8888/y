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
[IO.File]::WriteAllText($codexFile, '{"hooks":{"PermissionRequest":[{"hooks":[{"type":"command","command":"existing"}]}]}}')
[IO.File]::WriteAllText($claudeFile, '{"preserve":"existing"}')

function Invoke-Y([string]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($Cli, $Arguments)
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['USERPROFILE'] = $profile
    $info.EnvironmentVariables['CODEX_HOME'] = $codex
    $info.EnvironmentVariables['CLAUDE_CONFIG_DIR'] = $claude
    $info.EnvironmentVariables['LOCALAPPDATA'] = $appData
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

Invoke-Y 'setup codex --no-start'
$hook = Join-Path $appData 'Y\YHook.exe'
if (!(Test-Path -LiteralPath $skill -PathType Leaf) -or !(Test-Path -LiteralPath $hook -PathType Leaf)) {
    throw 'The embedded skill or stable hook was not installed.'
}
if ((Get-FileHash -LiteralPath $hook).Hash -ne (Get-FileHash -LiteralPath $Cli).Hash) {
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
Invoke-Y 'setup codex --no-start'
if ([IO.File]::ReadAllText($codexFile) -cne $original) {
    throw 'Codex setup did not replace the legacy hook in place.'
}
if ((Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json).hooks) {
    throw 'Codex setup changed Claude settings.'
}

[IO.File]::AppendAllText($skill, "`nUser edit.`n")
Invoke-Y 'setup codex --no-start'
if ([IO.File]::ReadAllText($codexFile) -cne $original -or [IO.File]::ReadAllText($skill) -notlike '*User edit.*') {
    throw 'Repeating setup changed an existing hook or user-edited skill.'
}
Invoke-Y 'setup claude --no-start'
$config = Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json
if ($config.hooks.PermissionRequest[0].hooks[0].command -cne ($legacyCommand -replace ' codex$', ' claude')) {
    throw 'Claude is not using the shared stable hook.'
}

Invoke-Y 'setup codex --remove'
$config = Get-Content -LiteralPath $codexFile -Raw | ConvertFrom-Json
if ($config.hooks.PermissionRequest.Count -ne 1 -or $config.hooks.PermissionRequest[0].hooks[0].command -cne 'existing') {
    throw 'Codex removal changed an unrelated hook.'
}
Invoke-Y 'setup claude --remove'
$config = Get-Content -LiteralPath $claudeFile -Raw | ConvertFrom-Json
if ($config.hooks.PermissionRequest -or $config.preserve -cne 'existing') {
    throw 'Claude removal changed unrelated configuration.'
}
'CLI setup passed for Codex and Claude Code, including repeat setup and removal.'
