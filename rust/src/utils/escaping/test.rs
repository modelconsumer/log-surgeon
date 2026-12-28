use crate::utils::Escaped;

#[test]
fn unicode_escapes_are_padded_to_hex_digit_pairs() {
    const CASES: &[(char, &str)] = &[
        ('\0', r"\u{00}"),
        ('\u{1}', r"\u{01}"),
        ('\u{e9}', r"\u{e9}"),
        ('\u{434}', r"\u{0434}"),
        ('\u{4e16}', r"\u{4e16}"),
        ('\u{1f600}', r"\u{01f600}"),
        ('\u{10ffff}', r"\u{10ffff}"),
    ];
    for &(ch, expected) in CASES.iter() {
        assert_eq!(Escaped::escape(ch).to_string(), expected);
    }
}

#[test]
fn escape_round_trips() {
    let interesting: [char; 12] = [
        'a', ' ', '~', '\\', '\'', '"', '\t', '\r', '\n', '\u{7f}', '\u{d7ff}', '\u{e000}',
    ];
    let chars = interesting
        .into_iter()
        .chain((0..=0x1100).filter_map(char::from_u32))
        .chain((0xFFF0..=0x10100).filter_map(char::from_u32))
        .chain(['\u{10ffff}']);
    for ch in chars {
        let escaped: String = Escaped::escape(ch).to_string();
        assert_eq!(Escaped::unescape(&escaped), Ok(("", ch)), "{escaped}");
    }
}
