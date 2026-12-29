mod encoding;
mod rule;
mod spec_file;
#[cfg(test)]
mod test;

use std::collections::BTreeMap;
use std::num::NonZero;
use std::sync::Arc;

pub use encoding::Encoding;
pub use encoding::EncodingIdx;
pub use rule::CaptureRef;
pub use rule::ResolvedCapture;
pub use rule::RootRule;
pub use rule::RuleIdx;
pub use rule::RuleInfo;

use crate::byte_scan::ByteSet;
use crate::dfa::FlattenedDfa;
use crate::dfa::Tdfa;
use crate::nfa::Tnfa;
use crate::parser::Parser;
use crate::regex::AnchoredRegex;
use crate::regex::Regex;
use crate::regex::RegexError;
use crate::regex::RegexPlaceholderLookup;
use crate::search::decompose::ShapeModelCache;
use crate::search::decompose::memo::Memo;
use crate::utils::utf8::lead_byte_of;

/// A blank [`ParsingSpec`], used for default values that require a `'static` spec reference.
///
/// A `static` rather than an associated `const` because the caches are interior-mutable, so a
/// borrow of a `const` temporary (as in [`crate::log_event::LogEvent::BLANK`]) is not allowed.
pub static BLANK: ParsingSpec = ParsingSpec {
    rules: Vec::new(),
    placeholders: Vec::new(),
    delimiters: String::new(),
    encodings: Vec::new(),
    combined_dfa: FlattenedDfa::BLANK,
    has_unanchored_rules: false,
    is_ascii_delimiter: [false; 0x80],
    scan: ByteSet::Empty,
    unanchored_scan: None,
    shape_models: ShapeModelCache::new(),
    rule_nfas: Memo::new(),
};

/// General error type for [`ParsingSpec`] errors.
#[derive(Debug)]
pub enum ParsingSpecError {
    Regex(RegexError),
    Placeholder { old: Regex, new: Regex },
    DuplicateEncoding { old: Arc<Encoding>, new: Regex },
    EncodingWithCaptures(Regex),
}

impl From<RegexError> for ParsingSpecError {
    fn from(error: RegexError) -> Self {
        Self::Regex(error)
    }
}

/// Used to construct a [`ParsingSpec`].
#[derive(Debug, Clone)]
pub struct ParsingSpecBuilder {
    rules_by_priority: BTreeMap<i32, Vec<(Arc<str>, AnchoredRegex)>>,
    /// Placeholder definitions in insertion order, which is dependency order for spec file
    /// definitions (placeholders must be defined before they are used).
    placeholders: Vec<Regex>,
    placeholder_indices: BTreeMap<String, usize>,
    encodings: Vec<Arc<Encoding>>,

    /// Cached (canonicalized) DFA for [`ParsingSpec::combined_dfa`].
    maybe_cached_dfa: Option<FlattenedDfa>,

    delimiters: String,
}

impl ParsingSpecBuilder {
    pub fn new() -> Self {
        Self {
            rules_by_priority: BTreeMap::new(),
            placeholders: Vec::new(),
            placeholder_indices: BTreeMap::new(),
            encodings: Vec::new(),
            maybe_cached_dfa: None,
            delimiters: ParsingSpec::DEFAULT_DELIMITERS.to_owned(),
        }
    }

    /// # Type Parameters
    ///
    /// * `LikeString` - String-like delimiter parameter convertible into `String`.
    ///
    /// Panics if `delimiters` is empty.
    pub fn set_delimiters<LikeString>(&mut self, delimiters: LikeString) -> &mut Self
    where
        LikeString: Into<String>,
    {
        let mut delimiters: String = delimiters.into();
        assert!(!delimiters.is_empty());
        if !delimiters.contains('\n') {
            delimiters.push('\n');
        }
        self.delimiters = delimiters;
        self.maybe_cached_dfa = None;
        self
    }

    /// Adds a rule with the default priority `0`.
    ///
    /// Panics if `name` is empty or one of the reserved words:
    ///
    /// - `"delimiters"`
    ///
    /// # Type Parameters
    ///
    /// * `LikeString` - String-like rule name type convertible into `Arc<str>`.
    pub fn add_rule<LikeString>(
        &mut self,
        name: LikeString,
        pattern: &str,
    ) -> Result<&mut Self, RegexError>
    where
        LikeString: Into<Arc<str>>,
    {
        self.add_rule_with_priority(name, pattern, 0)
    }

    /// Adds a rule with the given priority; larger integer value has higher priority. Within a
    /// priority level, rules are prioritized by insertion order.
    ///
    /// Panics if `name` is empty or one of the reserved words:
    ///
    /// - `"delimiters"`
    ///
    /// # Type Parameters
    ///
    /// * `LikeString` - String-like rule name type convertible into `Arc<str>`.
    pub fn add_rule_with_priority<LikeString>(
        &mut self,
        name: LikeString,
        pattern: &str,
        priority: i32,
    ) -> Result<&mut Self, RegexError>
    where
        LikeString: Into<Arc<str>>,
    {
        let name: Arc<str> = name.into();
        assert!(!name.is_empty());
        assert_ne!(&*name, "delimiters");

        let regex: AnchoredRegex =
            AnchoredRegex::from_pattern_with_placeholders(pattern, name.clone(), self)?;

        let rules: &mut Vec<(Arc<str>, AnchoredRegex)> = self
            .rules_by_priority
            .entry(priority)
            .or_insert_with(Vec::new);

        rules.push((name, regex));

        self.maybe_cached_dfa = None;
        Ok(self)
    }

    /// # Panics
    ///
    /// Panics if `name` is empty or one of the reserved words:
    ///
    /// - `"delimiters"`
    ///
    /// # Errors
    ///
    /// ## Returned directly
    ///
    /// * [`ParsingSpecError::Placeholder`] if `name` is already defined. A duplicate does not
    ///     modify the builder.
    ///
    /// ## Forwarded from calls
    ///
    /// * [`LikeRegex::try_into`]'s errors, as [`RegexError`].
    ///
    /// # Type Parameters
    ///
    /// * `LikeString` - String-convertible type.
    /// * `LikeRegex` - Regex-convertible type, e.g. `&str`, `String`, or `Regex`.
    ///
    ///   If `&str` or `String`, it is parsed as a regex pattern without further expansion of
    ///   contained placeholders; i.e. it cannot contain other placeholders. If placeholder
    ///   expansion is required, manually parse with [`Regex::from_pattern_with_placeholders`].
    ///
    pub fn add_placeholder<LikeString, LikeRegex>(
        &mut self,
        name: LikeString,
        regex: LikeRegex,
    ) -> Result<&mut Self, ParsingSpecError>
    where
        LikeString: Into<String>,
        LikeRegex: TryInto<Regex>,
        RegexError: From<LikeRegex::Error>,
    {
        let name: String = name.into();
        assert!(!name.is_empty());
        assert_ne!(name, "delimiters");

        let new: Regex = regex.try_into().map_err(RegexError::from)?;

        if let Some(&idx) = self.placeholder_indices.get(&name) {
            let old: Regex = self.placeholders[idx].clone();
            return Err(ParsingSpecError::Placeholder { old, new });
        }

        let idx: usize = self.placeholders.len();
        self.placeholders.push(new);
        self.placeholder_indices.insert(name, idx);

        self.maybe_cached_dfa = None;
        Ok(self)
    }

    /// Adds an [`Encoding`] without invalidating the cached DFA. The DFA stores encoding indices,
    /// so callers must supply the same names and patterns in the same order on every load. This is
    /// not checked.
    ///
    /// # Errors
    ///
    /// ## Returned directly
    ///
    /// * [`ParsingSpecError::DuplicateEncoding`] if `name` is already defined.
    /// * [`ParsingSpecError::EncodingWithCaptures`] if `regex` contains captures.
    ///
    /// An error does not modify the builder.
    ///
    /// ## Forwarded from calls
    ///
    /// * [`LikeRegex::try_into`]'s errors, as [`RegexError`].
    ///
    /// # Type Parameters
    ///
    /// * `LikeString` - String-convertible type.
    /// * `LikeRegex` - Regex-convertible type, e.g. `&str`, `String`, or `Regex`.
    ///
    ///   If `&str` or `String`, it is parsed as a regex pattern without further expansion of
    ///   contained placeholders; i.e. it cannot contain other placeholders. If placeholder
    ///   expansion is required, manually parse with [`Regex::from_pattern_with_placeholders`].
    ///
    /// # Panics
    ///
    /// Panics if `name` is empty.
    ///
    pub fn add_encoding<LikeString, LikeRegex>(
        &mut self,
        name: LikeString,
        regex: LikeRegex,
    ) -> Result<&mut Self, ParsingSpecError>
    where
        LikeString: Into<String>,
        LikeRegex: TryInto<Regex>,
        RegexError: From<LikeRegex::Error>,
    {
        let name: String = name.into();
        assert!(!name.is_empty());

        let regex: Regex = regex.try_into().map_err(RegexError::from)?;

        if let Some(other) = self.encodings.iter().find(|other| other.name == name) {
            return Err(ParsingSpecError::DuplicateEncoding {
                old: other.clone(),
                new: regex,
            });
        }

        if regex.contains_capture() {
            return Err(ParsingSpecError::EncodingWithCaptures(regex));
        }

        let idx: NonZero<u16> = u16::try_from(self.encodings.len())
            .ok()
            .and_then(|n| NonZero::<u16>::MIN.checked_add(n))
            .expect("too many encodings");
        let idx: EncodingIdx = EncodingIdx::from(idx);
        let nfa: Tnfa = Tnfa::for_regex(&regex);
        self.encodings.push(Arc::new(Encoding {
            idx,
            name,
            regex,
            nfa,
        }));

        Ok(self)
    }

    pub fn set_cached_dfa(&mut self, cached: FlattenedDfa) -> &mut Self {
        self.maybe_cached_dfa = Some(cached);
        self
    }

    pub fn build(self) -> ParsingSpec {
        let mut rules: Vec<RootRule> = Vec::new();

        let mut index: NonZero<u16> = NonZero::<u16>::MIN;
        for (priority, rules_at_priority) in self.rules_by_priority.into_iter().rev() {
            for (rule_name, rule_regex) in rules_at_priority.into_iter() {
                let rule_idx: RuleIdx = RuleIdx::new(index);

                rules.push(RootRule::new(
                    rule_idx, rule_name, priority, rule_regex, &self.encodings,
                ));

                index = index
                    .checked_add(1)
                    .expect("more than `u16::MAX` rules (not supported)");
            }
        }

        let has_unanchored_rules: bool = rules.iter().any(|r| !r.regex.anchor_before);

        let combined_dfa: FlattenedDfa = self.maybe_cached_dfa.unwrap_or_else(|| {
            debug!("[dfa] determinizing main dfa for parsing...");
            now!(t0);
            let main_dfa: Tdfa = Tdfa::for_rules(&rules, &self.delimiters, &self.encodings);
            now!(t1);
            debug!(
                "[dfa] determinizing took {} ms. canonicalizing...",
                millis!(t0, t1)
            );
            let minimized: Tdfa = main_dfa.canonicalize();
            now!(t2);
            debug!("[dfa] canonicalizing took {} ms.", millis!(t1, t2));
            now!(t3);
            let dfa_for_parsing: FlattenedDfa = minimized.flatten();
            now!(t4);
            debug!(
                "[dfa] compressing main dfa for parsing took {} ms.",
                millis!(t3, t4)
            );
            dfa_for_parsing
        });

        // `probe` is a representative non-delimiter lookbehind character. The combined DFA's first
        // transition is on the lookbehind, and only distinguishes delimiters (which `^` rules
        // require) from everything else (see `lookaround_transitions`), so every non-delimiter
        // leads to the same state: the one where only unanchored rules are alive. The first ASCII
        // non-delimiter (usually `'\0'`) is just a convenient choice. `None` only if every ASCII
        // character is a delimiter; that just disables the unanchored scan (a non-ASCII probe would
        // also do).
        let probe: Option<u32> =
            (0..0x80).find(|&b: &u32| !self.delimiters.contains(char::from_u32(b).unwrap()));

        // The bytes an unanchored rule may start with: the startable bytes after `probe`. Empty if
        // there are no unanchored rules (the lexer then only probes boundaries).
        let unanchored_bytes: Vec<u8> = match probe {
            Some(probe) if has_unanchored_rules => combined_dfa.initial_bytes(probe),
            _ => Vec::new(),
        };

        // The unanchored scan, only if the set is non-empty, sparse, and exactly representable: the
        // lexer relies on `contains` to classify hits. A scan stopping at most bytes loses to the
        // general engine (`execute_leftmost`, used when this is `None` but there are unanchored
        // rules); 64 is a guess, to be tuned.
        let unanchored_scan: Option<ByteSet> = if !unanchored_bytes.is_empty()
            && unanchored_bytes.len() <= 64
        {
            Some(ByteSet::from_bytes(unanchored_bytes.iter().copied())).filter(ByteSet::is_exact)
        } else {
            None
        };

        // Only ASCII delimiters: every byte of a multi-byte scalar is >= 0x80.
        let mut is_ascii_delimiter: [bool; 0x80] = [false; 0x80];
        for &byte in self.delimiters.as_bytes() {
            if byte < 0x80 {
                is_ascii_delimiter[usize::from(byte)] = true;
            }
        }

        // ASCII delimiters directly; non-ASCII delimiters via their lead byte, with membership
        // confirmed at scan-hit time (a superset is fine, but never a continuation byte; see the
        // warning on `ParsingSpec::scan`). The unanchored first bytes only when the lexer uses the
        // unanchored scan; otherwise it uses `execute_leftmost` (or has no unanchored rules) and
        // they would only cause extra hits.
        let delimiter_bytes = self.delimiters.chars().map(|ch: char| {
            if ch.is_ascii() {
                ch as u8
            } else {
                lead_byte_of(ch as u32, ch.len_utf8())
            }
        });
        let scan: ByteSet = if unanchored_scan.is_some() {
            ByteSet::from_bytes(delimiter_bytes.chain(unanchored_bytes))
        } else {
            ByteSet::from_bytes(delimiter_bytes)
        };
        debug_assert!(
            (0x80..0xC0).all(|byte: u8| !scan.contains(byte)),
            "the lexer's scan must never match a UTF-8 continuation byte",
        );

        let placeholders: Vec<(String, Regex)> = {
            let mut names: Vec<Option<String>> = vec![None; self.placeholders.len()];
            for (name, idx) in self.placeholder_indices {
                names[idx] = Some(name);
            }
            Vec::from_iter(
                names
                    .into_iter()
                    .zip(self.placeholders)
                    .map(|(name, regex)| (name.expect("placeholder is missing its name"), regex)),
            )
        };

        ParsingSpec {
            rules,
            placeholders,
            delimiters: self.delimiters,
            encodings: self.encodings,
            combined_dfa,
            has_unanchored_rules,
            is_ascii_delimiter,
            scan,
            unanchored_scan,
            shape_models: ShapeModelCache::new(),
            rule_nfas: Memo::new(),
        }
    }
}

impl RegexPlaceholderLookup for ParsingSpecBuilder {
    fn lookup(&mut self, name: &str) -> Option<Regex> {
        let idx: usize = *self.placeholder_indices.get(name)?;
        Some(self.placeholders[idx].clone())
    }
}

/// A `ParsingSpec` is conceptually a list of rules and a set of delimiter characters.
///
/// [`Rule`]s may be added with a specific integer priority; larger integer value means higher
/// priority. Within a priority level, rules are prioritized by insertion order.
///
#[derive(Debug, Clone)]
pub struct ParsingSpec {
    pub rules: Vec<RootRule>,
    pub placeholders: Vec<(String, Regex)>,

    pub delimiters: String,

    pub encodings: Vec<Arc<Encoding>>,

    /// DFA used for lexing/parsing: determine which root rule matched, without executing tags for
    /// matching sub-rules. Should be constructed and executed with anchor/lookaround characters.
    pub combined_dfa: FlattenedDfa,

    /// Whether any rule lacks `^`.
    pub has_unanchored_rules: bool,

    /// Whether the byte is an ASCII delimiter (a delimiter character < 0x80).
    pub is_ascii_delimiter: [bool; 0x80],

    /// What the lexer scans for: ASCII delimiters, lead bytes of non-ASCII delimiters, and (when
    /// exact, see [`unanchored_scan`]) the first bytes of unanchored rules.
    ///
    /// May match more than these (a lead byte shared with a non-delimiter, or [`ByteSet::is_exact`]
    /// being false); the lexer re-checks every hit, so a false positive only costs a re-check.
    ///
    /// WARNING: it must never match a UTF-8 continuation byte (`0x80..=0xBF`), even falsely, so
    /// that every hit is the start of a scalar (the lexer decodes and probes hits). This holds
    /// because no member is a continuation byte, and a [`ByteSet`] only falsely matches bytes whose
    /// high nibble some member has (`0x8`-`0xB` never do). Checked by a `debug_assert!` in
    /// [`ParsingSpecBuilder::build`].
    pub scan: ByteSet,
    /// First-byte scan over the startable byte set of the *unanchored* rules (the post-lookbehind
    /// states for a non-delimiter probe; see design B). `None` (run
    /// [`FlattenedDfa::execute_leftmost`] over everything) when there are unanchored rules but
    /// their set is inexact or too dense to be worthwhile.
    pub unanchored_scan: Option<ByteSet>,

    /// Prefilter models for log-shape search, built on demand and shared across [`Parser`]s created
    /// from this spec.
    ///
    /// A spec is long-lived and typically searched repeatedly against the same set of shapes, so
    /// this turns a per-query cost into a per-shape one. See [`ShapeModelCache`].
    shape_models: ShapeModelCache,
    /// Per-rule NFAs used by rule-fit checks, built on demand and shared across queries.
    rule_nfas: Memo<Box<str>, Arc<Vec<Tnfa>>>,
}

impl ParsingSpec {
    pub const DEFAULT_DELIMITERS: &str = " \t\r\n:,!;%";

    /// The shape-model cache backing [`crate::search::SearchString::search_by_log_shapes`].
    pub fn shape_models(&self) -> &ShapeModelCache {
        &self.shape_models
    }

    /// Create a new [`Parser`] that shares this spec.
    ///
    /// Parsers are cheap to create once the spec and its DFA have been built, and each caller owns
    /// a mutable parser; there may be many parsers per spec.
    pub fn create_parser(self: &Arc<Self>) -> Parser {
        Parser::new(self.clone())
    }

    /// (Sub)rules with the exact fully qualified name match.
    pub fn rules_for_name(&self, name: &str) -> Vec<(&RuleInfo, &Regex)> {
        let parts: Vec<&str> = name.split('.').collect::<Vec<_>>();
        let rule_name: &str = parts.first().copied().expect("name fragment is empty");
        let capture_names: &[&str] = &parts[1..];

        if let Some(first) = capture_names.first().copied() {
            let mut possibilities: Vec<(&RuleInfo, &Regex)> = Vec::new();
            for root_rule in self.rules.iter() {
                if &*root_rule.name != rule_name {
                    continue;
                }
                root_rule.find_capture(
                    root_rule.regex.root_item(),
                    first,
                    &capture_names[1..],
                    &mut possibilities,
                );
            }
            possibilities
        } else {
            // Just a root name; no trailing parts.
            self.rules
                .iter()
                .filter(|root_rule| &*root_rule.name == rule_name)
                .map(|root_rule| (&root_rule[None], &root_rule.regex.regex))
                .collect::<Vec<_>>()
        }
    }

    /// Converts a shape string to a regular expression. References to rules (by name) should be
    /// enclosed with percent symbols as `%foo.bar%`. Returns `Err(name)` if a name is not found.
    pub fn automata_for_shape(&self, shape: &str) -> Result<Tnfa, String> {
        self.automata_for_fragments(&self.split_log_shape(shape))
    }

    /// Converts a sequence of shape fragments to an automaton.
    ///
    /// Split out from [`Self::automata_for_shape`] so a caller can build a **prefix** of a shape. A
    /// query that is not anchored at the end finishes with a wildcard that consumes everything past
    /// its last literal run, so shape parts beyond that run only ever match `.*` and need never be
    /// built. Real shapes carry tens of thousands of characters of trailing static text, and one
    /// state is emitted per character, so not building it is the difference between a ~20-state
    /// intersection and a ~20 000-state one.
    ///
    /// Note the elided tail is dropped outright rather than replaced by `.*`: a wildcard is a
    /// *superset* of the text it stands for, and would let a run straddle into the tail in ways the
    /// real text forbids, inventing interpretations the full shape does not have.
    ///
    /// Returns `Err(name)` if a name is not found.
    pub fn automata_for_fragments(&self, fragments: &[LogShapeFragment]) -> Result<Tnfa, String> {
        let mut sequence: Vec<Tnfa> = Vec::new();

        for fragment in fragments.iter() {
            match fragment {
                LogShapeFragment::Text(text) => {
                    let regex: Regex =
                        Regex::Sequence(text.chars().map(Regex::Literal).collect::<Vec<_>>());
                    sequence.push(Tnfa::for_regex(&regex));
                },
                LogShapeFragment::Rule(rule_name) => {
                    let rules: Vec<(&RuleInfo, &Regex)> = self.rules_for_name(rule_name);

                    let branches: Tnfa = rules
                        .iter()
                        .map(|&(info, regex)| {
                            // Capture tags need the actual root rule (to resolve capture names),
                            // but the fragment's accepting states must be `NIL` for `concat`.
                            Tnfa::for_single_rule(info.root_idx, regex, &[])
                                .with_accepting_rule(RuleIdx::NIL)
                        })
                        .reduce(|lhs, rhs| lhs.alternate(&rhs))
                        .ok_or_else(|| rule_name.clone())?;

                    sequence.push(branches);
                },
            }
        }

        Ok(sequence
            .into_iter()
            .fold(Tnfa::epsilon(), |accum, x| accum.concat(&x)))
    }

    /// Parses/splits a log shape string into fragments. Panics on invalid input.
    pub fn split_log_shape(&self, shape: &str) -> Vec<LogShapeFragment> {
        const SEPARATOR: char = '%';

        enum Kind {
            Text(String),
            Rule(String),
        }

        let mut sequence: Vec<LogShapeFragment> = Vec::new();

        let mut current: Kind = Kind::Text(String::new());

        for ch in shape.chars() {
            match current {
                Kind::Text(mut buffer) => {
                    if ch == SEPARATOR {
                        // Append static text.
                        if !buffer.is_empty() {
                            sequence.push(LogShapeFragment::Text(buffer));
                        }

                        // Switch to parsing rule name.
                        current = Kind::Rule(String::new());
                    } else {
                        buffer.push(ch);
                        current = Kind::Text(buffer);
                    }
                },
                Kind::Rule(mut rule_name) => {
                    if ch == SEPARATOR {
                        // Check for `%%` escape.
                        if rule_name.is_empty() {
                            // Switch back to static text.
                            current = Kind::Text("%".to_owned());
                            continue;
                        }

                        // Append rule regexes.
                        sequence.push(LogShapeFragment::Rule(rule_name));

                        // Switch to static text.
                        current = Kind::Text(String::new());
                    } else {
                        rule_name.push(ch);
                        current = Kind::Rule(rule_name);
                    }
                },
            }
        }

        let Kind::Text(buffer): Kind = current else {
            panic!("malformed log shape '{}'", shape.escape_default());
        };
        if !buffer.is_empty() {
            sequence.push(LogShapeFragment::Text(buffer));
        }

        sequence
    }

    /// The NFAs of the rule rows named `name`, built once per spec and reused by search
    /// decomposition's rule-fit checks.
    pub(crate) fn rule_nfas_for_name(&self, name: &str) -> Arc<Vec<Tnfa>> {
        self.rule_nfas.get_or_insert_with(name, || {
            let rows: Vec<(&RuleInfo, &Regex)> = self.rules_for_name(name);
            Arc::new(Vec::from_iter(rows.into_iter().map(|(info, regex)| {
                Tnfa::for_single_rule(info.root_idx, regex, &[])
            })))
        })
    }
}

impl ParsingSpec {
    /// The root rule for `idx`, or `None` if `idx` is out of range (e.g. [`RuleIdx::NIL`], used for
    /// search/encoding automata).
    pub fn maybe_root_rule(&self, idx: RuleIdx) -> Option<&RootRule> {
        let i: usize = usize::from(u16::from(idx)).checked_sub(1)?;
        self.rules.get(i)
    }

    /// Resolve a [`CaptureRef`] (whose tag carried its root rule) against this spec.
    pub fn resolve_capture(&self, capture: CaptureRef) -> Option<(&RuleInfo, Arc<str>)> {
        let rule: &RootRule = self.maybe_root_rule(capture.rule_idx)?;
        let info: &RuleInfo = rule.rule_info.get(usize::from(capture.capture_id))?;
        Some((info, info.fully_qualified_name.clone()))
    }
}

impl Eq for ParsingSpec {}

impl PartialEq for ParsingSpec {
    fn eq(&self, other: &Self) -> bool {
        (
            &self.rules,
            &self.delimiters,
            &self.placeholders,
            &self.encodings,
        )
            .eq(&(
                &other.rules,
                &other.delimiters,
                &other.placeholders,
                &other.encodings,
            ))
    }
}

impl std::ops::Index<RuleIdx> for ParsingSpec {
    type Output = RootRule;

    fn index(&self, idx: RuleIdx) -> &Self::Output {
        &self.rules[usize::from(u16::from(idx)) - 1]
    }
}

impl std::ops::Index<EncodingIdx> for ParsingSpec {
    type Output = Arc<Encoding>;

    fn index(&self, idx: EncodingIdx) -> &Self::Output {
        &self.encodings[usize::from(u16::from(idx) - 1)]
    }
}

/// A "fragment" of a log shape; a log shape is a sequence of (static) text and rule
/// references/placeholders.
#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
pub enum LogShapeFragment {
    Text(String),
    Rule(String),
}
