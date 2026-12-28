use super::*;

#[test]
fn simple_roundtrip() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();

    builder.set_delimiters(" .\t");

    builder.add_rule("foo", r"hello world|goodbye").unwrap();
    builder
        .add_rule_with_priority("bar", r"[^a-b-]*z", 10)
        .unwrap();
    builder
        .add_rule_with_priority("baz", r"(?<quux>\.{6,7}){9}", -10)
        .unwrap();
    builder
        .add_rule_with_priority("foobar", r"^\^\$$", -10)
        .unwrap();

    let spec1: ParsingSpec = builder.build();

    let serialized1: String = spec1.to_parsing_spec_definition();

    let spec2: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&serialized1)
        .unwrap()
        .build();
    let serialized2: String = spec2.to_parsing_spec_definition();

    assert_eq!(serialized1, serialized2);
}

#[test]
fn pattern_begins_or_ends_with_whitespace() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();

    builder.add_rule("foo", r"hello ").unwrap();
    builder.add_rule("foo", r" world").unwrap();

    let spec1: ParsingSpec = builder.build();

    let serialized1: String = spec1.to_parsing_spec_definition();

    let spec2: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&serialized1)
        .unwrap()
        .build();
    let serialized2: String = spec2.to_parsing_spec_definition();

    assert_eq!(serialized1, serialized2);
}

#[test]
fn normalizing_parentheses() {
    let spec1: ParsingSpec = spec! {
        r#"
			foo: "abcd"
			"#
    };
    let spec2: ParsingSpec = spec! {
        r#"
			foo: "(ab)(cd)"
			"#
    };

    assert_eq!(spec1, spec2);
}

#[test]
fn placeholder_definition_ordering_roundtrip() {
    let definition: &str = concat!(
        "delimiters: \" \\n\"\n",
        "!z: \"hello\"\n",
        "!a: \"(?<z>) world\"\n",
        "r1: \"(?<a>)+\"\n",
    );
    let spec1: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(definition)
        .unwrap()
        .build();
    let serialized: String = spec1.to_parsing_spec_definition();
    let spec2: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&serialized)
        .unwrap()
        .build();

    assert_eq!(spec1, spec2);
    // Dependencies must precede their dependents in the serialized definition.
    let z_line: usize = serialized.find("!z:").unwrap();
    let a_line: usize = serialized.find("!a:").unwrap();
    assert!(z_line < a_line);
}

#[test]
fn escaped_pattern_and_delimiters_roundtrip() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder.set_delimiters(" \"\\'\t\r\n()[]{}.*+?|^$-");
    builder.add_rule("quote", r#"\"'\\"#).unwrap();
    builder.add_rule("caret_range", r"[\^-a]").unwrap();
    builder.add_rule("unicode", r"\u{0434}\u{01f600}").unwrap();
    let spec1: ParsingSpec = builder.build();

    let serialized: String = spec1.to_parsing_spec_definition();
    let spec2: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&serialized)
        .unwrap()
        .build();

    assert_eq!(spec1, spec2);
}

#[test]
fn duplicate_placeholder_is_reported() {
    let err: ParsingSpecFileError =
        ParsingSpecBuilder::from_parsing_spec_definition("!p: \"a\"\n!p: \"b\"\n").unwrap_err();
    match err.kind {
        ParsingSpecFileErrorKind::DuplicatePlaceholder { name, old, new } => {
            assert_eq!(name, "p");
            assert_eq!(old.to_pattern(), "a");
            assert_eq!(new.to_pattern(), "b");
        },
        _ => panic!("expected duplicate placeholder error"),
    }
}

#[test]
fn undefined_placeholder_is_invalid_pattern() {
    let err: ParsingSpecFileError =
        ParsingSpecBuilder::from_parsing_spec_definition("r: \"(?<missing>)\"\n").unwrap_err();
    assert!(matches!(
        err.kind,
        ParsingSpecFileErrorKind::InvalidPattern(_)
    ));
}

#[test]
fn placeholder_inside_placeholder() {
    // Just making sure this succeeds.
    let _spec: ParsingSpec = spec! {
        r#"
			!p1: "hello"
			!p2: "(?<p1>) world"

			r1: "(?<p2>)+"
			"#
    };
}

// TODO good way to test symbolically represented placeholders? nolonger flattened
