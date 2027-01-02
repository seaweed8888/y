# Prompts and checks that the simulated agents share.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if (!$env:Y_PTY_CLI -or !$env:Y_PTY_CONTROL) { throw 'The agent did not receive the Y wrapper environment.' }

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
