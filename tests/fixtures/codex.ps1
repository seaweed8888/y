param(
    [ValidateSet('launch', 'approvals')]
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

if ($Scenario -eq 'approvals') {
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
    Assert-Manual 'the initial approval'
    Set-YAll @('to-all') 'on'
    Assert-Enter

    Show-Prompt @('Which files should I check?', 'Type your answer and press Enter')
    Assert-Manual 'the clarification question'

    Set-YAll @('to-all', 'off') 'off'
    Show-Prompt $approval
    Assert-Manual 'the approval after disarming'
    Set-YAll @('$y-to-all') 'on'
    Assert-Enter
}

[Console]::WriteLine('Y_WRAPPER_TEST_PASSED')
