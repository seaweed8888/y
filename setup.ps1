[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Codex', 'Claude')]
    [string[]]$Agent = @('Codex', 'Claude'),
    [switch]$Remove,
    [switch]$Cli,
    [string]$ManagedFrom,
    [string]$SkillSource
)

$ErrorActionPreference = 'Stop'

function Get-BinaryHash([string]$Path) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try {
            [Convert]::ToBase64String($hash.ComputeHash($stream))
        } finally {
            $stream.Dispose()
        }
    } finally {
        $hash.Dispose()
    }
}

$bin = Join-Path $PSScriptRoot 'out'
$portableCli = Join-Path $bin 'y.exe'
$portableBundle = Test-Path -LiteralPath (Join-Path $bin 'y-desktop.exe') -PathType Leaf
if ($Cli) {
    if (!$Remove -and (!$portableBundle -or !(Test-Path -LiteralPath $portableCli -PathType Leaf))) {
        throw 'Run setup.ps1 -Cli from the extracted Y-Windows.zip bundle.'
    }
    if ($bin.Contains(';')) { throw 'Extract the Y bundle to a folder without semicolons.' }
    if (!$PSCmdlet.ShouldProcess($bin, 'Update user and current-session PATH')) { return }

    function Get-CliPath([string]$Path) {
        $entries = @(if ($Path) { $Path -split ';' | Where-Object { $_ -ne $bin } })
        if (!$Remove) { $entries = @($bin) + $entries }
        $entries -join ';'
    }

    if (!('Y.EnvironmentChange' -as [type])) {
        Add-Type -Namespace Y -Name EnvironmentChange -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(
    IntPtr window, uint message, UIntPtr wParam, string lParam,
    uint flags, uint timeout, out UIntPtr result);
'@
    }

    $environment = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        # Preserve expandable entries such as %USERPROFILE% in the existing PATH.
        $userPath = $environment.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $updatedPath = Get-CliPath $userPath
        if ($updatedPath -cne [string]$userPath) {
            if ($updatedPath) {
                $kind = if ($null -eq $userPath) { [Microsoft.Win32.RegistryValueKind]::String } else { $environment.GetValueKind('Path') }
                $environment.SetValue('Path', $updatedPath, $kind)
            } else {
                $environment.DeleteValue('Path')
            }
        }
    } finally {
        $environment.Dispose()
    }

    $env:Path = Get-CliPath $env:Path
    # Notify Explorer so new terminals can inherit the changed PATH.
    $result = [UIntPtr]::Zero
    [void][Y.EnvironmentChange]::SendMessageTimeout([IntPtr]0xffff, 0x1a, [UIntPtr]::Zero, 'Environment', 2, 1000, [ref]$result)
    return
}
if (!$ManagedFrom -and $portableBundle) { $ManagedFrom = $portableCli }
$hook = Join-Path $bin 'YHook.exe'
if ($ManagedFrom) {
    if (!$env:LOCALAPPDATA) { throw 'Windows LocalAppData is unavailable.' }
    $managed = Join-Path $env:LOCALAPPDATA 'Y'
    $hook = Join-Path $managed 'YHook.exe'
    if (!$Remove) {
        $existing = Test-Path -LiteralPath $hook -PathType Leaf
        if ($existing -and ((Get-Item -LiteralPath $hook).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Managed hook path is a link. $hook"
        }
        $sameBinary = $existing -and ((Get-BinaryHash $hook) -ceq (Get-BinaryHash $ManagedFrom))
        if (!$sameBinary -and $PSCmdlet.ShouldProcess($hook, 'Install the per-user Y hook executable')) {
            [IO.Directory]::CreateDirectory($managed) | Out-Null
            $staged = Join-Path $managed ('.y-' + [Guid]::NewGuid().ToString('N') + '.tmp')
            try {
                [IO.File]::Copy($ManagedFrom, $staged)
                if ($existing) { Move-Item -LiteralPath $staged -Destination $hook -Force }
                else { [IO.File]::Move($staged, $hook) }
            } finally {
                if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
            }
        }
    }
} elseif (!$Remove -and !(Test-Path -LiteralPath $hook -PathType Leaf)) {
    throw 'Build Y with build.ps1 before installing hooks.'
}

foreach ($client in $Agent) {
    $agentName = $client.ToLowerInvariant()
    if ($client -eq 'Codex') {
        $directory = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $env:USERPROFILE '.codex' }
        $target = Join-Path $directory 'hooks.json'
        $events = @('SessionStart', 'UserPromptSubmit', 'PermissionRequest', 'Interrupt', 'Stop', 'SessionEnd')
    } else {
        $directory = if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $env:USERPROFILE '.claude' }
        $target = Join-Path $directory 'settings.json'
        $events = @('SessionStart', 'UserPromptSubmit', 'PermissionRequest', 'PostToolUse', 'PostToolUseFailure', 'Stop', 'StopFailure', 'SessionEnd')
        # Claude Code before 2.1.335 stops at startup to warn about a hook event that it does not know.
        $version = if (!$Remove -and (Get-Command claude -ErrorAction SilentlyContinue)) { claude --version }
        if ($Remove -or ("$version" -match '^(\d+\.\d+\.\d+)' -and [version]$Matches[1] -ge [version]'2.1.335')) {
            $events += 'Interrupt'
        }
    }
    if (!(Test-Path -LiteralPath $directory -PathType Container)) {
        if (!$ManagedFrom -or $Remove) {
            Write-Output "Skipped $client because $directory does not exist."
            continue
        }
        if (!$PSCmdlet.ShouldProcess($directory, "Create $client configuration directory")) { continue }
        [IO.Directory]::CreateDirectory($directory) | Out-Null
    }
    $legacyCommand = '"' + ($hook -replace '\\','/') + '" ' + $agentName
    $command = $legacyCommand
    if ($client -eq 'Codex') {
        # Encode the invocation so either cmd or PowerShell can launch paths with special characters.
        $invoke = "& '" + $hook.Replace("'", "''") + "' codex; exit " + '$LASTEXITCODE'
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($invoke))
        $command = 'powershell.exe -NoProfile -NonInteractive -EncodedCommand ' + $encoded
    }
    $exists = Test-Path -LiteralPath $target -PathType Leaf
    if (!$exists -and $Remove) { continue }
    if ($exists) {
        $file = Get-Item -LiteralPath $target
        if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Hook configuration is a link. Edit its target manually. $target"
        }
        $original = [IO.File]::ReadAllText($target)
        $settings = ConvertFrom-Json -InputObject $original
    } else {
        $settings = [pscustomobject]@{}
    }
    if ($settings -isnot [pscustomobject]) { throw "Expected a JSON settings object in $target." }
    if ($null -eq $settings.hooks) {
        if ($Remove) { continue }
        $settings | Add-Member -NotePropertyName hooks -NotePropertyValue ([pscustomobject]@{}) -Force
    }
    if ($settings.hooks -isnot [pscustomobject]) { throw "Expected a hooks object in $target." }

    $changed = $false
    foreach ($event in $events) {
        $property = $settings.hooks.PSObject.Properties[$event]
        if ($null -ne $property -and $property.Value -isnot [array]) { throw "Expected an array for $event in $target." }
        $groups = @()
        if ($property) { $groups = @($property.Value) }
        if ($legacyCommand -cne $command -and !$Remove) {
            foreach ($handler in $groups.hooks | Where-Object { $_.type -eq 'command' -and $_.command -ceq $legacyCommand }) {
                $handler.command = $command
                $changed = $true
            }
        }
        if ($Remove) {
            $kept = @(
                foreach ($group in $groups) {
                    $ours = @($group.hooks | Where-Object { $_.type -eq 'command' -and $_.command -cin @($command, $legacyCommand) })
                    if ($ours.Count) {
                        $changed = $true
                        $group.hooks = @($group.hooks | Where-Object { $_.type -ne 'command' -or $_.command -cnotin @($command, $legacyCommand) })
                        if (!$group.hooks.Count) { continue }
                    }
                    $group
                }
            )
            if ($kept.Count) { $property.Value = $kept }
            elseif ($property) { $settings.hooks.PSObject.Properties.Remove($event) }
        } elseif (!($groups.hooks | Where-Object { $_.type -eq 'command' -and $_.command -ceq $command })) {
            $timeout = if ($event -eq 'PermissionRequest') { 125 } elseif ($event -eq 'Stop') { 95 } else { 8 }
            $groups += [pscustomobject]@{ hooks = @([pscustomobject]@{ type = 'command'; command = $command; timeout = $timeout }) }
            $settings.hooks | Add-Member -NotePropertyName $event -NotePropertyValue $groups -Force
            $changed = $true
        }
    }
    if (!$changed -or !$PSCmdlet.ShouldProcess($target, 'Update Y hooks')) { continue }

    $temp = Join-Path $directory ('.y-' + [Guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllText($temp, (ConvertTo-Json -InputObject $settings -Depth 100) + [Environment]::NewLine,
            [Text.UTF8Encoding]::new($false))
        if ($exists) {
            if ([IO.File]::ReadAllText($target) -cne $original) { throw "$target changed during setup. Run setup again." }
            $backup = $target + '.y-backup-' + [DateTime]::UtcNow.ToString('yyyyMMddHHmmssfff')
            [IO.File]::Replace($temp, $target, $backup)
            Write-Output "Backup: $backup"
        } else {
            [IO.File]::Move($temp, $target)
        }
        Write-Output "Updated $target"
    } finally {
        if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) }
    }
}
if ($Remove) { return }
if ($SkillSource) {
    # y setup passes the guide for the one agent that it configures.
    $skills = if ($Agent -contains 'Codex') { Join-Path $env:USERPROFILE '.agents\skills' } else { Join-Path $directory 'skills' }
    $skillDir = Join-Path $skills 'y-windows'
    $skill = Join-Path $skillDir 'SKILL.md'
    if (!(Test-Path -LiteralPath $skill) -and $PSCmdlet.ShouldProcess($skill, 'Install the Y skill')) {
        [IO.Directory]::CreateDirectory($skillDir) | Out-Null
        [IO.File]::Copy($SkillSource, $skill)
    }
}
if ($Agent -contains 'Codex') { Write-Output 'In Codex, open /hooks and trust the Y entries.' }
Write-Output 'Restart any agent sessions that are already running.'
