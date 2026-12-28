use super::*;

#[test]
fn good() {
    Regex::from_pattern("abc").unwrap();
    Regex::from_pattern("abc|def").unwrap();
    Regex::from_pattern("abc|def.ghi").unwrap();
    Regex::from_pattern("abc|def.ghi*").unwrap();
    Regex::from_pattern("abc|def(.ghi)*").unwrap();
    Regex::from_pattern("abc|def(?<hello>.ghi)*").unwrap();

    Regex::from_pattern(r"[ \t]").unwrap();
    Regex::from_pattern(r" ~?").unwrap();

    // Both are fine.
    Regex::from_pattern(r"a-b").unwrap();
    Regex::from_pattern(r"a\-b").unwrap();

    {
        let a: Regex = Regex::from_pattern(r"(((abc)))").unwrap();
        let b: Regex = Regex::from_pattern(r"abc").unwrap();
        assert_eq!(a, b);
    }
    {
        let a: Regex = Regex::from_pattern(r"([abc])").unwrap();
        let b: Regex = Regex::from_pattern(r"[abc]").unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn bracket_range_starting_with_escaped_caret() {
    let expected: Regex = Regex::BracketedRanges {
        negated: false,
        items: vec![('^', 'a')],
    };
    let regex: Regex = Regex::from_pattern(r"[\^-a]").unwrap();
    assert_eq!(regex, expected);
    assert_eq!(regex.to_pattern(), r"[\^-a]");
    assert_eq!(Regex::from_pattern(&regex.to_pattern()).unwrap(), expected);

    let negated: Regex = Regex::from_pattern(r"[^\^-a]").unwrap();
    assert_eq!(
        negated,
        Regex::BracketedRanges {
            negated: true,
            items: vec![('^', 'a')],
        }
    );
    assert_eq!(negated.to_pattern(), r"[^\^-a]");
    assert_eq!(Regex::from_pattern(&negated.to_pattern()).unwrap(), negated);
}

#[test]
fn hex_code_points() {
    {
        const POINTS: &[char] = &['\u{20}', '\u{D7FF}', '\u{10FFFF}'];

        for &p in POINTS.iter() {
            assert_eq!(
                Regex::from_pattern(&format!("\\u{{{:x}}}", u32::from(p))).unwrap(),
                Regex::Literal(p)
            );
        }

        Regex::from_pattern(r"\u{20}").unwrap();
        Regex::from_pattern(r"\u{D7FF}").unwrap();
        Regex::from_pattern(r"\u{d7ff}").unwrap();
        Regex::from_pattern(r"\u{10FFFF}").unwrap();
        Regex::from_pattern(r"\u{10ffff}").unwrap();
    }
    {
        let e: RegexError = Regex::from_pattern(r"\u{z}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedHexDigits);
        assert_eq!(e.consumed, r"\");
        assert_eq!(e.remaining, "u{z}");
        // TODO: add these back/clean up error location
        // assert_eq!(e.consumed, r"\u{");
        // assert_eq!(e.remaining, "z}");
    }
    {
        let e: RegexError = Regex::from_pattern(r"\u{D800}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidCodePoint(0xD800));
        assert_eq!(e.consumed, r"\");
        assert_eq!(e.remaining, "u{D800}");
        // TODO: add these back/clean up error location
        // assert_eq!(e.consumed, r"\u{");
        // assert_eq!(e.remaining, "D800}");
    }
}

#[test]
fn special_characters_in_bracketed_range() {
    {
        Regex::from_pattern("[^]").unwrap();
        Regex::from_pattern(r"[^^]").unwrap();
        Regex::from_pattern(r"[.]").unwrap();
        Regex::from_pattern(r"[$]").unwrap();
        Regex::from_pattern(r"[\.]").unwrap();
        Regex::from_pattern(r"[\$]").unwrap();
        Regex::from_pattern(r"[\\]").unwrap();
        Regex::from_pattern(r"[a-]").unwrap();
        Regex::from_pattern(r"[-a]").unwrap();
        Regex::from_pattern(r"[^-a]").unwrap();
        Regex::from_pattern(r"[-]").unwrap();
        Regex::from_pattern(r"[^-]").unwrap();
    }
    {
        let e: RegexError = Regex::from_pattern(r"[\]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedClose('[', ']'));
        assert_eq!(e.consumed, r"[\]");
        assert_eq!(e.remaining, "");
    }
    {
        let e: RegexError = Regex::from_pattern(r"[\a]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidEscape);
        assert_eq!(e.consumed, r"[");
        assert_eq!(e.remaining, r"\a]");
    }
    {
        let e: RegexError = Regex::from_pattern(r"[[").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedLiteralInBracketedExpression);
        assert_eq!(e.consumed, r"[");
        assert_eq!(e.remaining, r"[");
    }
}

#[test]
fn invalid_term() {
    {
        let e: RegexError = Regex::from_pattern("|abc").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, "");
        assert_eq!(e.remaining, "|abc");
    }
    {
        let e: RegexError = Regex::from_pattern("abc|").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, "abc|");
        assert_eq!(e.remaining, "");
    }
    {
        let e: RegexError = Regex::from_pattern("a||bc").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, "a|");
        assert_eq!(e.remaining, "|bc");
    }
    {
        let e: RegexError = Regex::from_pattern("*").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, "");
        assert_eq!(e.remaining, "*");
    }
    {
        let e: RegexError = Regex::from_pattern("a**").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, "a*");
        assert_eq!(e.remaining, "*");
    }
    {
        let e: RegexError = Regex::from_pattern(r"{3}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidTerm);
        assert_eq!(e.consumed, r"");
        assert_eq!(e.remaining, r"{3}");
    }
}

#[test]
fn unclosed_parentheses() {
    {
        let e: RegexError = Regex::from_pattern("(abc").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedClose('(', ')'));
        assert_eq!(e.consumed, "(abc");
        assert_eq!(e.remaining, "");
    }
    {
        let e: RegexError = Regex::from_pattern("(?<abc").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedClose('<', '>'));
        assert_eq!(e.consumed, "(?<abc");
        assert_eq!(e.remaining, "");
    }
    {
        let e: RegexError = Regex::from_pattern("(abc[def)").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedClose('[', ']'));
        assert_eq!(e.consumed, "(abc[def)");
        assert_eq!(e.remaining, "");
    }
    {
        let e: RegexError = Regex::from_pattern(".{123a}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedClose('{', '}'));
        assert_eq!(e.consumed, ".{123");
        assert_eq!(e.remaining, "a}");
    }
}

#[test]
fn expected_decimal() {
    {
        let e: RegexError = Regex::from_pattern(".{ }").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedDecimalDigits);
        assert_eq!(e.consumed, ".{");
        assert_eq!(e.remaining, " }");
    }
    {
        let e: RegexError = Regex::from_pattern(".{123,").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedDecimalDigits);
        assert_eq!(e.consumed, ".{123,");
        assert_eq!(e.remaining, "");
    }
}

#[test]
fn number_too_big() {
    {
        let pattern: String = format!(".{{{}}}", "9".repeat(64));
        let e: RegexError = Regex::from_pattern(&pattern).unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::NumberTooBig);
        assert_eq!(e.consumed, ".{");
        assert_eq!(e.remaining, &pattern[".{".len()..]);
    }
}

#[test]
fn capture_name() {
    {
        Regex::from_pattern("(?<foo_bar>.)").unwrap();
    }
    {
        let e: RegexError = Regex::from_pattern("(?<>").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidCaptureName);
        assert_eq!(e.consumed, "(?<");
        assert_eq!(e.remaining, ">");
    }
    {
        let e: RegexError = Regex::from_pattern("(?< ").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidCaptureName);
        assert_eq!(e.consumed, "(?<");
        assert_eq!(e.remaining, " ");
    }
    {
        let e: RegexError = Regex::from_pattern("(?<abc-def>").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidCaptureName);
        assert_eq!(e.consumed, "(?<abc");
        assert_eq!(e.remaining, "-def>");
    }
}

#[test]
fn expected_char() {
    {
        let e: RegexError = Regex::from_pattern("(?a").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::ExpectedChar('<'));
        assert_eq!(e.consumed, "(?");
        assert_eq!(e.remaining, "a");
    }
}

#[test]
fn empty_brackets() {
    {
        let e: RegexError = Regex::from_pattern("[]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::EmptyBrackets);
        assert_eq!(e.consumed, "[");
        assert_eq!(e.remaining, "]");
    }
}

#[test]
fn invalid_escapes() {
    {
        let e: RegexError = Regex::from_pattern(r"[ \a]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidEscape);
        assert_eq!(e.consumed, "[ ");
        assert_eq!(e.remaining, r"\a]");
    }
}

#[test]
fn escape_class_in_bracketed_range() {
    {
        let e: RegexError = Regex::from_pattern(r"[\d-b]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::EscapeClassInBracketRange);
        assert_eq!(e.consumed, r"[");
        assert_eq!(e.remaining, r"\d-b]");
    }
    {
        let e: RegexError = Regex::from_pattern(r"[b-\w]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::EscapeClassInBracketRange);
        assert_eq!(e.consumed, r"[b-");
        assert_eq!(e.remaining, r"\w]");
    }
}

#[test]
fn inverted_escape_class_in_bracketed_range() {
    {
        let e: RegexError = Regex::from_pattern(r"[\W]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvertedEscapeClassInBrackets);
        assert_eq!(e.consumed, r"[");
        assert_eq!(e.remaining, r"\W]");
    }
}

#[test]
fn repetition_bounds() {
    {
        Regex::from_pattern("abc{3}").unwrap();

        std::assert_matches!(
            Regex::from_pattern("(abc){3}").unwrap(),
            Regex::BoundedRepetition { min: 3, max: 3, .. }
        );

        std::assert_matches!(
            Regex::from_pattern("(abc){6,7}").unwrap(),
            Regex::BoundedRepetition { min: 6, max: 7, .. }
        );
    }
    {
        let e: RegexError = Regex::from_pattern(r"a{2,1}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidRepetitionBound(2, 1));
        assert_eq!(e.consumed, r"a{2,");
        assert_eq!(e.remaining, r"1}");
    }
    {
        let e: RegexError = Regex::from_pattern(r"a{0,0}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidRepetitionBound(0, 0));
        assert_eq!(e.consumed, r"a{0,");
        assert_eq!(e.remaining, r"0}");
    }
    {
        let e: RegexError = Regex::from_pattern(r"a{0}").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidRepetitionBound(0, 0));
        assert_eq!(e.consumed, r"a{");
        assert_eq!(e.remaining, r"0}");
    }
}

#[test]
fn reversed_bracketed_range() {
    {
        let e: RegexError = Regex::from_pattern(r"[z-a]").unwrap_err();
        assert_eq!(e.kind, RegexErrorKind::InvalidBracketRange('z', 'a'));
        assert_eq!(e.consumed, r"[z-");
        assert_eq!(e.remaining, r"a]");
    }
}

#[test]
fn nullable_subexpression() {
    {
        let e: RegexError = Regex::from_pattern(r"a{0,3}").unwrap_err();
        assert_eq!(
            e.kind,
            RegexErrorKind::NullableExpression(Box::new(Regex::BoundedRepetition {
                min: 0,
                max: 3,
                item: Box::new(Regex::Literal('a')),
            }))
        );
    }
    {
        let e: RegexError = Regex::from_pattern(r"a|b?").unwrap_err();
        assert_eq!(
            e.kind,
            RegexErrorKind::NullableExpression(Box::new(Regex::BoundedRepetition {
                min: 0,
                max: 1,
                item: Box::new(Regex::Literal('b')),
            }))
        );
    }
    {
        let e: RegexError = Regex::from_pattern(r"a|b*").unwrap_err();
        assert_eq!(
            e.kind,
            RegexErrorKind::NullableExpression(Box::new(Regex::KleeneClosure(Box::new(
                Regex::Literal('b')
            ),)))
        );
    }
    {
        let e: RegexError = Regex::from_pattern(r"(a|b*)+").unwrap_err();
        assert_eq!(
            e.kind,
            RegexErrorKind::NullableExpression(Box::new(Regex::KleeneClosure(Box::new(
                Regex::Literal('b')
            ),)))
        );
    }
}

#[test]
fn to_pattern_round_trips() {
    const PATTERNS: &[&str] = &[
        // Literal caret in brackets.
        r"[\^a]",
        r"[\^^]",
        r"[a^]",
        r"[^^]",
        r"[^\^a]",
        // Ranges starting with a literal caret.
        r"[\^-a]",
        r"[^\^-a]",
        r"[\^-_]",
        // Nested repetitions.
        r"(a+)+",
        r"(a+)?b",
        r"(a*)+b",
        r"(a?)*b",
        r"(a{2}){3}",
        r"(a{2,3})+",
        r"((a+)+)+",
        r"(?<x>a+)+",
        // Non-ASCII characters with an odd number of minimal hex digits.
        "\u{434}+",
        "[\u{434}-\u{44f}]",
        "\u{1f600}",
        "[\u{1}-\u{1f600}]",
        r"\u{00}",
    ];

    for &pattern in PATTERNS.iter() {
        let regex: Regex = Regex::from_pattern(pattern).unwrap();
        let serialized: String = regex.to_pattern();
        let reparsed: Regex = Regex::from_pattern(&serialized)
            .unwrap_or_else(|e| panic!("{pattern:?} -> {serialized:?}: {e:?}"));
        assert_eq!(regex, reparsed, "{pattern:?} -> {serialized:?}");
    }
}

#[test]
fn literal_caret_in_brackets_stays_literal() {
    let regex: Regex = Regex::from_pattern(r"[\^a]").unwrap();
    assert_eq!(regex.to_pattern(), r"[\^a]");
    std::assert_matches!(regex, Regex::BracketedRanges { negated: false, .. });
}

#[test]
fn nested_repetitions_are_parenthesized() {
    const CASES: &[(&str, &str)] = &[
        ("(a+)+", "(a+)+"),
        ("(a+)?b", "(a+)?b"),
        ("(a{2}){3}", "(a{2}){3}"),
        ("(ab)+", "(ab)+"),
        ("a+b", "a+b"),
    ];
    for &(pattern, expected) in CASES.iter() {
        assert_eq!(Regex::from_pattern(pattern).unwrap().to_pattern(), expected);
    }
}

#[test]
fn standard_escape_classes() {
    const CLASSES: &[(&str, &[(char, char)])] = &[
        (r"\d", &[('0', '9')]),
        (r"\w", &[('0', '9'), ('a', 'z'), ('A', 'Z')]),
        (
            r"\s",
            &[(' ', ' '), ('\t', '\t'), ('\r', '\r'), ('\n', '\n')],
        ),
    ];

    for (pattern, items) in CLASSES.iter() {
        assert_eq!(
            Regex::from_pattern(pattern).unwrap(),
            Regex::BracketedRanges {
                negated: false,
                items: items.to_vec(),
            }
        );
        assert_eq!(
            Regex::from_pattern(&pattern.to_ascii_uppercase()).unwrap(),
            Regex::BracketedRanges {
                negated: true,
                items: items.to_vec(),
            }
        );
    }
}
