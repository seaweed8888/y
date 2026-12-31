pub(super) fn recognize(
    screen: &vt100::Screen,
    yes_prompt: Option<&str>,
) -> Option<(String, &'static [u8])> {
    recognize_text(&screen.contents(), yes_prompt).or_else(|| {
        // ConPTY can mark adjacent menu rows as wrapped, so contents() joins them.
        let rows = screen
            .rows(0, screen.size().1)
            .collect::<Vec<_>>()
            .join("\n");
        recognize_text(&rows, None)
    })
}

fn recognize_text(screen: &str, yes_prompt: Option<&str>) -> Option<(String, &'static [u8])> {
    let lines: Vec<_> = screen
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let footer = *lines.last()?;
    if Some(footer) == yes_prompt {
        return Some((footer.into(), b"y\r"));
    }

    let selected = lines.iter().rposition(|line| line.starts_with("› 1. "))?;
    let choices = lines.get(selected..lines.len().checked_sub(1)?)?;
    let first = choices.first()?.strip_prefix("› 1. ")?;
    let second = choices.get(1)?.strip_prefix("2. ")?;
    let header = match footer {
        "Press enter to confirm or esc to cancel"
        | "Press enter to confirm or esc to cancel or o to open thread" => {
            codex_approval(&lines[..selected], first, second, choices.last()?)?
        }
        "enter to submit | esc to cancel" => {
            let first = first.split_whitespace().collect::<Vec<_>>().join(" ");
            let last = choices.last()?.trim_end_matches('.');
            match first.trim_end_matches('.') {
                "Allow Run the tool and continue" if last.ends_with("Cancel this tool call") => {}
                "Allow Allow this request and continue"
                    if last.ends_with("Cancel this request") => {}
                _ => return None,
            }
            lines[..selected]
                .iter()
                .rposition(|line| *line == "Field 1/1")?
        }
        _ => return None,
    };
    Some((lines[header..].join("\n"), b"\r"))
}

fn codex_approval(lines: &[&str], first: &str, second: &str, last: &str) -> Option<usize> {
    let cancel = "No, and tell Codex what to do differently (esc)";
    let header = match first {
        "Yes, proceed (y)"
            if last.ends_with(cancel) || last.ends_with("No, continue without running it (d)") =>
        {
            lines.iter().rposition(|line| {
                matches!(
                    *line,
                    "Would you like to run the following command?"
                        | "Would you like to send input to the existing terminal?"
                        | "Would you like to make the following edits?"
                ) || (line.starts_with("Would you like to send input to terminal ")
                    && line.ends_with('?'))
            })?
        }
        "Yes, just this once (y)" if last.ends_with(cancel) => lines.iter().rposition(|line| {
            line.strip_prefix("Do you want to approve network access to")
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(" \""))
        })?,
        "Yes, grant these permissions for this turn (y)"
            if second == "Yes, grant for this turn with strict auto review (r)"
                && last.ends_with("No, continue without permissions (d)") =>
        {
            lines
                .iter()
                .rposition(|line| *line == "Would you like to grant these permissions?")?
        }
        _ => return None,
    };
    // Only Codex approval menus are eligible. Explicit human review stays with the user.
    if lines[header + 1..].iter().any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("human approval required") || line.contains("requires human approval")
    }) {
        return None;
    }
    Some(header)
}

#[cfg(test)]
mod tests {
    use super::{recognize, recognize_text};

    const COMMAND: &str = "\
Would you like to run the following command?
$ git status
› 1. Yes, proceed (y)
  2. Yes, and don't ask again for this command in this session
  3. No, and tell Codex what to do differently (esc)
Press enter to confirm or esc to cancel";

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
        for screen in [COMMAND, TOOL] {
            assert_eq!(recognize_text(screen, None).unwrap().1, b"\r");
        }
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
    fn leaves_human_checkpoints_and_old_or_incomplete_menus_alone() {
        let manual = COMMAND.replace(
            "$ git status",
            "Reason: This action requires human approval\n$ git status",
        );
        assert!(recognize_text(&manual, None).is_none());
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
            assert_eq!(recognize_text(screen, None).unwrap().1, b"\r");
        }
    }

    #[test]
    fn matches_a_split_terminal_redraw_and_ignores_its_erased_menu() {
        let mut terminal = vt100::Parser::new(24, 100, 0);
        let display = format!("\x1b[2J\x1b[H{}", COMMAND.replace('\n', "\r\n"));
        for bytes in display.as_bytes().chunks(3) {
            terminal.process(bytes);
        }
        assert_eq!(recognize(terminal.screen(), None).unwrap().1, b"\r");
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
        assert_eq!(recognize(terminal.screen(), None).unwrap().1, b"\r");
    }

    #[test]
    fn requires_an_exact_opt_in_for_line_input_prompts() {
        assert!(recognize_text("Continue? [y/N]", None).is_none());
        assert!(recognize_text("Delete? [y/N]", Some("Continue? [y/N]")).is_none());
        assert_eq!(
            recognize_text("Read a report? [y/N]", Some("Read a report? [y/N]"))
                .unwrap()
                .1,
            b"y\r"
        );
    }
}
