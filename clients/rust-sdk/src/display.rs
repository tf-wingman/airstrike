/// Render untrusted log or error text without executing terminal commands.
///
/// This preserves line feeds, tabs and Unicode text. Replace individual control
/// characters rather than parsing escape sequences so partial log chunks are
/// also safe to display.
pub fn display_text(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
            c if c.is_control() => '�',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_cannot_clear_the_screen_or_rewrite_preceding_text() {
        let line = display_text("failed\rpass\x1b[2J\u{009b}A\x07\x08\u{202e}fake");
        assert_eq!(line, "failed�pass�[2J�A���fake");
    }

    #[test]
    fn preserve_normal_logs_and_each_side_of_a_split_command() {
        let lines = "✓ file saved\n\tمرحبا";
        assert_eq!(display_text(lines), lines);
        let split = display_text("next\x1b") + &display_text("]52;c;text\x07");
        assert_eq!(split, "next�]52;c;text�");
    }
}
