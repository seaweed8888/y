[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Codex', 'Claude')]
    [string[]]$Agent = @('Codex', 'Claude'),
    [switch]$Remove
)

$ErrorActionPreference = 'Stop'
$hook = Join-Path $PSScriptRoot 'out\YHook.exe'
if (!$Remove -and !(Test-Path -LiteralPath $hook -PathType Leaf)) {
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
    }
    if (!(Test-Path -LiteralPath $directory -PathType Container)) {
        Write-Output "Skipped $client because $directory does not exist."
        continue
    }
    $command = '"' + ($hook -replace '\\','/') + '" ' + $agentName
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
        if ($Remove) {
            $kept = @(
                foreach ($group in $groups) {
                    $ours = @($group.hooks | Where-Object { $_.type -eq 'command' -and $_.command -ceq $command })
                    if ($ours.Count) {
                        $changed = $true
                        $group.hooks = @($group.hooks | Where-Object { $_.type -ne 'command' -or $_.command -cne $command })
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
if (!$Remove -and $Agent -contains 'Codex') {
    Write-Output 'In Codex, open /hooks and trust the Y entries. Restart any agent sessions that are already running.'
}
