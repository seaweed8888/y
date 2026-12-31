param(
    [ValidateSet('launch', 'approvals', 'armed')]
    [string]$Scenario = 'launch',
    [string]$Forwarded
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if (!$env:Y_PTY_CLI -or !$env:Y_PTY_CONTROL) { throw 'Codex did not receive the Y wrapper environment.' }

function Show-Prompt([string[]]$Lines) {
    [Console]::Clear()
    foreach ($line in $Lines) { [Console]::WriteLine($line) }
}

function Assert-Manual([string]$Prompt) {
    Start-Sleep -Milliseconds 750
    if ([Console]::KeyAvailable) { throw "Y answered $Prompt without a user response." }
}

function Assert-Approval([ConsoleKey]$Key) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (![Console]::KeyAvailable -and $timer.Elapsed.TotalSeconds -lt 5) {
        Start-Sleep -Milliseconds 20
    }
    if (![Console]::KeyAvailable -or [Console]::ReadKey($true).Key -ne $Key) {
        throw 'Y did not submit the one-time approval.'
    }
}

function Set-YAll([string[]]$Command, [string]$Expected) {
    $status = & $env:Y_PTY_CLI @Command
    if ($LASTEXITCODE -ne 0 -or $status -cne "Y all is $Expected for this PTY session.") {
        throw "Unexpected Y all response: $status"
    }
}

if ($Scenario -ne 'launch') {
    if ($Forwarded -cne 'words with spaces') { throw 'y codex changed a forwarded argument.' }
    $approval = @(
        'Would you like to run the following command?'
        '$ git status'
        "$([char]0x203a) 1. Yes, proceed (y)"
        '  2. Yes, and don''t ask again for this command in this session'
        '  3. No, and tell Codex what to do differently (esc)'
        'Press enter to confirm or esc to cancel'
    )

    Show-Prompt $approval
    if ($Scenario -eq 'approvals') {
        Assert-Manual 'the approval before opting in'
        Set-YAll @('$y-to-all') 'on'
    }
    Assert-Approval Y
    Assert-Manual 'the approved prompt before its redraw'
    Show-Prompt $approval
    Assert-Approval Y
    Assert-Manual 'the redrawn prompt after approval'

    $command = 1..16 | ForEach-Object { "Write-Output 'Approved test command line $_'" }
    Show-Prompt (@('Working 00', $approval[0], 'Environment: local', 'Reason: Read the report') +
        $command + $approval[2..($approval.Length - 1)])
    for ($i = 1; $i -le 24; $i++) {
        [Console]::SetCursorPosition(0, 0)
        [Console]::Write(('Working {0:D2}' -f $i))
        Start-Sleep -Milliseconds 25
    }
    if (![Console]::KeyAvailable) { throw 'An unrelated status redraw delayed the approval.' }
    Assert-Approval Y

    Show-Prompt @(
        'Would you like to grant these permissions?'
        'Permission rule: read report.txt'
        "$([char]0x203a) 1. Yes, grant these permissions for this turn (y)"
        '  2. Yes, grant for this turn with strict auto review (r)'
        '  3. Yes, grant these permissions for this session (a)'
        '  4. No, continue without permissions (d)'
        'Press enter to confirm or esc to cancel'
    )
    Assert-Approval Y
    Show-Prompt @(
        'Field 1/1'
        'Allow this request?'
        "$([char]0x203a) 1. Allow   Run the tool and continue"
        '  2. Cancel  Cancel this tool call'
        'enter to submit | esc to cancel'
    )
    Assert-Approval Enter

    Show-Prompt @(
        'Which header do you prefer?'
        "$([char]0x203a) 1. Compact"
        '  2. Detailed'
        'enter to submit | esc to cancel'
    )
    Assert-Manual 'the multiple-choice question'

    Set-YAll @('$y-to-all', 'off') 'off'
    Show-Prompt $approval
    Assert-Manual 'the approval after disarming'
    Set-YAll @('$y-to-all') 'on'
    Assert-Approval Y
}

[Console]::WriteLine('Y_WRAPPER_TEST_PASSED')
