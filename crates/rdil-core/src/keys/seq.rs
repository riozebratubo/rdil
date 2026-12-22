//! Key sequences from their text (DIL's dil_keyseq.h):
//! "Ctrl+S", "Ctrl+Shift+N", "F5", "Alt+Left", "Ctrl++", and up to four presses joined by
//! ", " ("Ctrl+K, Ctrl+C"). One reading for both sides: rdilc reads a Shortcut's literal
//! `sequence` with it, and a Shortcut whose `sequence` is bound reads its text with it
//! while running.

use super::*;

fn trimmed(s: &str) -> &str {
    s.trim_matches(' ')
}

/// A key's name in any case: a single printable character, F1 to F35, or one of the named
/// keys. 0 when it is none of them.
pub fn code_of_name(name: &str) -> i32 {
    let b = name.as_bytes();
    if b.len() == 1 {
        let ch = b[0];
        return if ch > 0x20 && ch < 0x7f { ch.to_ascii_uppercase() as i32 } else { 0 };
    }
    let n = name.to_ascii_lowercase();
    let nb = n.as_bytes();
    if (2..=3).contains(&nb.len()) && nb[0] == b'f' && nb[1].is_ascii_digit() && (nb.len() == 2 || nb[2].is_ascii_digit()) {
        let f: i32 = n[1..].parse().unwrap_or(0);
        return if (1..=35).contains(&f) { Key_F1 + f - 1 } else { 0 };
    }
    const NAMES: &[(&str, i32)] = &[
        ("esc", Key_Escape), ("escape", Key_Escape),
        ("tab", Key_Tab), ("backtab", Key_Backtab),
        ("backspace", Key_Backspace),
        ("return", Key_Return), ("enter", Key_Enter),
        ("ins", Key_Insert), ("insert", Key_Insert),
        ("del", Key_Delete), ("delete", Key_Delete),
        ("pause", Key_Pause), ("print", Key_Print),
        ("home", Key_Home), ("end", Key_End),
        ("left", Key_Left), ("up", Key_Up),
        ("right", Key_Right), ("down", Key_Down),
        ("pgup", Key_PageUp), ("pageup", Key_PageUp),
        ("pgdown", Key_PageDown), ("pagedown", Key_PageDown),
        ("space", Key_Space), ("menu", Key_Menu),
        ("back", Key_Back), ("forward", Key_Forward),
    ];
    NAMES.iter().find(|k| k.0 == n).map_or(0, |k| k.1)
}

/// One combination: modifiers and a key joined by '+' ("Ctrl+Shift+S", "Ctrl++"), as
/// (key, modifiers). None when it is not one.
pub fn combo_of(text: &str) -> Option<(i32, i32)> {
    let s = trimmed(text);
    if s.is_empty() {
        return None;
    }
    let (key_part, prefix): (&str, &str) = if s == "+" {
        ("+", "")
    } else if s.len() >= 2 && s.ends_with("++") {
        ("+", &s[..s.len() - 1])
    } else {
        match s.rfind('+') {
            None => (s, ""),
            Some(last) => (&s[last + 1..], &s[..last + 1]),
        }
    };
    let mut mods = 0;
    let mut at = 0;
    while at < prefix.len() {
        let plus = prefix[at..].find('+').map_or(prefix.len(), |p| p + at);
        let m = trimmed(&prefix[at..plus]).to_ascii_lowercase();
        match m.as_str() {
            "ctrl" | "control" => mods |= ControlModifier,
            "shift" => mods |= ShiftModifier,
            "alt" => mods |= AltModifier,
            "meta" => mods |= MetaModifier,
            _ => return None,
        }
        at = plus + 1;
    }
    let key = code_of_name(trimmed(key_part));
    (key != 0).then_some((key, mods))
}

/// A whole sequence: its presses, in order (key, modifiers). None when a press is not a
/// combination or there are more than four.
pub fn sequence_of(text: &str) -> Option<Vec<(i32, i32)>> {
    let mut presses = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        let next = text[at..].find(", ").map_or(text.len(), |p| p + at);
        presses.push(combo_of(&text[at..next])?);
        at = next + 2;
    }
    (!presses.is_empty() && presses.len() <= 4).then_some(presses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos() {
        assert_eq!(combo_of("Ctrl+Shift+S"), Some((b'S' as i32, ControlModifier | ShiftModifier)));
        assert_eq!(combo_of("Ctrl++"), Some((b'+' as i32, ControlModifier)));
        assert_eq!(combo_of("f12"), Some((Key_F12, 0)));
        assert_eq!(combo_of("Hyper+X"), None);
        assert_eq!(sequence_of("Ctrl+K, Ctrl+C").map(|v| v.len()), Some(2));
        assert_eq!(code_of_name("PgDown"), Key_PageDown);
        assert_eq!(swap_ctrl_meta(ControlModifier), MetaModifier);
    }
}
