//! Escape sequences the TUI writes besides its frames: the clipboard (OSC 52)
//! and the run-finished notification (BEL or OSC 9). `App` queues them in
//! `App::escapes`; the event loop writes them through the terminal backend
//! after the frame, never from render code.

/// The terminal bell.
pub const BELL: &str = "\x07";
/// The most bytes `copy` sends: their base64 is exactly 64 KiB, which
/// terminals that cap OSC 52 (xterm, tmux) still accept.
pub const MAX_COPY: usize = 48 * 1024;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 (RFC 4648 §4) with `=` padding.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if at <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `text` cut to at most `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `ESC ] 52 ; c ; <base64> BEL`: put `text` (at most `MAX_COPY` bytes of it)
/// on the system clipboard. Also returns whether `text` was cut.
pub fn copy(text: &str) -> (String, bool) {
    let sent = cut(text, MAX_COPY);
    (
        format!("\x1b]52;c;{}\x07", base64(sent.as_bytes())),
        sent.len() < text.len(),
    )
}

/// `text` without control characters (C0, DEL, C1): it cannot end or extend
/// the sequence it is embedded in. Runs of whitespace become one space.
pub fn sanitize(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

/// What `y`/`Y` put on the clipboard: `text` without C0 controls, DEL and
/// C1 controls, which a shell would act on when the clipboard is pasted (an
/// `ESC [ 201 ~` ends bracketed paste, a CR runs what came before). A
/// `multiline` text (a result message) keeps its line breaks and tabs.
pub fn clipboard_text(text: &str, multiline: bool) -> String {
    text.chars()
        .filter(|&c| !c.is_control() || (multiline && matches!(c, '\n' | '\t')))
        .collect()
}

/// `ESC ] 9 ; <text> BEL`: a desktop notification (iTerm2, WezTerm, kitty,
/// Windows Terminal, ...), its text sanitized and at most 200 bytes.
pub fn notification(text: &str) -> String {
    let text = sanitize(text);
    format!("\x1b]9;{}\x07", cut(&text, 200))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_rfc_4648_vectors() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), encoded, "{plain:?}");
        }
        // Every 6-bit value, `+` and `/` included, and UTF-8 bytes.
        assert_eq!(base64(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert_eq!(base64(&[0, 0, 0]), "AAAA");
        assert_eq!(base64("✓ é".as_bytes()), "4pyTIMOp");
        assert_eq!(
            base64(b"Project.Suite.Test 0"),
            "UHJvamVjdC5TdWl0ZS5UZXN0IDA="
        );
    }

    #[test]
    fn copy_is_osc_52_and_caps_its_payload_at_a_character_boundary() {
        assert_eq!(
            copy("Project.Suite.Test 0"),
            (
                "\x1b]52;c;UHJvamVjdC5TdWl0ZS5UZXN0IDA=\x07".to_owned(),
                false
            )
        );
        let long = "é".repeat(MAX_COPY); // two bytes each
        let (sequence, cut) = copy(&long);
        assert!(cut);
        let payload = &sequence["\x1b]52;c;".len()..sequence.len() - 1];
        assert_eq!(payload.len(), 64 * 1024);
        assert_eq!(payload, base64("é".repeat(MAX_COPY / 2).as_bytes()));
        // An odd cap cuts before the character it would split.
        assert_eq!(super::cut("aé", 2), "a");
    }

    #[test]
    fn the_clipboard_gets_no_control_characters() {
        let hostile = "Name \x1b[201~\rtouch /tmp/pwned\r end\x07\u{7f}\u{9b}2J\u{85}";
        let text = clipboard_text(hostile, false);
        assert_eq!(text, "Name [201~touch /tmp/pwned end2J");
        assert!(!text.chars().any(char::is_control), "{text:?}");
        // A message keeps its lines and tabs, nothing else.
        let message = "line one\n\tline two\r\n\x1b]0;x\x07end";
        assert_eq!(
            clipboard_text(message, true),
            "line one\n\tline two\n]0;xend"
        );
        assert_eq!(clipboard_text("tab\tname\n", false), "tabname");
    }

    #[test]
    fn a_notification_is_osc_9_without_control_characters() {
        assert_eq!(BELL.as_bytes(), [0x07]);
        assert_eq!(
            notification("robotrun: FAILED · ✓8 ✗2").as_bytes(),
            "\x1b]9;robotrun: FAILED · ✓8 ✗2\x07".as_bytes()
        );
        // An escape, a bell, a newline or a C1 control cannot end the sequence.
        let hostile = "robotrun: \x1b]0;title\x07 x\ny\u{9c}z\u{7f}";
        let sequence = notification(hostile);
        assert_eq!(sequence, "\x1b]9;robotrun: ]0;title x y z\x07");
        let inner = &sequence[1..sequence.len() - 1];
        assert!(!inner.chars().any(char::is_control), "{inner:?}");
        assert!(notification(&"x".repeat(500)).len() <= 200 + 5);
    }
}
