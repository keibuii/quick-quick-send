//! The name a device gives itself is shown to the host next to the approval
//! prompt, so a stranger must not be able to make it misleading or huge.

/// Characters, as the web client counts them (`web/src/lib/settings.ts`).
const DEVICE_NAME_MAX: usize = 24;

/// Without control, invisible or direction-changing characters, with runs of
/// white space made one space, and at most [`DEVICE_NAME_MAX`] characters.
pub fn clean(name: &str) -> String {
    let visible: String = name
        .chars()
        .filter(|&c| !is_hidden(c))
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    visible
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(DEVICE_NAME_MAX)
        .collect()
}

/// Controls (other than white space, which becomes a space) and the format
/// characters that hide text or reorder it.
fn is_hidden(c: char) -> bool {
    (c.is_control() && !c.is_whitespace())
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn keeps_ordinary_names() {
        assert_eq!(clean("iPhone của Lan"), "iPhone của Lan");
    }

    #[test]
    fn removes_hidden_and_reordering_characters() {
        assert_eq!(clean("Lan\u{202E}fdp.exe"), "Lanfdp.exe");
        assert_eq!(clean("a\u{200B}b\u{FEFF}c\u{0007}"), "abc");
    }

    #[test]
    fn folds_white_space_and_bounds_the_length() {
        assert_eq!(clean("  Máy\n\ttính   bàn "), "Máy tính bàn");
        assert_eq!(clean(&"ư".repeat(100)).chars().count(), 24);
    }
}
