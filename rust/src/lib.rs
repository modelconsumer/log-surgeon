//! Log Surgeon parses unstructured logs into structured [`LogEvent`](crate::log_event::LogEvent)s
//! using a [`ParsingSpec`](crate::parsing_spec::ParsingSpec). Search interprets a query against the
//! spec's rules or log shapes without scanning the log events themselves.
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
//! // The cached DFA stores encoding indices, not the encoding definitions. Restore the same
//! // encodings in the same order before build() reuses the cached DFA.
//! loaded_builder.add_encoding("int", r"[0-9]+").unwrap();
//! let spec = Arc::new(loaded_builder.build());
//!
//! // Each event borrows the parser. Finish reading it before advancing the byte cursor again.
//! // Call parser.reset() before switching to a different input buffer.
//! let mut parser = spec.create_parser();
//! let input = "req-00ffab INFO hello\nevt-42 WARN world\n";
//! let mut pos = 0;
//! let mut shapes = Vec::new();
//! while let Some(event) = parser.next_event(input, &mut pos) {
//!     let message = event.message.as_str();
//!     // Both root_indices and leaf_indices index all_matches. Only replace leaves in a shape:
//!     // the root event_id spans "evt-42", but its leaf event_id.number spans just "42".
//!     let mut shape = String::new();
//!     let mut end = 0;
//!     for &i in event.leaf_indices.iter() {
//!         let mat = &event.all_matches[i];
//!         let rule = &event.spec[mat.rule_idx][mat.sub_rule_id];
//!         let lexeme = &message[mat.range.start..mat.range.end];
//!         let encoding = mat
//!             .encoding_idx
//!             .map(|idx| event.spec[EncodingIdx::from(idx)].name.as_str());
//!         if &*rule.fully_qualified_name == "event_id.number" {
//!             assert_eq!((lexeme, encoding), ("42", Some("int")));
//!         }
//!         println!("{} = {lexeme:?} (encoding = {encoding:?})", rule.fully_qualified_name);
//!
//!         // Preserve static text between leaves, escaping literal percent signs.
//!         shape.push_str(&message[end..mat.range.start].replace('%', "%%"));
//!         shape.push_str(&format!("%{}%", rule.fully_qualified_name));
//!         end = mat.range.end;
//!     }
//!     shape.push_str(&message[end..].replace('%', "%%"));
//!     shapes.push(shape);
//! }
//! assert_eq!(pos, input.len());
//! assert_eq!(shapes, [
//!     "%request_id% %level% %word%\n",
//!     "evt-%event_id.number% %level% %word%\n",
//! ]);
//!
//! // A name can refer to a root rule or a nested capture. Without wildcards the query must
//! // match the whole value, so "42" matches the capture but not the full event ID.
//! let number = SearchString::parse("42").unwrap();
//! assert!(number.search_by_name(&spec, "event_id").is_empty());
//! assert!(!number.search_by_name(&spec, "event_id.number").is_empty());
//!
//! // A trailing `*` allows any suffix. Results are in shape order, not a list of event hits.
//! let query = SearchString::parse("evt-42 *").unwrap();
//! let shape_refs = Vec::from_iter(shapes.iter().map(String::as_str));
//! let results: Vec<Vec<Interpretation>> = query.search_by_log_shapes(&spec, &shape_refs);
//! assert!(results[0].is_empty());
//! assert!(!results[1].is_empty());
//!
//! // Interpretations are alternatives. Within one, apply all non-static predicates to the
//! // corresponding leaf values in order. Omitted trailing leaves are unconstrained.
//! for interpretation in &results[1] {
//!     let mut predicates = interpretation.leaf_queries.iter().filter(|q| !q.is_static_text());
//!     let first = predicates.next().unwrap();
//!     assert_eq!(&*first.fully_qualified_name, "event_id.number");
//!     assert_eq!(first.string_value, "42");
//! }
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
