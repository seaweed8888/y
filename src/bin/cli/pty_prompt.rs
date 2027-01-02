const SELECTED: &str = "› 1. ";
/// Claude Code draws the second one in a console that may lack symbols, such as the classic one.
const CLAUDE_SELECTED: [&str; 2] = ["❯ 1. Yes", "> 1. Yes"];

pub(super) fn recognize(
    screen: &vt100::Screen,
    yes_prompt: Option<&str>,
) -> Option<(String, &'static [u8])> {
    let contents = screen.contents();
    if yes_prompt.is_none()
        && CLAUDE_SELECTED
            .iter()
            .any(|choice| contents.contains(choice))
    {
        let rows: Vec<String> = screen.rows(0, screen.size().1).collect();
        // Codex can print this text, so keep looking when the menu does not match.
        if let Some(approval) = claude_approval(&rows) {
            return Some(approval);
        }
    }
    let candidate = recognize_text(&contents, yes_prompt);
    if yes_prompt.is_some() || candidate.is_some() || !contents.contains(SELECTED) {
        return candidate;
    }

    // ConPTY can mark adjacent menu rows as wrapped, so contents() joins them.
    let mut rows = String::new();
    for row in screen.rows(0, screen.size().1) {
        rows.push_str(&row);
        rows.push('\n');
    }
    recognize_text(&rows, None)
}

pub(super) fn manual_approval(screen: &vt100::Screen, bytes: &[u8]) -> bool {
    match bytes {
        b"\r" | b"\n" | b"\r\n" => recognize(screen, None).is_some(),
        _ => recognize(screen, None).is_some_and(|(_, reply)| reply == bytes),
    }
}

fn recognize_text(screen: &str, yes_prompt: Option<&str>) -> Option<(String, &'static [u8])> {
    let lines = screen
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if let Some(footer) = yes_prompt {
        return (lines.clone().next_back() == Some(footer)).then(|| (footer.into(), &b"y\r"[..]));
    }

    if !screen.contains(SELECTED) {
        return None;
    }
    let lines: Vec<_> = lines.collect();
    let selected = lines.iter().rposition(|line| line.starts_with(SELECTED))?;
    let (end, command_menu) = (selected + 1..lines.len()).rev().find_map(|start| {
        if !matches!(
            lines[start].split_whitespace().next(),
            Some("Press" | "enter")
        ) {
            return None;
        }
        match lines[start..].join(" ").as_str() {
            "Press enter to confirm or esc to cancel"
            | "Press enter to confirm or esc to cancel or o to open thread" => Some((start, true)),
            "enter to submit | esc to cancel" => Some((start, false)),
            _ => None,
        }
    })?;
    let choices = approval_choices(&lines[selected..end], "› ")?;
    let first = choices.first()?;
    let second = choices.get(1)?;
    let last = choices.last()?;
    let (header, reply): (_, &'static [u8]) = if command_menu {
        (
            codex_approval(&lines[..selected], first, second, last)?,
            b"y",
        )
    } else {
        match (first.trim_end_matches('.'), last.trim_end_matches('.')) {
            ("Allow Run the tool and continue", "Cancel Cancel this tool call")
            | ("Allow Allow this request and continue", "Cancel Cancel this request") => {}
            _ => return None,
        }
        let header = lines[..selected]
            .iter()
            .rposition(|line| *line == "Field 1/1")?;
        (header, b"\r")
    };

    Some((lines[header..].join("\n"), reply))
}

/// A Claude Code tool approval with its one-time choice selected.
fn claude_approval(rows: &[String]) -> Option<(String, &'static [u8])> {
    let lines: Vec<&str> = rows.iter().map(|row| row.trim()).collect();
    let selected = lines
        .iter()
        .rposition(|line| CLAUDE_SELECTED.contains(line))?;
    let marker = lines[selected].strip_suffix("1. Yes")?;
    // The question can wrap. Details of the request can sit right above it.
    let question = lines[..selected]
        .iter()
        .rposition(|line| line.starts_with("Do you want to "))?;
    let title = &lines[question..selected];
    if !title.last()?.ends_with('?')
        || title
            .iter()
            .any(|line| line.is_empty() || line.starts_with(['─', '╌']))
    {
        return None;
    }

    let footer = selected
        + lines[selected..].iter().rposition(|line| {
            line.starts_with("tab to amend ·") || line.starts_with("enter to confirm ·")
        })?;
    if !lines[footer..]
        .join(" ")
        .trim_end()
        .ends_with("esc to cancel")
    {
        return None;
    }
    // A long request adds a scroll hint below the choices.
    let choices: Vec<&str> = lines[selected..footer]
        .iter()
        .copied()
        .filter(|line| !line.is_empty() && !line.starts_with("↑ "))
        .collect();
    let choices = approval_choices(&choices, marker)?;
    if !matches!(
        choices.last()?.as_str(),
        "No" | "No, and tell Claude what to do differently"
    ) {
        return None;
    }

    // Rows above the dialog change while it is open, so leave them out of its identity.
    let header = rows[..selected]
        .iter()
        .rposition(|row| row.starts_with('─'))
        .unwrap_or(0);
    Some((lines[header..].join("\n"), b"1"))
}

fn approval_choices(lines: &[&str], marker: &str) -> Option<Vec<String>> {
    let mut choices = Vec::<String>::new();
    for line in lines {
        let active = line.starts_with(marker);
        let choice = line
            .trim_start_matches(marker)
            .split_once(". ")
            .and_then(|(number, label)| Some((number.parse::<usize>().ok()?, label)));
        if let Some((number, label)) = choice {
            if number != choices.len() + 1 || active != choices.is_empty() {
                return None;
            }
            choices.push(label.to_owned());
        } else {
            let choice = choices.last_mut()?;
            choice.push(' ');
            choice.push_str(line);
        }
    }
    for choice in &mut choices {
        *choice = choice.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    Some(choices)
}

fn matches_title(lines: &[&str], mut title: &str) -> bool {
    for line in lines {
        if *line == title {
            return true;
        }
        let Some(rest) = title
            .strip_prefix(line)
            .and_then(|rest| rest.strip_prefix(' '))
        else {
            return false;
        };
        title = rest;
    }
    false
}

fn codex_approval(lines: &[&str], first: &str, second: &str, last: &str) -> Option<usize> {
    let cancel = "No, and tell Codex what to do differently (esc)";
    match first {
        "Yes, proceed (y)" if last == cancel || last == "No, continue without running it (d)" => {
            (0..lines.len()).rfind(|&index| {
                [
                    "Would you like to run the following command?",
                    "Would you like to send input to the existing terminal?",
                    "Would you like to make the following edits?",
                ]
                .iter()
                .any(|title| matches_title(&lines[index..], title))
                    || (lines[index].starts_with("Would you like to send input to terminal ")
                        && lines[index].ends_with('?'))
            })
        }
        "Yes, proceed (y)"
            if second == last
                && last
                    .strip_prefix("Yes, and don't ask again for commands that start with `")
                    .and_then(|prefix| prefix.strip_suffix("` (p)"))
                    .is_some_and(|prefix| !prefix.is_empty())
                && lines.last().is_some_and(|line| {
                    line.strip_prefix("[… ")
                        .and_then(|line| line.strip_suffix(" lines] ctrl+a view all"))
                        .is_some_and(|count| count.parse::<usize>().is_ok())
                }) =>
        {
            // A long command preview can leave room for only the first two choices.
            (0..lines.len()).rfind(|&index| {
                matches_title(
                    &lines[index..],
                    "Would you like to run the following command?",
                )
            })
        }
        "Yes, just this once (y)" if last == cancel => lines.iter().rposition(|line| {
            line.strip_prefix("Do you want to approve network access to")
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(" \""))
        }),
        "Yes, grant these permissions for this turn (y)"
            if second == "Yes, grant for this turn with strict auto review (r)"
                && last == "No, continue without permissions (d)" =>
        {
            (0..lines.len()).rfind(|&index| {
                matches_title(
                    &lines[index..],
                    "Would you like to grant these permissions?",
                )
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{manual_approval, recognize, recognize_text};

    const COMMAND: &str = "\
Would you like to run the following command?
$ git status
› 1. Yes, proceed (y)
  2. Yes, and don't ask again for this command in this session
  3. No, and tell Codex what to do differently (esc)
Press enter to confirm or esc to cancel";

    #[test]
    fn attributes_manual_input_on_a_codex_command_menu() {
        let screenshot_menu = COMMAND.replace(
            "for this command in this session",
            "for commands that start with `Write-Output y-codex-unattended-check-b91e` (p)",
        );
        let mut parser = vt100::Parser::new(30, 120, 0);
        assert!(!manual_approval(parser.screen(), b"\r"));
        parser.process(screenshot_menu.replace('\n', "\r\n").as_bytes());
        assert!(manual_approval(parser.screen(), b"\r"));
        assert!(manual_approval(parser.screen(), b"y"));
        assert!(!manual_approval(parser.screen(), b"\x1b"));
        assert!(!manual_approval(parser.screen(), b"$y-to-all\r"));
    }

    const TOOL: &str = "\
Field 1/1
Allow this request?
› 1. Allow                   Run the tool and continue
  2. Allow for this session  Run the tool and remember this choice for this session
  3. Always allow            Run the tool and remember this choice for future tool calls
  4. Cancel                  Cancel this tool call
enter to submit | esc to cancel";

    #[test]
    fn recognizes_the_selected_one_time_choice_in_both_layouts() {
        assert_eq!(recognize_text(COMMAND, None).unwrap().1, b"y");
        assert_eq!(recognize_text(TOOL, None).unwrap().1, b"\r");
        let tool_once = TOOL
            .lines()
            .filter(|line| !line.contains("remember this choice"))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("  4. Cancel", "  2. Cancel");
        assert_eq!(recognize_text(&tool_once, None).unwrap().1, b"\r");
        let request = tool_once
            .replace(
                "Run the tool and continue",
                "Allow this request and continue",
            )
            .replace("Cancel this tool call", "Cancel this request");
        assert_eq!(recognize_text(&request, None).unwrap().1, b"\r");
        let moved = TOOL.replace("› 1.", "  1.").replace("  2.", "› 2.");
        assert!(recognize_text(&moved, None).is_none());
    }

    #[test]
    fn recognizes_one_time_approvals_with_human_approval_reasons() {
        for reason in [
            "Human approval required",
            "requires one-time\nhuman approval",
        ] {
            let prompt =
                COMMAND.replace("$ git status", &format!("Reason: {reason}\n$ git status"));
            assert_eq!(recognize_text(&prompt, None).unwrap().1, b"y");
        }
    }

    #[test]
    fn leaves_old_or_incomplete_menus_alone() {
        let preference = COMMAND.replace(
            "Would you like to run the following command?",
            "Should the project use a desktop app?",
        );
        assert!(recognize_text(&preference, None).is_none());
        assert!(recognize_text(&format!("{COMMAND}\nNew message"), None).is_none());
        assert!(recognize_text(COMMAND.split("Press enter").next().unwrap(), None).is_none());
        assert!(recognize_text("› 1. Yes, proceed (y)", None).is_none());
        assert!(
            recognize_text(
                &TOOL.replace("Run the tool and continue", "Other choice"),
                None
            )
            .is_none()
        );
    }

    #[test]
    fn accepts_one_time_choices_for_network_permissions_and_terminal_input() {
        let two_choices = COMMAND.replace(
            "  2. Yes, and don't ask again for this command in this session\n  3.",
            "  2.",
        );
        let terminal = two_choices.replace(
            "Would you like to run the following command?",
            "Would you like to send input to terminal 42?",
        );
        let network = two_choices
            .replace(
                "Would you like to run the following command?",
                "Do you want to approve network access to \"example.com\"?",
            )
            .replace("Yes, proceed", "Yes, just this once");
        let permissions = "\
Would you like to grant these permissions?
Permission rule: read `report.txt`
› 1. Yes, grant these permissions for this turn (y)
  2. Yes, grant for this turn with strict auto review (r)
  3. Yes, grant these permissions for this session (a)
  4. No, continue without permissions (d)
Press enter to confirm or esc to cancel";
        let wrapped_network = network.replace(" to \"example.com", " to\n\"example.\ncom");
        let background = two_choices.replace(
            "Press enter to confirm or esc to cancel",
            "Press enter to confirm or esc to cancel or o to open thread",
        );
        for screen in [
            &two_choices,
            &terminal,
            &network,
            &wrapped_network,
            &background,
            permissions,
        ] {
            assert_eq!(recognize_text(screen, None).unwrap().1, b"y");
        }
    }

    #[test]
    fn matches_wrapped_choices_and_footer() {
        let command = COMMAND
            .replace("following command?", "following\ncommand?")
            .replace("Yes, proceed (y)", "Yes,\nproceed (y)")
            .replace("what to do differently", "what to do\ndifferently")
            .replace(
                "Press enter to confirm or esc to cancel",
                "Press\nenter to confirm\nor esc to cancel",
            );
        assert_eq!(recognize_text(&command, None).unwrap().1, b"y");

        let mcp = TOOL
            .replace("Run the tool and continue", "Run the tool\nand continue")
            .replace(
                "enter to submit | esc to cancel",
                "enter to submit |\nesc to cancel",
            );
        assert_eq!(recognize_text(&mcp, None).unwrap().1, b"\r");
    }

    #[test]
    fn recognizes_clipped_choices_below_a_long_command_preview() {
        let clipped = COMMAND.replace(
            "› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for this command in this session\n  3. No, and tell Codex what to do differently (esc)",
            "[… 87 lines] ctrl+a view all\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for commands that start with `git status` (p)",
        );
        assert_eq!(recognize_text(&clipped, None).unwrap().1, b"y");
        assert!(
            recognize_text(&clipped.replace("[… 87 lines] ctrl+a view all\n", ""), None).is_none()
        );
        assert!(recognize_text(&clipped.replace(" (p)", ""), None).is_none());
    }

    #[test]
    fn matches_a_split_terminal_redraw_and_ignores_its_erased_menu() {
        let mut terminal = vt100::Parser::new(24, 100, 0);
        let display = format!("\x1b[2J\x1b[H{}", COMMAND.replace('\n', "\r\n"));
        for bytes in display.as_bytes().chunks(3) {
            terminal.process(bytes);
        }
        assert_eq!(recognize(terminal.screen(), None).unwrap().1, b"y");
        terminal.process(b"\x1b[2J\x1b[H");
        assert!(recognize(terminal.screen(), None).is_none());
    }

    #[test]
    fn recognizes_approval_when_conpty_joins_two_choice_rows() {
        let mut terminal = vt100::Parser::new(24, 100, 0);
        let selected = "› 1. Yes, proceed (y)";
        let display = COMMAND
            .replace(&format!("{selected}\n"), &format!("{selected:100}"))
            .replace('\n', "\r\n");
        terminal.process(display.as_bytes());
        assert!(recognize_text(&terminal.screen().contents(), None).is_none());
        assert_eq!(recognize(terminal.screen(), None).unwrap().1, b"y");
    }

    // Captured from Claude Code 2.1.341.
    const CLAUDE: &str = "\
● Making a file
────────────────────────────────────────
 Bash command
 Make a file
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 touch made.txt
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and always allow access to C:\\work from
      this project
   3. Yes, and switch to auto mode · auto mode handles these prompts for you
   4. No

 tab to amend · esc to cancel";

    fn claude(prompt: &str) -> Option<(String, &'static [u8])> {
        let mut parser = vt100::Parser::new(24, 80, 0);
        parser.process(prompt.replace('\n', "\r\n").as_bytes());
        recognize(parser.screen(), None)
    }

    #[test]
    fn accepts_one_time_claude_approvals() {
        let fetch = CLAUDE
            .replace("proceed?", "allow Claude to fetch this content?")
            .replace("4. No", "4. No, and tell Claude what to do differently")
            .replace("tab to amend", "enter to confirm");
        let wrapped = CLAUDE.replace("proceed?", "make this edit to\n a-long-file-name.txt?");
        let scrolled = CLAUDE.replace("4. No\n", "4. No\n ↑ 30 more lines");
        let agent = CLAUDE.replace(
            "· esc to cancel",
            "· ctrl+x ctrl+k twice to stop background agents · esc to cancel",
        );
        // Claude Code 2.1.358 adds details without a blank row below them.
        let detailed = CLAUDE.replace(
            "\n\n Do you want",
            "\n │ This tool: Web Search\n Do you want",
        );
        assert_ne!(detailed, CLAUDE);
        for prompt in [CLAUDE, &fetch, &wrapped, &scrolled, &agent, &detailed] {
            assert_eq!(claude(prompt).expect(prompt).1, b"1");
            let plain = prompt.replace('❯', ">");
            assert_eq!(claude(&plain).expect(&plain).1, b"1");
        }
        let busy = CLAUDE.replace("● Making", "✽ Making");
        assert_eq!(claude(&busy), claude(CLAUDE));
    }

    #[test]
    fn leaves_other_claude_menus_to_the_user() {
        for (from, to) in [
            // A question from Claude, a plan, a moved selection, an open comment field, other text.
            (
                "tab to amend · esc",
                "↑/↓ to navigate · enter to select · esc",
            ),
            ("Do you want to proceed?", "Exit plan mode?"),
            ("4. No", "4. Type something else"),
            ("❯ 1. Yes\n   2.", "  1. Yes\n ❯ 2."),
            ("❯ 1. Yes\n", "❯ 1. Yes, and then\n"),
            ("esc to cancel", "esc to cancel\nNew message"),
        ] {
            let prompt = CLAUDE.replace(from, to);
            assert_ne!(prompt, CLAUDE);
            assert!(claude(&prompt).is_none(), "{prompt}");
            assert!(claude(&prompt.replace('❯', ">")).is_none(), "{prompt}");
        }
    }

    #[test]
    fn requires_an_exact_opt_in_for_line_input_prompts() {
        assert!(recognize_text("Continue? [y/N]", None).is_none());
        assert!(recognize_text("Delete? [y/N]", Some("Continue? [y/N]")).is_none());
        assert!(recognize_text(COMMAND, Some("Continue? [y/N]")).is_none());
        assert_eq!(
            recognize_text("Read a report? [y/N]", Some("Read a report? [y/N]"))
                .unwrap()
                .1,
            b"y\r"
        );
    }
}
