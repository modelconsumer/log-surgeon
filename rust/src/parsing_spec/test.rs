use super::*;
use crate::log_event::LogEvent;
use crate::parser::Parser;

#[test]
fn non_ascii_definition_round_trips() {
    let definition: &str = concat!(
        "delimiters: \" \\u{0434}\\u{01f600}\"\n",
        "cyrillic: \"\\u{0434}+\"\n",
        "emoji: \"[\\u{01f600}-\\u{01f64f}]+\"\n",
    );
    let spec: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(definition)
        .unwrap()
        .build();
    let roundtrip: String = spec.to_parsing_spec_definition();
    ParsingSpecBuilder::from_parsing_spec_definition(&roundtrip).unwrap();
}

#[test]
fn restoring_encodings_preserves_cached_dfa() {
    let mut original = ParsingSpecBuilder::new();
    original.add_encoding("word", "[a-z]+").unwrap();
    original.add_encoding("int", "[0-9]+").unwrap();
    original.add_rule("number", "^[0-9]+$").unwrap();
    let definition = original.build().to_parsing_spec_definition();

    let mut builder = ParsingSpecBuilder::from_parsing_spec_definition(&definition).unwrap();
    builder.add_encoding("word", "[a-z]+").unwrap();
    builder.add_encoding("int", "[0-9]+").unwrap();
    assert!(builder.maybe_cached_dfa.is_some());

    let spec = Arc::new(builder.build());
    let mut parser = spec.create_parser();
    let event = parser.next_event("42", &mut 0).unwrap();
    let idx = EncodingIdx::from(event.all_matches[0].encoding_idx.unwrap());
    assert_eq!(spec[idx].name, "int");
}

#[test]
fn adding_rule_to_loaded_builder_invalidates_cached_dfa() {
    let mut original_builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    original_builder.add_rule("a", "^a$").unwrap();
    let definition: String = original_builder.build().to_parsing_spec_definition();
    assert!(definition.contains("==="));

    let mut builder: ParsingSpecBuilder =
        ParsingSpecBuilder::from_parsing_spec_definition(&definition).unwrap();
    assert!(builder.maybe_cached_dfa.is_some());
    builder.add_rule("b", "^b$").unwrap();
    assert!(builder.maybe_cached_dfa.is_none());

    let spec: Arc<ParsingSpec> = Arc::new(builder.build());
    let mut parser: Parser = spec.create_parser();
    let event: LogEvent<'_> = parser.next_event("b", &mut 0).unwrap();
    assert_eq!(event.all_matches.len(), 1);
    assert_eq!(&*spec[event.all_matches[0].rule_idx].name, "b");
}

#[test]
fn duplicate_placeholder_does_not_mutate() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    let old: Regex = Regex::from_pattern("a").unwrap();
    let new: Regex = Regex::from_pattern("b").unwrap();
    builder.add_placeholder("p", old.clone()).unwrap();

    let err: ParsingSpecError = builder.add_placeholder("p", new.clone()).unwrap_err();
    match err {
        ParsingSpecError::Placeholder {
            old: err_old,
            new: err_new,
        } => {
            assert_eq!(err_old, old);
            assert_eq!(err_new, new);
        },
        ParsingSpecError::Regex(_) => panic!("expected placeholder error"),
        ParsingSpecError::DuplicateEncoding { .. } | ParsingSpecError::EncodingWithCaptures(_) => {
            panic!("expected placeholder error");
        },
    }

    let spec: ParsingSpec = builder.build();
    assert_eq!(spec.placeholders.len(), 1);
    assert_eq!(spec.placeholders[0], ("p".to_owned(), old));
}

#[test]
fn duplicate_encoding_does_not_mutate() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder.add_encoding("e", "a").unwrap();

    let err: ParsingSpecError = builder.add_encoding("e", "b").unwrap_err();
    match err {
        ParsingSpecError::DuplicateEncoding { old, new } => {
            assert_eq!(old.regex.to_pattern(), "a");
            assert_eq!(new.to_pattern(), "b");
        },
        _ => panic!("expected encoding error"),
    }

    let spec: ParsingSpec = builder.build();
    assert_eq!(spec.encodings.len(), 1);
    assert_eq!(spec.encodings[0].regex.to_pattern(), "a");
}

#[test]
fn encoding_with_captures_does_not_mutate() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    let err: ParsingSpecError = builder.add_encoding("e", "(?<x>[0-9]+)").unwrap_err();
    match err {
        ParsingSpecError::EncodingWithCaptures(regex) => {
            assert_eq!(regex.to_pattern(), "(?<x>[0-9]+)");
        },
        _ => panic!("expected capture error"),
    }

    let spec: ParsingSpec = builder.build();
    assert!(spec.encodings.is_empty());
}

#[test]
fn regex_error_converts_to_parsing_spec_error() {
    let regex_err: RegexError = Regex::from_pattern("[").unwrap_err();
    assert!(matches!(
        ParsingSpecError::from(regex_err),
        ParsingSpecError::Regex(_)
    ));
}

#[test]
fn number_encoding() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder
        .add_rule("has_number", r"\w*\d\w*")
        .unwrap()
        .add_rule("ip_address", r"(?<first>\d+)(\.\d+){3}")
        .unwrap()
        .add_encoding("int", Regex::from_pattern(r"\d+").unwrap())
        .unwrap();

    let spec: ParsingSpec = builder.build();
    assert_eq!(spec.rules.len(), 2);

    let mut parser: Parser = Arc::new(spec).create_parser();

    let event: LogEvent<'_> = parser.next_event("a1b", &mut 0).unwrap();
    assert_eq!(event.all_matches.len(), 1);
    assert_eq!(
        event.all_matches[0].rule_idx,
        RuleIdx::from(NonZero::new(1).unwrap())
    );
    assert_eq!(event.all_matches[0].encoding_idx, None);

    let event: LogEvent<'_> = parser.next_event("123", &mut 0).unwrap();
    assert_eq!(event.all_matches.len(), 1);
    assert_eq!(
        event.all_matches[0].rule_idx,
        RuleIdx::from(NonZero::new(1).unwrap())
    );
    assert_eq!(
        event.all_matches[0].encoding_idx.unwrap(),
        NonZero::new(1).unwrap()
    );

    let event: LogEvent<'_> = parser.next_event("12.34.56.78", &mut 0).unwrap();
    assert_eq!(event.message.as_str(), "12.34.56.78");
    println!("matches are {:?}", event.all_matches.as_slice());
    assert_eq!(event.all_matches.len(), 2);
    assert_eq!(
        event.all_matches[0].rule_idx,
        RuleIdx::from(NonZero::new(2).unwrap())
    );
    assert_eq!(event.all_matches[0].encoding_idx, None);
    assert_eq!(
        event.all_matches[1].encoding_idx.unwrap(),
        NonZero::new(1).unwrap()
    );
}
