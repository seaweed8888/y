[CmdletBinding()]
param(
    [string]$DesktopExe,
    [string]$HookExe,
    [string]$Screenshots
)
$ErrorActionPreference = 'Stop'
if (!$DesktopExe) { $DesktopExe = Join-Path $PSScriptRoot '..\out\Y.exe' }
if (!$HookExe) { $HookExe = Join-Path $PSScriptRoot '..\out\YHook.exe' }
Add-Type -AssemblyName System.Drawing,System.Windows.Forms,Accessibility
Add-Type -ReferencedAssemblies Accessibility @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class YSmoke {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, StringBuilder l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, string l);
    [DllImport("oleacc.dll")] private static extern int AccessibleObjectFromWindow(IntPtr window, uint objectId, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out Accessibility.IAccessible accessible);
    public static void InvokeButton(IntPtr window) {
        Guid iid = typeof(Accessibility.IAccessible).GUID;
        Accessibility.IAccessible accessible;
        int result = AccessibleObjectFromWindow(window, 0xFFFFFFFC, ref iid, out accessible);
        if (result < 0) Marshal.ThrowExceptionForHR(result);
        if ((int)accessible.get_accRole(0) != 0x2B) throw new InvalidOperationException("Expected a native push button.");
        accessible.accDoDefaultAction(0);
    }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
}
'@
[void][YSmoke]::SetThreadDpiAwarenessContext([IntPtr](-4))
$desktop = Start-Process -FilePath (Resolve-Path -LiteralPath $DesktopExe) -PassThru
$clients = [Collections.Generic.List[Diagnostics.Process]]::new()
function Window($name) {
    $window = [YSmoke]::FindWindow('Y.Native.Window', $name)
    $owner = [uint32]0
    [void][YSmoke]::GetWindowThreadProcessId($window, [ref]$owner)
    if ($owner -eq $desktop.Id -and [YSmoke]::IsWindowVisible($window)) { $window }
}
function Wait-For([scriptblock]$check, [string]$label) {
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    while ($timeout.ElapsedMilliseconds -lt 6500) {
        $value = & $check
        if ($null -ne $value -and $value -ne $false) { return $value }
        Start-Sleep -Milliseconds 65
    }
    throw "Timed out waiting for $label. Desktop exited: $($desktop.HasExited)"
}
function Hook($agent, $event, $id, $folder, $body, $tool = 'Bash', $description = 'Read the local changes before continuing.') {
    $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $HookExe), $agent)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $process = [Diagnostics.Process]::Start($start)
    $clients.Add($process)
    if ($event) {
        $payload = @{
            hook_event_name = $event; session_id = $id; cwd = $folder; tool_name = $tool;
            tool_input = @{command = $body; description = $description}; last_assistant_message = $body
        }
        # Claude Code names a call only after it runs.
        if ($event -eq 'PostToolUse') { $payload.tool_use_id = 'toolu_1' }
        $payload | ConvertTo-Json -Compress | ForEach-Object { $process.StandardInput.WriteLine($_) }
    }
    $process.StandardInput.Close()
    $process
}
function Invoke-Button($window, $id) {
    $child = [YSmoke]::GetDlgItem($window, $id)
    if ($child -eq [IntPtr]::Zero -or ![YSmoke]::IsWindowVisible($child)) { throw "Control $id is missing." }
    [YSmoke]::InvokeButton($child)
}
function Read-Control($window, $id) {
    $value = [Text.StringBuilder]::new(16384)
    [void][YSmoke]::SendMessage([YSmoke]::GetDlgItem($window, $id), 0xD, [IntPtr]$value.Capacity, $value)
    $value.ToString()
}
function Write-Control($window, $id, $value) {
    [void][YSmoke]::SendMessage([YSmoke]::GetDlgItem($window, $id), 0xC, [IntPtr]::Zero, [string]$value)
}
function Result($process) {
    if (!$process.WaitForExit(6500)) { throw "Hook $($process.Id) did not return." }
    $output = $process.StandardOutput.ReadToEnd().Trim()
    if ($process.ExitCode) { throw "Hook $($process.Id) failed with exit code $($process.ExitCode). $output" }
    $output
}
function Capture($window, $name) {
    if (!$Screenshots) { return }
    $rect = [YSmoke+Rect]::new()
    [void][YSmoke]::GetWindowRect($window, [ref]$rect)
    $bitmap = [Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $graphics.GetHdc()
    try {
        if (![YSmoke]::PrintWindow($window, $dc, 2)) { throw "Failed to capture $name." }
    } finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
    try { $bitmap.Save((Join-Path $Screenshots "$name.png"), [Drawing.Imaging.ImageFormat]::Png) }
    finally { $bitmap.Dispose() }
}
$inputEncoding = [Console]::InputEncoding
try {
    # The hook reads UTF-8 JSON. The runner's console encoding can prepend a byte order mark.
    [Console]::InputEncoding = [Text.UTF8Encoding]::new($false)
    if ($Screenshots) { [IO.Directory]::CreateDirectory($Screenshots) | Out-Null }
    $dashboard = Wait-For { Window 'Y' } 'the dashboard'
    Capture $dashboard 'empty'
    [void][YSmoke]::ShowWindow($dashboard, 6)
    $trayLaunch = Start-Process -FilePath (Resolve-Path -LiteralPath $DesktopExe) -ArgumentList '--tray' -WindowStyle Hidden -PassThru
    try {
        if (!$trayLaunch.WaitForExit(6500) -or $trayLaunch.ExitCode) { throw 'Repeated tray launch failed.' }
        if (![YSmoke]::IsIconic($dashboard)) { throw 'Repeated tray launch opened the dashboard.' }
    } finally {
        if (!$trayLaunch.HasExited) { $trayLaunch.Kill() }
        $trayLaunch.Dispose()
    }
    [void][YSmoke]::ShowWindow($dashboard, 9)
    $list = [YSmoke]::GetDlgItem($dashboard, 106)
    $filter = [YSmoke]::GetDlgItem($dashboard, 105)
    [void](Result (Hook codex SessionStart 'codex-session-1122' 'C:\Projects\atlas-api'))
    $null = Wait-For { [YSmoke]::SendMessage($list, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 1 } 'the Codex session'
    [void](Result (Hook claude SessionStart 'claude-session-3344' 'C:\Projects\studio-web'))
    $null = Wait-For { [YSmoke]::SendMessage($list, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 2 } 'the Claude session'
    foreach ($choice in @(@(2, 'C:\Projects\studio-web'), @(1, 'C:\Projects\atlas-api'), @(0, 'C:\Projects\atlas-api'))) {
        [void][YSmoke]::SendMessage($filter, 0x14E, [IntPtr]$choice[0], [IntPtr]::Zero)
        [void][YSmoke]::PostMessage($dashboard, 0x111, [IntPtr]((1 -shl 16) -bor 105), $filter)
        $null = Wait-For { (Read-Control $dashboard 108) -eq $choice[1] } 'the selected workspace'
    }
    $a = Hook codex PermissionRequest 'codex-session-1122' 'C:\Projects\atlas-api' 'git diff --stat'
    $b = Hook claude PermissionRequest 'claude-session-3344' 'C:\Projects\studio-web' 'npm run lint'
    $null = Wait-For { (Read-Control $dashboard 102) -like '2 waiting*' } 'two pending approvals'
    Capture $dashboard 'dashboard'
    Invoke-Button $dashboard 109
    if (((Result $a) | ConvertFrom-Json).hookSpecificOutput.decision.behavior -ne 'allow' -or $b.HasExited) {
        throw 'Repeat Y did not stay in the selected session.'
    }
    [void][YSmoke]::ShowWindow($dashboard, 6)
    $popup = Wait-For { Window 'Y request' } 'the bottom-right popup'
    $null = Wait-For { (Read-Control $popup 202) -eq 'C:\Projects\studio-web' } 'Claude workspace attribution'
    $rect = [YSmoke+Rect]::new()
    [void][YSmoke]::GetWindowRect($popup, [ref]$rect)
    $work = [Windows.Forms.Screen]::FromPoint([Drawing.Point]::new($rect.Left, $rect.Top)).WorkingArea
    if (($work.Right - $rect.Right) -notin (0..35) -or ($work.Bottom - $rect.Bottom) -notin (0..35)) {
        throw 'Popup did not land in the bottom-right work area.'
    }
    Capture $popup 'popup'
    Invoke-Button $popup 209
    if (((Result $b) | ConvertFrom-Json).hookSpecificOutput.decision.behavior -ne 'deny') { throw 'Claude did not receive Deny.' }

    $next = Hook codex PermissionRequest 'codex-session-1122' 'C:\Projects\atlas-api' 'git status --short'
    if (((Result $next) | ConvertFrom-Json).hookSpecificOutput.decision.behavior -ne 'allow') { throw 'Repeat did not persist.' }
    $stop = Hook codex Stop 'codex-session-1122' 'C:\Projects\atlas-api' 'The changes are ready for review.'
    $popup = Wait-For { Window 'Y request' } 'the completion popup'
    $null = Wait-For { (Read-Control $popup 203) -eq 'Codex finished' } 'the completion text'
    Write-Control $popup 205 'Run the tests next.'
    $extra = Hook codex PermissionRequest 'codex-session-7788' 'D:\Projects\atlas-api' ('Get-ChildItem -LiteralPath . -Name ' * 12) 'mcp__workspace_tools__select_files_and_prepare_the_local_preview' (('A long request description. ' * 14) + 'Last detail.')
    $null = Wait-For { (Read-Control $popup 211) -eq '+1' } 'the queued permission'
    if ((Read-Control $popup 205) -ne 'Run the tests next.') { throw 'The completion draft was lost.' }
    Capture $popup 'reply'
    Invoke-Button $popup 210
    if (((Result $stop) | ConvertFrom-Json).reason -notlike '*Run the tests next.*') { throw 'Codex did not receive the reply.' }
    $null = Wait-For { (Read-Control $popup 202) -eq 'D:\Projects\atlas-api' } 'the second atlas-api path'
    $long = Read-Control $popup 204
    if ($long -notlike '*Last detail.*' -or $long -notlike '*mcp__workspace_tools*') { throw 'Long details were unavailable.' }
    [void][YSmoke]::SendMessage([YSmoke]::GetDlgItem($popup, 204), 0xB6, [IntPtr]0, [IntPtr]500)
    Capture $popup 'popup-long'
    Invoke-Button $popup 209
    if (((Result $extra) | ConvertFrom-Json).hookSpecificOutput.decision.behavior -ne 'deny') { throw 'Wrong workspace received the denial.' }

    $question = Hook 'ask "Which deployment target?"' $null
    $popup = Wait-For { Window 'Y request' } 'the Ask popup'
    Write-Control $popup 205 'Staging'
    Invoke-Button $popup 210
    if ((Result $question) -ne 'Staging') { throw 'Ask did not receive its reply.' }
    $studio = 'claude-session-3344', 'C:\Projects\studio-web'
    $answered = Hook claude PermissionRequest @studio 'touch made.txt'
    $null = Wait-For { Window 'Y request' } 'the Claude request'
    [void](Result (Hook claude PostToolUse @studio 'touch other.txt'))
    Start-Sleep -Milliseconds 300
    if ($answered.HasExited) { throw 'Another finished call withdrew a Claude request.' }
    [void](Result (Hook claude PostToolUse @studio 'touch made.txt'))
    if (Result $answered) { throw 'A request answered in Claude Code must return no decision.' }
    $interrupted = Hook claude PermissionRequest @studio 'touch made.txt'
    $null = Wait-For { Window 'Y request' } 'the interrupted Claude request'
    [void](Result (Hook claude Interrupt @studio ''))
    if (Result $interrupted) { throw 'An interrupted Claude request must return no decision.' }
    $null = Wait-For { !(Window 'Y request') } 'the withdrawn requests to disappear'

    $stop = Hook claude Stop @studio 'The page is ready.'
    $popup = Wait-For { Window 'Y request' } 'the Claude completion popup'
    $null = Wait-For { (Read-Control $popup 203) -eq 'Claude Code finished' } 'the Claude completion text'
    Write-Control $popup 205 'Publish it.'
    Invoke-Button $popup 210
    if (((Result $stop) | ConvertFrom-Json).hookSpecificOutput.additionalContext -notlike '*Publish it.*') {
        throw 'Claude Code did not receive the reply.'
    }
    [void][YSmoke]::ShowWindow($dashboard, 9)
    # The restored list is rebuilt with the session that arrived while it was minimized.
    $null = Wait-For { [YSmoke]::SendMessage($list, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq 3 } 'the restored session list'
    [void][YSmoke]::SendMessage($list, 0x186, [IntPtr]1, [IntPtr]::Zero)
    [void][YSmoke]::PostMessage($dashboard, 0x111, [IntPtr]((1 -shl 16) -bor 106), $list)
    $null = Wait-For { (Read-Control $dashboard 108) -eq $studio[1] } 'the Claude session'
    Invoke-Button $dashboard 109
    $repeated = Hook claude PermissionRequest @studio 'npm test'
    if (((Result $repeated) | ConvertFrom-Json).hookSpecificOutput.decision.behavior -ne 'allow') { throw 'Repeat Y did not answer Claude Code.' }
    Invoke-Button $dashboard 109
    $null = Wait-For { (Read-Control $dashboard 109) -eq 'Turn on' } 'Repeat Y to turn off for Claude Code'
    [void][YSmoke]::ShowWindow($dashboard, 6)

    $closing = Hook claude PermissionRequest 'claude-session-3344' 'C:\Projects\studio-web' 'git status'
    $popup = Wait-For { Window 'Y request' } 'the interruptible popup'
    $closing.Kill()
    $closing.WaitForExit()
    $null = Wait-For { !(Window 'Y request') } 'the disconnected hook to disappear'
    [void][YSmoke]::ShowWindow($dashboard, 9)
    $final = Hook claude PermissionRequest 'claude-session-3344' 'C:\Projects\studio-web' 'git status'
    $null = Wait-For { (Read-Control $dashboard 102) -like '1 waiting*' } 'the last pending request'
    Invoke-Button $dashboard 103
    if ((Result $final) -or (Read-Control $dashboard 103) -ne 'Resume Y') { throw 'Pause did not hand the request back.' }
    Invoke-Button $dashboard 103
    $last = Hook codex PermissionRequest 'codex-session-1122' 'C:\Projects\atlas-api' 'git status'
    $null = Wait-For { (Read-Control $dashboard 102) -like '1 waiting*' } 'the resumed session'
    Start-Sleep -Milliseconds 2300
    if ($last.HasExited) { throw 'Resume re-armed Repeat Y.' }
    $yAll = Hook '$y-to-all' $null
    if ((Result $yAll) -ne 'Y all is on for local Y requests.' -or $yAll.ExitCode -ne 0) { throw 'Y all did not turn on.' }
    $local = Hook 'request "Open the local report?"' $null
    if ((Result $local) -ne 'allow' -or $local.ExitCode -ne 0 -or $last.HasExited) {
        throw 'Y all did not stay limited to direct Y requests.'
    }
    Invoke-Button $dashboard 103
    if (Result $last) { throw 'Pause did not hand the remaining hook back.' }
    Invoke-Button $dashboard 103
    $previousCount = [YSmoke]::SendMessage($list, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
    $local = Hook 'request "Check dashboard Y all?"' $null
    $null = Wait-For { [YSmoke]::SendMessage($list, 0x18B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32() -eq ($previousCount + 1) } 'the direct request session'
    [void][YSmoke]::SendMessage($list, 0x186, [IntPtr]$previousCount, [IntPtr]::Zero)
    [void][YSmoke]::PostMessage($dashboard, 0x111, [IntPtr]((1 -shl 16) -bor 106), $list)
    $repeat = [YSmoke]::GetDlgItem($dashboard, 109)
    $null = Wait-For {
        [YSmoke]::IsWindowVisible($repeat) -and (Read-Control $dashboard 110) -eq 'Y all' -and
            (Read-Control $dashboard 109) -eq 'Turn on'
    } 'the dashboard Y all control'
    Invoke-Button $dashboard 109
    $null = Wait-For { (Read-Control $dashboard 109) -eq 'Turn off' } 'Y all to turn on'
    Invoke-Button $dashboard 109
    $null = Wait-For { (Read-Control $dashboard 109) -eq 'Turn on' } 'Y all to turn off'
    Start-Sleep -Milliseconds 1200
    if ($local.HasExited) { throw 'The dashboard did not disarm the direct request.' }
    Invoke-Button $dashboard 109
    if ((Result $local) -ne 'allow') { throw 'The dashboard did not allow the direct request.' }

    'Windows smoke passed: CLI and dashboard Y all, workspace filtering, Repeat Y, popup placement, replies, Claude Code answers and interrupts, Ask, cancellation, and pause.'
} finally {
    foreach ($client in $clients) { if (!$client.HasExited) { $client.Kill(); $client.WaitForExit() }; $client.Dispose() }
    if (!$desktop.HasExited) { $desktop.Kill(); $desktop.WaitForExit() }
    $desktop.Dispose()
    [Console]::InputEncoding = $inputEncoding
}
