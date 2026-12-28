#[macro_export]
macro_rules! spec {
    ($definition:expr) => {{
        use $crate::parsing_spec::ParsingSpec;
        use $crate::parsing_spec::ParsingSpecBuilder;

        let definition: &::std::primitive::str = $definition;

        // Canonicalize spec by round-tripping.
        let spec: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(definition)
            .unwrap()
            .build();
        let roundtrip: String = spec.to_parsing_spec_definition();
        let spec: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&roundtrip)
            .unwrap()
            .build();

        spec
    }};
}

#[macro_export]
macro_rules! parser {
    ($definition:expr) => {{
        use ::std::sync::Arc;
        use $crate::parsing_spec::ParsingSpec;

        let definition: &::std::primitive::str = $definition;

        let spec: ParsingSpec = $crate::spec! { definition };

        Arc::new(spec).create_parser()
    }};
}
