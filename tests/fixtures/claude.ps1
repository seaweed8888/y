param(
    [ValidateSet('launch', 'approvals')]
    [string]$Scenario = 'launch',
    [string]$Forwarded
)

. (Join-Path $PSScriptRoot 'prompts.ps1')
if ($env:CODEX_THREAD_ID) { throw 'Claude Code received the thread of the Codex session that started Y.' }

$rule = "$([char]0x2500)" * 60
$mark = [char]0x276f
$dot = [char]0xb7

# The layout that Claude Code 2.1.341 and 2.1.358 draw.
function Get-Request([string]$Question, [string[]]$Details = @('Bash command', 'touch made.txt', ''), [string]$Last = 'No', [string]$Footer = 'tab to amend') {
    @($rule) + ($Details | ForEach-Object { " $_" }) + @(
        " $Question"
        " $mark 1. Yes"
        '   2. Yes, and don''t ask again for this tool in this project'
        "   3. $Last"
        ''
        " $Footer $dot esc to cancel"
    )
}

$command = Get-Request 'Do you want to proceed?'
Show-Prompt $command
Assert-Approval D1

if ($Scenario -eq 'approvals') {
    if ($Forwarded -cne 'words with spaces') { throw 'y claude changed a forwarded argument.' }
    Show-Prompt (Get-Request 'Do you want to make this edit to report.txt?')
    Assert-Approval D1
    Show-Prompt (Get-Request 'Do you want to allow Claude to fetch this content?' -Last 'No, and tell Claude what to do differently' -Footer 'enter to confirm')
    Assert-Approval D1
    Show-Prompt (Get-Request 'Do you want to proceed?' -Details 'Tool use', 'Web Search("example")', "$([char]0x2502) This tool: Web Search")
    Assert-Approval D1

    # The marker in a console that may lack symbols.
    Show-Prompt ($command -replace $mark, '>')
    Assert-Approval D1

    Show-Prompt (Get-Request 'Do you want to deploy?' -Footer "up/down to navigate $dot enter to select")
    Assert-Manual 'the multiple-choice question'
    Show-Prompt (Get-Request 'Exit plan mode?')
    Assert-Manual 'the plan'

    Set-YAll @('to-all', 'off') 'off'
    Show-Prompt $command
    Assert-Manual 'the approval after disarming'
    Set-YAll @('to-all') 'on'
    Assert-Approval D1

    foreach ($level in @(
        @('manual mode', 'Manual'),
        @('accept edits', 'Accept edits'),
        @('plan mode', 'Plan'),
        @('auto mode', 'Auto'),
        @('don''t ask', 'Don''t ask'),
        @('bypass permissions', 'Bypass permissions')
    )) {
        Show-Prompt @($rule, "$mark ", $rule, "  $($level[0]) on (shift+tab to cycle)")
        $reported = & $env:Y_PTY_CLI perms
        if ($LASTEXITCODE -ne 0 -or $reported -cne $level[1]) {
            throw "y perms printed '$reported' while Claude Code showed '$($level[0])'."
        }
    }
}

[Console]::WriteLine('Y_WRAPPER_TEST_PASSED')
