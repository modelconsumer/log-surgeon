//! Check the rows selected by `search_by_log_shapes`, independently of how the query is split.
//! A predicate guaranteed by a variable's language can disappear without changing any legal row.

use log_surgeon::parsing_spec::ParsingSpecBuilder;
use log_surgeon::search::Interpretation;
use log_surgeon::search::SearchString;

/// The fixtures are tiny and ASCII, so we can try every length for each wildcard directly.
fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
    match pattern {
        [] => text.is_empty(),
        [b'*', rest @ ..] => (0..=text.len()).any(|n| glob_matches(rest, &text[n..])),
        [b'\\', rest @ ..] => {
            assert!(matches!(rest.first(), Some(b'*' | b'\\')));
            rest.first() == text.first() && glob_matches(&rest[1..], &text[1..])
        },
        [literal, rest @ ..] => text.first() == Some(literal) && glob_matches(rest, &text[1..]),
    }
}

fn selects(interpretation: &Interpretation, row: &[&str]) -> bool {
    // Static text is fixed by the shape. Even a bare `*` consumes a variable position, whereas
    // omitted trailing variables have no predicates to check.
    interpretation
        .leaf_queries
        .iter()
        .filter(|leaf| !leaf.is_static_text())
        .enumerate()
        .all(|(i, leaf)| glob_matches(leaf.string_value.as_bytes(), row[i].as_bytes()))
}

/// Expand each occurrence independently, keeping distinct rows even for identical messages.
fn legal_rows(shape: &str) -> Vec<(String, Vec<&'static str>)> {
    let mut parts = shape.split('%');
    let mut rows = vec![(parts.next().unwrap().to_owned(), Vec::new())];
    while let Some(name) = parts.next() {
        let values: &[&str] = match name {
            "optional.v" => &["", "a", "b", "aa", "aba"],
            "shared" => &["ab", "aab", "abb", "abab"],
            "mixed" => &["a", "aa", "b", "ba"],
            "symbol" => &["*", r"\", "a", r"*\"],
            _ => {
                panic!("unknown fixture variable {name}");
            },
        };
        let suffix = parts.next().unwrap();
        let mut expanded = Vec::new();
        for (prefix, row) in rows {
            for &value in values {
                let mut next = row.clone();
                next.push(value);
                expanded.push((format!("{prefix}{value}{suffix}"), next));
            }
        }
        rows = expanded;
    }
    rows
}

fn queries() -> impl Iterator<Item = String> {
    // Exercise each body with both anchors, either one, and neither.
    [
        "", "a", "b", "ab", "ba", "aa", "aaa", "aba", "a*b", "b*a", "a*a", "aa*aa", "ab*ab",
        "a*b*a", "ab*a*b", r"\*", r"\\", r"\*\\", r"\**\\", r"\*\*a",
    ]
    .into_iter()
    .flat_map(|body| {
        [
            body.to_owned(),
            format!("{body}*"),
            format!("*{body}"),
            format!("*{body}*"),
        ]
    })
}

#[test]
fn leaf_predicates_select_exactly_the_matching_messages() {
    let mut builder = ParsingSpecBuilder::new();
    // Only the capture may be nullable, not the whole rule.
    builder
        .add_rule("optional", "z(?<v>(a|b|aa|aba)?)")
        .unwrap();
    // Both definitions of `shared` guarantee `ab`. Only the first of `mixed` guarantees an initial
    // `a`, so treating that prefix as unconditional would select extra rows.
    builder.add_rule("shared", "ab|aab").unwrap();
    builder.add_rule("shared", "abb|abab").unwrap();
    builder.add_rule("mixed", "a|aa").unwrap();
    builder.add_rule("mixed", "b|ba").unwrap();
    builder.add_rule("symbol", r"\*|\\|a|\*\\").unwrap();
    let spec = builder.build();

    let shapes = [
        "%optional.v%%optional.v%",
        "a%optional.v%b%optional.v%a",
        "%mixed%aaa%mixed%",
        "%shared%",
        "%shared%%shared%",
        "%shared%ab%mixed%",
        "%mixed%%shared%%optional.v%",
        "%symbol%%symbol%",
        r"%symbol%*%mixed%\",
    ];
    let rows = shapes.map(legal_rows);

    for query in queries() {
        let results = SearchString::parse(&query)
            .unwrap()
            .search_by_log_shapes(&spec, &shapes);
        for (i, shape) in shapes.iter().enumerate() {
            let interpretations = &results[i];
            for (message, row) in &rows[i] {
                assert_eq!(
                    interpretations.iter().any(|result| selects(result, row)),
                    glob_matches(query.as_bytes(), message.as_bytes()),
                    "query={query:?} shape={shape:?} row={row:?} message={message:?} \
                     interpretations={interpretations:?}"
                );
            }
        }
    }
}
