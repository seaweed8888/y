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

function Assert-Enter {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (![Console]::KeyAvailable -and $timer.Elapsed.TotalSeconds -lt 5) {
        Start-Sleep -Milliseconds 20
    }
    if (![Console]::KeyAvailable -or [Console]::ReadKey($true).Key -ne [ConsoleKey]::Enter) {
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

    if ($Scenario -eq 'approvals') {
        Set-YAll @('to-all', 'off') 'off'
    }
    Show-Prompt $approval
    if ($Scenario -eq 'approvals') {
        Assert-Manual 'the approval while disarmed'
        Set-YAll @('to-all') 'on'
    }
    Assert-Enter
    Assert-Manual 'the already approved prompt before its redraw'
    Show-Prompt $approval
    Assert-Enter
    Assert-Manual 'the redrawn prompt after approval'

    Show-Prompt @(
        'Would you like to grant these permissions?'
        'Permission rule: read report.txt'
        "$([char]0x203a) 1. Yes, grant these permissions for this turn (y)"
        '  2. Yes, grant for this turn with strict auto review (r)'
        '  3. Yes, grant these permissions for this session (a)'
        '  4. No, continue without permissions (d)'
        'Press enter to confirm or esc to cancel'
    )
    Assert-Enter
    Show-Prompt @(
        'Field 1/1'
        'Allow this request?'
        "$([char]0x203a) 1. Allow   Run the tool and continue"
        '  2. Cancel  Cancel this tool call'
        'enter to submit | esc to cancel'
    )
    Assert-Enter

    Show-Prompt @(
        'Which header do you prefer?'
        "$([char]0x203a) 1. Compact"
        '  2. Detailed'
        'enter to submit | esc to cancel'
    )
    Assert-Manual 'the multiple-choice question'

    Set-YAll @('to-all', 'off') 'off'
    Show-Prompt $approval
    Assert-Manual 'the approval after disarming'
    Set-YAll @('$y-to-all') 'on'
    Assert-Enter
}

[Console]::WriteLine('Y_WRAPPER_TEST_PASSED')
