use super::*;

/// Every Unicode scalar round-trips through [`decode_scalar`] with its exact byte length.
#[test]
fn decode_scalar_all_scalars() {
    let mut buf: [u8; 4] = [0; 4];
    for code_point in 0..=0x10FFFF {
        let Some(ch): Option<char> = char::from_u32(code_point) else {
            continue;
        };
        let encoded: &[u8] = ch.encode_utf8(&mut buf).as_bytes();
        let (decoded, len): (char, usize) = decode_scalar(encoded);
        assert_eq!(decoded, ch, "U+{code_point:04X}");
        assert_eq!(len, ch.len_utf8(), "U+{code_point:04X}");
    }
}

#[test]
fn utf8_chars_matches_str_chars() {
    for s in [
        "",
        "abc",
        "a\u{e9}b",
        "\u{4e16}\u{1f600}",
        "line1\nline2\u{e9}",
    ] {
        let forward: Vec<char> = Utf8Chars::new(s.as_bytes()).collect();
        let expected: Vec<char> = s.chars().collect();
        assert_eq!(forward, expected, "s={s:?}");

        let backward: Vec<char> = Utf8Chars::new(s.as_bytes()).rev().collect();
        let expected: Vec<char> = s.chars().rev().collect();
        assert_eq!(backward, expected, "s={s:?}");
    }
}

/// Consuming from both ends at once must visit every scalar exactly once.
#[test]
fn utf8_chars_double_ended() {
    let s: &str = "a\u{e9}\u{4e16}\u{1f600}z";
    let mut chars: Utf8Chars<'_> = Utf8Chars::new(s.as_bytes());

    assert_eq!(chars.next(), Some('a'));
    assert_eq!(chars.next_back(), Some('z'));
    assert_eq!(chars.next(), Some('\u{e9}'));
    assert_eq!(chars.next_back(), Some('\u{1f600}'));
    assert_eq!(chars.next_back(), Some('\u{4e16}'));
    assert_eq!(chars.next_back(), None);
    assert_eq!(chars.next(), None);
}

/// A continuation byte or an invalid lead byte must panic, even when followed by plausible
/// continuation bytes.
#[test]
fn decode_scalar_rejects_invalid_lead() {
    let invalid_leads: Vec<u8> = (0x80..=0xBF)
        .chain([0xC0, 0xC1])
        .chain(0xF5..=0xFF)
        .collect();
    for lead in invalid_leads {
        let bytes: [u8; 4] = [lead, 0x80, 0x80, 0x80];
        let result = std::panic::catch_unwind(|| decode_scalar(&bytes));
        assert!(result.is_err(), "lead=0x{lead:02X}");
    }
}

/// A truncated scalar at the end of the slice must panic, not read out of bounds.
#[test]
fn decode_scalar_rejects_truncated() {
    let truncated: [&[u8]; 5] = [
        &[0xC3],
        &[0xE4],
        &[0xE4, 0xB8],
        &[0xF0],
        &[0xF0, 0x9F, 0x98],
    ];
    for bytes in truncated {
        let result = std::panic::catch_unwind(|| decode_scalar(bytes));
        assert!(result.is_err(), "bytes={bytes:?}");
    }
}

/// The reverse iterator must also reject invalid UTF-8 (here, an orphaned continuation byte).
#[test]
fn utf8_chars_rejects_invalid() {
    let result = std::panic::catch_unwind(|| Utf8Chars::new(b"a\x80").next_back());
    assert!(result.is_err());

    let result = std::panic::catch_unwind(|| Utf8Chars::new(b"a\xe4").next_back());
    assert!(result.is_err());
}
