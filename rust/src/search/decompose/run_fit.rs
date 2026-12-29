//! Answers "can the rule(s) named `name` satisfy this piece of a query?" for one
//! `(name, piece, pinning)` triple, memoized across shapes.
//!
//! # Why this exists
//!
//! Searching a log shape by intersecting automata costs the size of the *whole shape*. Real shapes
//! are dominated by static text -- in the HDFS corpus, 403 shapes are 22KB of banner text wrapped
//! around two small rules -- so that cost is paid on material that a plain substring search could
//! handle.
//!
//! Placement instead asks the question *per rule*, per piece of the query: can the rule begin with,
//! end with, contain, or exactly match this piece? That cost is the size of the rule (tens of
//! states), not the shape (tens of thousands), and the answer is **independent of the shape**, so
//! it is cached and reused by every shape that mentions the rule. In the same corpus there are
//! 14,501 rule references but only 111 distinct rule names.
//!
//! Each question is a search language-intersection test against the rule: `*piece*`, `piece*`,
//! `*piece`, or `piece` -- the same four-pinning generalisation in [`Pinned`] that every placement
//! case asks. The query's NFA is intersected with each rule row's cached NFA; only whether the
//! intersection is non-empty is needed, so no paths or interpretations are materialized.
//!
//! [`RunFitCache::guarantees_piece`] asks the stronger question: must *every* value fit? It looks
//! for a counterexample using a deterministic literal matcher instead of the query NFA.

mod guarantee;
#[cfg(test)]
mod test;

use std::sync::Arc;

use crate::nfa::Tnfa;
use crate::parsing_spec::ParsingSpec;
use crate::regex::Regex;
use crate::search::SearchString;
use crate::search::SymbolicChar;
use crate::search::decompose::memo::Memo;
use crate::search::render_query_string;

/// Which ends of the rule's match the piece pins.
///
/// A piece of a query pins an end it abuts: the start when the query is anchored there or the
/// preceding part runs into this one, the end when the query is anchored there or the piece
/// straddles into what follows. A run wholly inside a rule pins neither.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pinned {
    /// The rule's match must *begin* with the piece.
    pub start: bool,
    /// The rule's match must *end* with the piece.
    pub end: bool,
}

impl Pinned {
    /// Wraps the *literal* piece in the wildcards that express the pinning.
    ///
    /// The piece is escaped, so it round-trips through [`SearchString::parse`] as literal text even
    /// when it contains `*` or `\`.
    pub fn wrap(&self, piece: &str) -> String {
        let mut query: String = String::with_capacity(piece.len() + 2);
        if !self.start {
            query.push('*');
        }
        for c in piece.chars() {
            if matches!(c, '*' | '\\') {
                query.push('\\');
            }
            query.push(c);
        }
        if !self.end {
            query.push('*');
        }
        query
    }

    /// Whether both ends are pinned, i.e. the rule must match `piece` exactly.
    pub fn exact(&self) -> bool {
        self.start && self.end
    }
}

/// Which side of a rendered value a padding wildcard sits on; see [`RunFitCache::has_slack`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Side {
    /// Text the rule emits before the value.
    Before,
    /// Text the rule emits after the value.
    After,
}

#[derive(Clone, Debug, Default)]
pub struct RunFitCache {
    /// Keyed by rule name, then wrapped query. Nesting lets hits borrow both strings without
    /// allocating cache-key boxes.
    matched: Memo<Box<str>, Arc<Memo<Box<str>, bool>>>,
    /// Same keys as `matched`, but a possible match need not be a guarantee.
    guaranteed: Memo<Box<str>, Arc<Memo<Box<str>, bool>>>,
    /// [`RunFitCache::has_slack`], keyed by name, then rendered value, with a side-specific map.
    slack: Memo<Box<str>, Arc<SlackEntry>>,
}

impl RunFitCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the rule(s) named `name` can match `query`, which may contain wildcards.
    ///
    /// Used where one rule reference holds pieces of *several* runs. Placement validates a run at a
    /// time, but a rule that admits each run separately need not admit them together: an
    /// alternation such as `INFO|WARN` matches either alone and neither pair. `query` is the value
    /// that will be reported for the capture, so this asks precisely the question the reported
    /// answer claims.
    #[must_use]
    pub fn matches_query(&self, spec: &ParsingSpec, name: &str, query: &str) -> bool {
        self.get(spec, name, query)
    }

    /// Whether the rule(s) named `name` can match `piece`, pinned as `pinned`.
    ///
    /// `piece` is literal text; it is escaped before being wrapped.
    #[must_use]
    pub fn matches_piece(
        &self,
        spec: &ParsingSpec,
        name: &str,
        piece: &str,
        pinned: Pinned,
    ) -> bool {
        self.get(spec, name, &pinned.wrap(piece))
    }

    /// Whether some match of the rule(s) named `name` is `value` with at least one more character
    /// on `side`: i.e. whether `L(rule)` meets `L(.+ value)` (or `L(value .+)`).
    ///
    /// This decides whether a padding `*` on that side of a reported capture can be dropped.
    /// `L(*v) = L(v) | L(.+ v)`, so if the rule has no match in `L(.+ v)`, then
    /// `L(rule) & L(*v) = L(rule) & L(v)`, and reporting `v` loses nothing. The converse need not
    /// hold -- a match in `L(.+ v)` may also lie in `L(v)` (rule `aa`, `v = a*`) -- so a `true`
    /// keeps a `*` that was not strictly needed: conservative, never unsound.
    ///
    /// It cannot be asked as a glob query through [`Self::matches_query`]: that decides only
    /// whether `L(rule) & L(*v)` is non-empty, which says nothing about whether the `*` is used.
    /// With rule `a|ba` and `v = a*`, `a*` is satisfiable, yet `ba` is a match `a*` would drop. So
    /// it is a direct intersection of the rule's automaton with `.+ v`, built from the same
    /// primitives the engine uses.
    ///
    /// An unresolved name is answered `true`, keeping the padding.
    #[must_use]
    pub fn has_slack(
        &self,
        spec: &ParsingSpec,
        name: &str,
        value: &[SymbolicChar],
        side: Side,
    ) -> bool {
        let rendered: String = render_query_string(value);
        let entries: Arc<SlackEntry> = self
            .slack
            .get_or_insert_with(name, || Arc::new(SlackEntry::default()));
        let cache: &Memo<Box<str>, bool> = match side {
            Side::Before => &entries.before,
            Side::After => &entries.after,
        };
        cache.get_or_insert_with(rendered.as_str(), || {
            let rule_nfas: Arc<Vec<Tnfa>> = spec.rule_nfas_for_name(name);
            if rule_nfas.is_empty() {
                return true;
            }

            let more: [Regex; 2] = [
                Regex::AnyChar,
                Regex::KleeneClosure(Box::new(Regex::AnyChar)),
            ];
            let mut items: Vec<Regex> = Vec::with_capacity(value.len() + 2);
            if Side::Before == side {
                items.extend(more.iter().cloned());
            }
            items.extend(value.iter().map(SymbolicChar::to_regex));
            if Side::After == side {
                items.extend(more.iter().cloned());
            }
            let pattern: Tnfa = Tnfa::for_regex(&Regex::Sequence(items));

            rule_nfas
                .iter()
                .any(|rule_nfa| rule_nfa.intersect::<false>(&pattern).is_some())
        })
    }

    /// The number of cached match and guarantee answers, excluding slack checks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.matched.len_by(|entries| entries.len())
            + self.guaranteed.len_by(|entries| entries.len())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.matched.is_empty() && self.guaranteed.is_empty() && self.slack.is_empty()
    }

    pub fn clear(&self) {
        self.matched.clear();
        self.guaranteed.clear();
        self.slack.clear();
    }

    /// Whether every value of every rule named `name` fits the literal `piece` as pinned.
    ///
    /// Only `true` is a proof. Unknown names and exhausted proof budgets yield `false` too.
    #[must_use]
    pub(crate) fn guarantees_piece(
        &self,
        spec: &ParsingSpec,
        name: &str,
        piece: &str,
        pinned: Pinned,
    ) -> bool {
        // Bound even the allocation of the cache key for an oversized literal.
        if name.is_empty() || piece.len() > guarantee::MAX_PIECE_BYTES {
            return false;
        }
        let entries: Arc<Memo<Box<str>, bool>> = self
            .guaranteed
            .get_or_insert_with(name, || Arc::new(Memo::new()));
        entries.get_or_insert_with(pinned.wrap(piece).as_str(), || {
            let rules: Arc<Vec<Tnfa>> = spec.rule_nfas_for_name(name);
            guarantee::prove(&rules, piece, pinned)
        })
    }

    /// The memoized answer for `(name, query)`, computing on a miss.
    fn get(&self, spec: &ParsingSpec, name: &str, query: &str) -> bool {
        let entries: Arc<Memo<Box<str>, bool>> = self
            .matched
            .get_or_insert_with(name, || Arc::new(Memo::new()));
        entries.get_or_insert_with(query, || {
            if name.is_empty() {
                return false;
            }
            let search: SearchString = match SearchString::parse(query) {
                Ok(search) => search,
                Err(_) => return false,
            };
            let rule_nfas: Arc<Vec<Tnfa>> = spec.rule_nfas_for_name(name);
            if rule_nfas.is_empty() {
                return false;
            }
            let search_nfa: Tnfa = Tnfa::for_regex(&search.to_regex());
            rule_nfas
                .iter()
                .any(|rule_nfa| rule_nfa.intersect::<true>(&search_nfa).is_some())
        })
    }
}

/// A memoized answer for one `(name, query)` pair, on the same cache as [`matches_piece`].
///
/// The query string is the cache key: escaped literals and wildcard-bearing values cannot collide,
/// because an escaped `\*` is never bare `*`.
#[derive(Clone, Debug, Default)]
struct SlackEntry {
    before: Memo<Box<str>, bool>,
    after: Memo<Box<str>, bool>,
}
