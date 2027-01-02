param(
    [ValidateSet('launch', 'approvals', 'line', 'console', 'status', 'paint')]
    [string]$Scenario = 'launch',
    [string]$Forwarded
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
if (!$env:Y_PTY_CLI -or !$env:Y_PTY_CONTROL) { throw 'Codex did not receive the Y wrapper environment.' }
if ($Scenario -eq 'launch' -and $env:Y_TEST_NO_DAEMON) {
    throw 'Plain y codex must let Codex use its background server.'
}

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

if ($Scenario -eq 'launch') {
    Show-Prompt @(
        'Would you like to run the following command?'
        '$ Write-Output Y_WRAPPER_APPROVAL'
        "$([char]0x203a) 1. Yes, proceed (y)"
        '  2. Yes, and don''t ask again for this command in this session'
        '  3. No, and tell Codex what to do differently (esc)'
        'Press enter to confirm or esc to cancel'
    )
    Assert-Approval Y
} elseif ($Scenario -eq 'console') {
    Add-Type -Name ConsoleMode -Namespace YTest -MemberDefinition @'
        [System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError = true)]
        public static extern System.IntPtr GetStdHandle(int handle);
        [System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool GetConsoleMode(System.IntPtr handle, out uint mode);
        [System.Runtime.InteropServices.DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool SetConsoleMode(System.IntPtr handle, uint mode);
        [System.Runtime.InteropServices.DllImport("kernel32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
        public static extern bool ReadConsoleOutputCharacter(System.IntPtr handle, System.Text.StringBuilder text,
            uint count, int position, out uint read);
'@
    $output = [YTest.ConsoleMode]::GetStdHandle(-11)
    [uint32]$mode = 0
    if (![YTest.ConsoleMode]::GetConsoleMode($output, [ref]$mode) -or
        ![YTest.ConsoleMode]::SetConsoleMode($output, $mode -band (-bnot 4))) {
        throw 'Could not disable terminal escape processing before launch.'
    }
    $info = [Diagnostics.ProcessStartInfo]::new($env:Y_PTY_CLI)
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.Arguments = "run -- powershell.exe -NoProfile -File `"$PSCommandPath`" paint"
    $child = [Diagnostics.Process]::Start($info)
    try {
        $child.StandardInput.Close()
        $position = ([Console]::WindowWidth - 10) -bor (5 -shl 16)
        $text = [Text.StringBuilder]::new(10)
        [uint32]$read = 0
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $edge = ''
        while ($timer.Elapsed.TotalSeconds -lt 8 -and !$child.WaitForExit(25)) {
            [void]$text.Clear()
            if ([YTest.ConsoleMode]::ReadConsoleOutputCharacter($output, $text, 10, $position, [ref]$read)) {
                $edge = $text.ToString(0, [int]$read)
                if ($edge -ceq 'RIGHT EDGE') { break }
            }
        }
        if ($edge -cne 'RIGHT EDGE') { throw "Terminal frame clipped the right edge: '$edge'." }
        if (!$child.WaitForExit(8000)) {
            throw 'Nested wrapper with redirected input did not exit.'
        }
        if ($child.ExitCode -ne 0) { throw 'Nested wrapper failed to paint.' }
    } finally {
        if (!$child.HasExited) { $child.Kill() }
        $child.Dispose()
        [void][YTest.ConsoleMode]::SetConsoleMode($output, $mode)
    }
} elseif ($Scenario -eq 'paint') {
    [Console]::Clear()
    [Console]::SetCursorPosition([Console]::WindowWidth - 10, 5)
    [Console]::ForegroundColor = [ConsoleColor]::Magenta
    [Console]::Write('RIGHT EDGE')
    [Console]::ResetColor()
    [Console]::SetCursorPosition(0, 6)
    Start-Sleep -Milliseconds 500
    return
} elseif ($Scenario -eq 'line') {
    Show-Prompt @('Continue? [y/N]')
    Assert-Manual 'the exact prompt before opting in'
    Set-YAll @('to-all') 'on'
    Assert-Approval Y
    Assert-Approval Enter
    Show-Prompt @('Different question? [y/N]')
    Assert-Manual 'a different line prompt'
} elseif ($Scenario -eq 'approvals') {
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
    for ($i = 25; $i -le 54; $i++) {
        [Console]::SetCursorPosition(0, 0)
        [Console]::Write(('Working {0:D2}' -f $i))
        Start-Sleep -Milliseconds 25
    }
    Assert-Manual 'the same approved prompt during status redraws'

    [Console]::Clear()
    Start-Sleep -Milliseconds 300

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
    foreach ($title in @(
        'Would you like to send input to terminal 42?',
        'Would you like to make the following edits?'
    )) {
        Show-Prompt (@($title) + $approval[1..($approval.Length - 1)])
        Assert-Approval Y
    }
    Show-Prompt @(
        'Do you want to approve network access to "example.com"?'
        "$([char]0x203a) 1. Yes, just this once (y)"
        '  2. No, and tell Codex what to do differently (esc)'
        'Press enter to confirm or esc to cancel'
    )
    Assert-Approval Y
    Show-Prompt (@($approval[0], 'Reason: Human approval required') + $approval[1..($approval.Length - 1)])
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
if ($Scenario -eq 'status') { exit 3010 }
