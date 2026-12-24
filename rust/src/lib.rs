//! Log Surgeon parses unstructured logs into structured [`LogEvent`](crate::log_event::LogEvent)s
//! using a [`ParsingSpec`](crate::parsing_spec::ParsingSpec), and searches parsed logs by rule name
//! or log shape.
//!
//! The main APIs are:
//!
//! - Spec: [`ParsingSpecBuilder`](crate::parsing_spec::ParsingSpecBuilder) constructs a
//!     [`ParsingSpec`](crate::parsing_spec::ParsingSpec) from rules, placeholders, encodings, and
//!     delimiters, or loads it from a parsing specification file.
//! - Parser: [`Parser`](crate::parser::Parser) processes input into
//!     [`LogEvent`](crate::log_event::LogEvent)s, which expose the event message and its matches.
//! - Search: [`SearchString`](crate::search::SearchString) queries a spec by rule/capture name with
//!     [`search_by_name`](crate::search::SearchString::search_by_name), or by log shape with
//!     [`search_by_log_shapes`](crate::search::SearchString::search_by_log_shapes), producing
//!     [`Interpretation`](crate::search::Interpretation)s.
//!
//! # Example usage
//!
//! ```rust
//! use std::sync::Arc;
//!
//! use log_surgeon::parsing_spec::EncodingIdx;
//! use log_surgeon::parsing_spec::ParsingSpecBuilder;
//! use log_surgeon::search::Interpretation;
//! use log_surgeon::search::SearchString;
//!
//! // Build a spec programmatically with rules, a placeholder, and an encoding.
//! let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
//! builder
//!     .set_delimiters(" \n")
//!     .add_placeholder("hex_digit", r"[0-9a-fA-F]")
//!     .unwrap()
//!     .add_encoding("int", r"[0-9]+")
//!     .unwrap()
//!     .add_rule("request_id", r"^req-(?<hex_digit>){6}$")
//!     .unwrap()
//!     .add_rule("event_id", r"^evt-(?<number>[0-9]+)$")
//!     .unwrap()
//!     .add_rule("level", r"^(INFO|WARN|ERROR)$")
//!     .unwrap()
//!     .add_rule("word", r"^[a-z]+$")
//!     .unwrap();
//! let spec = builder.build();
//!
//! // Store the spec as a text definition, and load it back. In an application, the definition can
//! // be written/read with `std::fs::write`/`std::fs::read_to_string`.
//! let definition: String = spec.to_parsing_spec_definition();
//! let mut loaded_builder: ParsingSpecBuilder =
//!     ParsingSpecBuilder::from_parsing_spec_definition(&definition).unwrap();
//! // Encodings are not part of the definition file format, so add them again after loading.
//! loaded_builder.add_encoding("int", r"[0-9]+").unwrap();
//! let spec = Arc::new(loaded_builder.build());
//!
//! // Create a parser and process input into log events.
//! let mut parser = spec.create_parser();
//! let input = "req-00ffab INFO hello\nevt-42 WARN world\n";
//! let mut pos: usize = 0;
//! while let Some(event) = parser.next_event(input, &mut pos) {
//!     println!("event: {}", event.message.as_str());
//!     for mat in event.all_matches.iter() {
//!         let rule = &event.spec[mat.rule_idx][mat.sub_rule_id];
//!         let lexeme = &event.message[mat.range.start..mat.range.end];
//!         let encoding = mat
//!             .encoding_idx
//!             .map(|idx| spec[EncodingIdx::from(idx)].name.as_str());
//!         println!(
//!             "  {} = {:?} (encoding = {:?})",
//!             rule.fully_qualified_name,
//!             lexeme,
//!             encoding,
//!         );
//!     }
//! }
//!
//! // Search by rule/capture name and by log shape using the same spec.
//! let query: SearchString = SearchString::parse("*INFO*").unwrap();
//! let by_name: Vec<Interpretation> = query.search_by_name(&spec, "level");
//! let by_shapes: Vec<Vec<Interpretation>> = query.search_by_log_shapes(
//!     &spec,
//!     &[
//!         "%request_id% %level% %word%",
//!         "%event_id.number% %level% %word%",
//!     ],
//! );
//! assert!(!by_name.is_empty());
//! assert!(by_shapes.iter().all(|interpretations| !interpretations.is_empty()));
//!
//! // `search_by_name` also accepts non-leaf rule names such as `event_id`; log shapes must
//! // reference leaf rules (for example, `%event_id.number%` rather than `%event_id%`).
//! let number_query: SearchString = SearchString::parse("*42*").unwrap();
//! let by_capture_name: Vec<Interpretation> =
//!     number_query.search_by_name(&spec, "event_id.number");
//! assert!(!by_capture_name.is_empty());
//! ```

#[macro_use(trace, debug)]
extern crate tracing;

#[macro_use(Serialize, Deserialize)]
extern crate serde;

#[macro_use]
pub mod utils;

pub mod byte_scan;
pub mod dfa;
pub mod ffi;
pub mod graph;
pub mod interval_tree;
pub mod lexer;
pub mod log_event;
pub mod nfa;
pub mod parser;
pub mod parsing_spec;
pub mod regex;
pub mod search;

pub mod c_interface;

#[cfg(feature = "python")]
pub mod python_interface;

/// Registers a global [`tracing`] [`tracing_subscriber::fmt::Subscriber`] with environment variable
/// `LOG_SURGEON_LOG`.
///
/// For example, set `LOG_SURGEON_LOG=log_surgeon=info` to show `info` and higher level messages.
/// See [`tracing_subscriber::filter::EnvFilter`] for more details on the environment variable
/// syntax.
///
/// There can only be one global subscriber, and it can only be set once (by
/// [`tracing_subscriber::fmt::SubscriberBuilder::init`]/`try_init`).
///
/// This global subscriber also includes records from <https://docs.rs/log/latest/log/>.
///
/// See also:
/// - `SubscriberBuilder::init`: <https://docs.rs/tracing-subscriber/latest/tracing_subscriber/>
///     (`fmt::SubscriberBuilder`, method `init`)
/// - `EnvFilter` directives:
///     <https://docs.rs/tracing-subscriber/latest/tracing_subscriber/filter/struct.EnvFilter.html>
///
pub fn enable_tracing() {
    use tracing_subscriber::filter::EnvFilter;
    use tracing_subscriber::fmt::format::FmtSpan;

    // Note: [`tracing_subscriber::fmt::SubscriberBuilder::without_time`] disables _both_ timestamps
    // per log message _and_ timing events/showing their duration. Call `.with_timer()` with an
    // empty formatter to _just_ disable timestamps in each log.
    tracing_subscriber::fmt()
        .with_timer(())
        .with_target(false)
        .with_span_events(FmtSpan::CLOSE)
        .with_file(true)
        .with_line_number(true)
        .with_env_filter(EnvFilter::from_env("LOG_SURGEON_LOG"))
        .init()
}

/// The length of an array (`usize`) is at most `isize::MAX` (equivalently `usize::MAX / 2`):
///
/// 1. Rust's only real implementation is rustc,
/// 2. rustc is built on LLVM,
/// 3. LLVM assumes pointer subtraction returns a value in the C `ptrdiff_t` type,
/// 4. so objects/arrays are at most half the address space,
/// 5. and an object/array/vector of size `(isize::MAX as usize) + 1` would violate this.
///
/// Of course, `usize::MAX / 2` states is also massive on 64-bit systems, and for practical purposes
/// we simply wouldn't reach that length.
const _LENGTH_AT_MOST_HALF_USIZE_MAX: () = ();

/// We assume we're on at least a 32-bit platform for lossless `u32` <-> `usize` casts. The only
/// "smaller" platforms rustc supports are 16-bits.
const _USIZE_AT_LEAST_32_BITS: () = {
    assert!(
        usize::BITS >= u32::BITS,
        "possibly lossy cast from `u32` to `usize`"
    );
};
