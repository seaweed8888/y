pub(super) fn recognize(screen: &str, yes_prompt: Option<&str>) -> Option<(String, &'static [u8])> {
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
    let choices = &lines[selected..lines.len().checked_sub(1)?];
    let first = choices.first()?.strip_prefix("› 1. ")?;
    let second = choices.get(1)?.strip_prefix("2. ")?;
    let header = match footer {
        "Press enter to confirm or esc to cancel"
            if first == "Yes, proceed (y)"
                && second.starts_with("Yes, and don't ask again ")
                && choices
                    .last()?
                    .ends_with("No, and tell Codex what to do differently (esc)") =>
        {
            lines[..selected].iter().rposition(|line| {
                matches!(
                    *line,
                    "Would you like to run the following command?"
                        | "Would you like to make the following edits?"
                )
            })?
        }
        "enter to submit | esc to cancel"
            if first
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .trim_end_matches('.')
                == "Allow Run the tool and continue"
                && (second.starts_with("Allow for this session ")
                    || second.starts_with("Always allow "))
                && choices
                    .last()?
                    .trim_end_matches('.')
                    .ends_with("Cancel this tool call") =>
        {
            lines[..selected]
                .iter()
                .rposition(|line| *line == "Field 1/1")?
        }
        _ => return None,
    };
    Some((lines[header..].join("\n"), b"\r"))
}

#[cfg(test)]
mod tests {
    use super::recognize;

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
            assert_eq!(recognize(screen, None).unwrap().1, b"\r");
        }
        let moved = TOOL.replace("› 1.", "  1.").replace("  2.", "› 2.");
        assert!(recognize(&moved, None).is_none());
    }

    #[test]
    fn leaves_human_checkpoints_and_old_or_incomplete_menus_alone() {
        let manual = COMMAND
            .lines()
            .filter(|line| !line.contains("don't ask again"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(recognize(&manual, None).is_none());
        assert!(recognize(&format!("{COMMAND}\nNew message"), None).is_none());
        assert!(recognize(COMMAND.split("Press enter").next().unwrap(), None).is_none());
        assert!(
            recognize(
                &TOOL.replace("Run the tool and continue", "Other choice"),
                None
            )
            .is_none()
        );
    }

    #[test]
    fn matches_a_split_terminal_redraw_and_ignores_its_erased_menu() {
        let mut terminal = vt100::Parser::new(24, 100, 0);
        let display = format!("\x1b[2J\x1b[H{}", COMMAND.replace('\n', "\r\n"));
        for bytes in display.as_bytes().chunks(3) {
            terminal.process(bytes);
        }
        assert_eq!(
            recognize(&terminal.screen().contents(), None).unwrap().1,
            b"\r"
        );
        terminal.process(b"\x1b[2J\x1b[H");
        assert!(recognize(&terminal.screen().contents(), None).is_none());
    }

    #[test]
    fn requires_an_exact_opt_in_for_line_input_prompts() {
        assert!(recognize("Continue? [y/N]", None).is_none());
        assert!(recognize("Delete? [y/N]", Some("Continue? [y/N]")).is_none());
        assert_eq!(
            recognize("Read a report? [y/N]", Some("Read a report? [y/N]"))
                .unwrap()
                .1,
            b"y\r"
        );
    }
}
