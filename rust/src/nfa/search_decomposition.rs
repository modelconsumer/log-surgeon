use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;

use crate::graph::TarjanSccs;
use crate::nfa::NfaIdx;
use crate::nfa::NfaState;
use crate::nfa::Tnfa;
use crate::nfa::Transitions;
use crate::parsing_spec::CaptureRef;
use crate::parsing_spec::ParsingSpec;
use crate::parsing_spec::ResolvedCapture;
use crate::parsing_spec::RuleIdx;
use crate::search::SymbolicChar;

#[derive(Debug, Clone)]
pub struct Path {
    pub rule_idx: RuleIdx,
    pub components: Vec<PathComponent>,
}

impl Path {
    pub fn iter(&self) -> std::slice::Iter<'_, PathComponent> {
        self.components.iter()
    }

    pub fn len(&self) -> usize {
        self.components.len()
    }

    pub fn first(&self) -> Option<&PathComponent> {
        self.components.first()
    }

    pub fn last(&self) -> Option<&PathComponent> {
        self.components.last()
    }

    fn invariants(&self) {
        #[derive(Debug, Eq, PartialEq)]
        enum Kind {
            Start,
            Literal,
            Capture,
        }

        let mut last: Kind = Kind::Start;
        for component in self.components.iter() {
            last = match component {
                PathComponent::Literal(_) => {
                    assert_ne!(last, Kind::Literal);
                    Kind::Literal
                },
                PathComponent::Capture { .. } => Kind::Capture,
            };

            match component {
                PathComponent::Literal(contents) | PathComponent::Capture { contents, .. } => {
                    let mut last_was_star: bool = false;
                    for &ch in contents.iter() {
                        if ch == SymbolicChar::GlobStar {
                            assert!(!last_was_star);
                            last_was_star = true;
                        } else {
                            last_was_star = false;
                        }
                    }
                },
            }
        }
    }
}

impl std::fmt::Display for Path {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for part in self.components.iter() {
            part.fmt(fmt)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum PathComponent {
    Literal(Vec<SymbolicChar>),
    Capture {
        capture: ResolvedCapture,
        contents: Vec<SymbolicChar>,
    },
}

impl std::fmt::Display for PathComponent {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Literal(symbols) => {
                for &ch in symbols.iter() {
                    match ch {
                        SymbolicChar::Literal(ch) => {
                            if matches!(ch, '(' | ')' | '*' | '\\') {
                                fmt.write_str("\\")?;
                            }
                            ch.fmt(fmt)?;
                        },
                        SymbolicChar::GlobStar => {
                            '*'.fmt(fmt)?;
                        },
                    }
                }
            },
            Self::Capture { capture, contents } => {
                // TODO
                fmt.write_fmt(format_args!(
                    "(?<{:?}>{:?})",
                    capture.fully_qualified_name, contents
                ))?;
            },
        }
        Ok(())
    }
}

const PATH_TIMEOUT_MILLIS: u128 = 2 * 1000;

#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd)]
enum PathEdge {
    Literal(char),
    Capture {
        capture: ResolvedCapture,
        is_open: bool,
    },
    Wildcard,
}

impl PathEdge {
    fn is_wildcard(&self) -> bool {
        *self == Self::Wildcard
    }
}

impl std::hash::Hash for PathEdge {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Literal(ch) => {
                ch.hash(state);
            },
            Self::Capture { capture, is_open } => {
                capture.hash(state);
                is_open.hash(state);
            },
            Self::Wildcard => (),
        }
    }
}

impl std::fmt::Display for PathEdge {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Literal(ch) => {
                if matches!(ch, '(' | ')' | '*' | '\\') {
                    fmt.write_str("\\")?;
                }
                ch.fmt(fmt)
            },
            Self::Capture { capture, is_open } => {
                if *is_open {
                    fmt.write_fmt(format_args!("(?<{}>", capture.fully_qualified_name))
                } else {
                    fmt.write_str(")")
                }
            },
            Self::Wildcard => '*'.fmt(fmt),
        }
    }
}

#[derive(Debug, Clone, Eq, Ord, PartialEq, PartialOrd, Hash)]
struct PartialPath {
    edges: Vec<PathEdge>,
}

impl PartialPath {
    fn new(edges: Vec<PathEdge>) -> Self {
        Self { edges }
    }

    fn iter(&self) -> std::slice::Iter<'_, PathEdge> {
        self.edges.iter()
    }

    /// Renders this path's edges as [`PathComponent`]s.
    ///
    /// The path runs to an accepting state of the intersection, which means it has consumed the
    /// whole shape as well as the whole search; nothing is appended or assumed. A capture is
    /// therefore always closed by an explicit closing tag, and its contents are exactly what the
    /// rule produced -- possibly nothing, when the search pins it to the empty string.
    fn finish(self, rule_idx: RuleIdx) -> Path {
        let mut components: Vec<PathComponent> = Vec::new();
        let mut maybe_active_capture: Option<ResolvedCapture> = None;
        let mut symbols: Vec<SymbolicChar> = Vec::new();

        for edge in self.edges.iter() {
            match edge {
                &PathEdge::Literal(ch) => {
                    symbols.push(SymbolicChar::Literal(ch));
                },
                PathEdge::Capture { capture, is_open } => {
                    if let Some(active_capture) = maybe_active_capture {
                        // Closing capture.
                        assert!(!is_open);
                        assert_eq!(capture, &active_capture);
                        // `symbols` may be empty: a rule such as `(?<leaf>[a-z]*)` can match
                        // nothing, and an end-anchored query pins it to exactly that. The empty
                        // capture is the precise answer -- it says the rule produced no text -- so
                        // it is reported as-is rather than widened to `*`, which would claim the
                        // opposite.

                        components.push(PathComponent::Capture {
                            capture: active_capture,
                            contents: symbols,
                        });
                        symbols = Vec::new();
                        maybe_active_capture = None;
                    } else {
                        // Opening capture.
                        assert!(is_open);

                        if !symbols.is_empty() {
                            assert!(!matches!(
                                components.last(),
                                Some(PathComponent::Literal(_))
                            ));
                            components.push(PathComponent::Literal(symbols));
                        }
                        symbols = Vec::new();
                        maybe_active_capture = Some(capture.clone());
                    }
                },
                PathEdge::Wildcard => {
                    symbols.push(SymbolicChar::GlobStar);
                },
            }
        }
        // Every capture opened on this path was closed: the path reaches an accepting state, so the
        // automaton walked past each closing tag. A capture left open would mean the path stopped
        // mid-rule, which no longer happens now that the intersection always runs to the end.
        assert!(
            maybe_active_capture.is_none(),
            "path ended inside a capture: {maybe_active_capture:?}"
        );
        if !symbols.is_empty() {
            assert!(!matches!(
                components.last(),
                Some(PathComponent::Literal(_))
            ));
            components.push(PathComponent::Literal(symbols));
        }

        Path {
            rule_idx,
            components,
        }
    }
}

impl std::fmt::Display for PartialPath {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for edge in self.edges.iter() {
            edge.fmt(fmt)?;
        }
        Ok(())
    }
}

/// The prefixes of the paths being enumerated, sharing their common edges.
///
/// A prefix is a node, and its edges are the ones on the way down from the root. Enumeration
/// extends a prefix once per successor state, so keeping each prefix as its own `Vec` would cost
/// the length of the path at every step: copying it to extend it, and hashing and storing it to
/// recognise a repeat. Paths are as long as the shape (one edge per character of static text), so
/// that is quadratic. Here extending is one lookup, and since equal prefixes are the same node, a
/// node identifies its prefix.
struct PrefixTrie {
    /// `(parent, edge from the parent)` per node. The root is its own parent and has no edge.
    nodes: Vec<(usize, Option<PathEdge>)>,
    children: FxHashMap<(usize, PathEdge), usize>,
}

impl PrefixTrie {
    const ROOT: usize = 0;

    fn new() -> Self {
        Self {
            nodes: vec![(Self::ROOT, None)],
            children: FxHashMap::default(),
        }
    }

    /// The node for `prefix` extended by `edges`.
    fn extend(&mut self, prefix: usize, edges: &PartialPath) -> usize {
        edges
            .iter()
            .fold(prefix, |node, edge| self.push(node, edge))
    }

    /// The node for `prefix` extended by `edge`.
    ///
    /// Adjacent wildcards collapse into one, so that prefixes differing only in how many wildcards
    /// they repeat are the same node, and no path carries a `**`.
    fn push(&mut self, prefix: usize, edge: &PathEdge) -> usize {
        if edge.is_wildcard() && self.ends_in_wildcard(prefix) {
            return prefix;
        }
        let fresh: usize = self.nodes.len();
        let child: usize = *self.children.entry((prefix, edge.clone())).or_insert(fresh);
        if child == fresh {
            self.nodes.push((prefix, Some(edge.clone())));
        }
        child
    }

    fn ends_in_wildcard(&self, node: usize) -> bool {
        self.nodes[node]
            .1
            .as_ref()
            .is_some_and(PathEdge::is_wildcard)
    }

    /// The edges from the root down to `node`.
    fn path(&self, mut node: usize) -> PartialPath {
        let mut edges: Vec<PathEdge> = Vec::new();
        while let (parent, Some(edge)) = &self.nodes[node] {
            edges.push(edge.clone());
            node = *parent;
        }
        edges.reverse();
        PartialPath::new(edges)
    }
}

/// A set of the states of one SCC, each named by its position in the SCC.
#[derive(Clone, Eq, Hash, PartialEq)]
struct SccSubset(Box<[u64]>);

impl SccSubset {
    fn new(scc_len: usize) -> Self {
        Self(vec![0; scc_len.div_ceil(64)].into_boxed_slice())
    }

    fn contains(&self, position: usize) -> bool {
        ((self.0[position / 64] >> (position % 64)) & 1) == 1
    }

    /// Returns whether `position` was newly inserted.
    fn insert(&mut self, position: usize) -> bool {
        let inserted: bool = !self.contains(position);
        self.0[position / 64] |= 1 << (position % 64);
        inserted
    }
}

impl Tnfa {
    pub fn compute_paths(&self, spec: &ParsingSpec) -> Vec<Path> {
        let Some(begin): Option<&NfaState> = self.states.first() else {
            return Vec::new();
        };
        if !begin.is_accepting() && begin.transitions.len() == 0 {
            return Vec::new();
        }

        let tarjan: TarjanSccs = self.sccs();

        trace!(
            "have {} states, have {} sccs",
            self.states.len(),
            tarjan.sccs.len()
        );

        now!(t0);
        trace!("paths for each state...");
        let mut cache: Vec<Option<Vec<(PartialPath, NfaIdx)>>> = vec![None; self.states.len()];
        {
            let mut seen: Vec<bool> = vec![false; self.states.len()];
            seen[NfaIdx::BEGIN.0] = true;
            let mut stack: Vec<&NfaState> = vec![&self[NfaIdx::BEGIN]];
            while let Some(state) = stack.pop() {
                let paths: &[(PartialPath, NfaIdx)] =
                    self.compute_path_for_vertex(state, spec, &tarjan, &mut cache);
                for (_path, next) in paths.iter() {
                    if !seen[next.0] {
                        seen[next.0] = true;
                        stack.push(&self[*next]);
                    }
                }
            }
        }
        now!(t1);
        trace!(
            "done paths for each state {}.",
            t1.duration_since(t0).as_millis()
        );

        now!(t2);
        trace!("paths...");
        let mut finished: Vec<Path> = Vec::new();
        let mut prefixes: PrefixTrie = PrefixTrie::new();
        // A prefix reaching a state by two routes continues identically from both.
        let mut seen_prefixes: FxHashSet<(usize, NfaIdx)> = FxHashSet::default();
        {
            now!(t_start);
            let mut stack: Vec<(usize, &NfaState)> = vec![(PrefixTrie::ROOT, &self[NfaIdx::BEGIN])];
            while let Some((prefix, current)) = stack.pop() {
                now!(t_current);

                if millis!(t_start, t_current) > PATH_TIMEOUT_MILLIS {
                    eprintln!("timed out computing paths, potentially exponential input");
                    todo!();
                }

                if let Some((rule_idx, _)) = current.maybe_accepting_data {
                    finished.push(prefixes.path(prefix).finish(rule_idx));
                    continue;
                }
                for (next_path, next_idx) in cache[current.idx.0].as_ref().unwrap().iter() {
                    let extended: usize = prefixes.extend(prefix, next_path);
                    if seen_prefixes.insert((extended, *next_idx)) {
                        stack.push((extended, &self[*next_idx]));
                    }
                }
            }
        }
        now!(t3);
        trace!("done {}.", t3.duration_since(t2).as_millis());

        finished.iter().for_each(Path::invariants);

        finished
    }

    fn compute_path_for_vertex<'a>(
        &self,
        entry: &NfaState,
        spec: &ParsingSpec,
        tarjan: &TarjanSccs,
        cache: &'a mut Vec<Option<Vec<(PartialPath, NfaIdx)>>>,
    ) -> &'a [(PartialPath, NfaIdx)] {
        // Borrow checker chokes if we do `if let` here...
        if cache[entry.idx.0].is_some() {
            return cache[entry.idx.0].as_ref().unwrap();
        }

        let paths: &mut Vec<(PartialPath, NfaIdx)> = cache[entry.idx.0].insert(Vec::new());

        let scc: &[usize] = &tarjan.sccs[tarjan.vertices[entry.idx.0].scc];
        assert!(!scc.is_empty());

        if entry.is_accepting() {
            return paths;
        }

        if scc.len() == 1 {
            // Handled by reachability filter and early return for accepting states.
            assert!(entry.transitions.len() > 0);

            match &entry.transitions {
                Transitions::Interval(transitions) => {
                    assert_eq!(transitions.len(), 1);

                    #[allow(clippy::never_loop)]
                    for (interval, &target) in transitions.iter() {
                        assert!(
                            tarjan.vertices[target.0].encountered_at
                                > tarjan.vertices[entry.idx.0].encountered_at
                        );
                        assert!(tarjan.vertices[target.0].scc > tarjan.vertices[entry.idx.0].scc);

                        let ch: PathEdge = if interval.start() == interval.end() {
                            let ch: char = char::try_from(interval.start()).unwrap();
                            PathEdge::Literal(ch)
                        } else {
                            PathEdge::Wildcard
                        };
                        paths.push((PartialPath::new(vec![ch]), target));
                        break;
                    }
                },
                Transitions::Spontaneous(transitions) => {
                    for &target in transitions.iter() {
                        assert!(tarjan.vertices[target.0].scc > tarjan.vertices[entry.idx.0].scc);

                        paths.push((PartialPath::new(Vec::new()), target));
                    }
                },
                Transitions::Tagged {
                    tag,
                    positive,
                    target,
                } => {
                    assert!(tarjan.vertices[target.0].scc > tarjan.vertices[entry.idx.0].scc);

                    let maybe_capture: Option<ResolvedCapture> =
                        if *positive {
                            spec.resolve_capture(CaptureRef {
                                rule_idx: tag.rule_idx,
                                capture_id: tag.capture_id,
                            })
                            .filter(|(info, _)| info.is_leaf())
                            .map(|(_, fully_qualified_name)| ResolvedCapture {
                                capture: CaptureRef {
                                    rule_idx: tag.rule_idx,
                                    capture_id: tag.capture_id,
                                },
                                fully_qualified_name,
                            })
                        } else {
                            None
                        };

                    if let Some(capture) = maybe_capture {
                        let edge: PathEdge = PathEdge::Capture {
                            capture,
                            is_open: !tag.is_close,
                        };
                        paths.push((PartialPath::new(vec![edge]), *target));
                    } else {
                        paths.push((PartialPath::new(Vec::new()), *target));
                    }
                },
            }
        } else {
            self.compute_scc_path(entry, spec, tarjan, paths);
        }
        paths.sort();
        paths.dedup();
        paths
    }

    /// Every way through `entry`'s SCC: the edges of each simple path from `entry` to a state
    /// outside it, with that state.
    ///
    /// Only simple paths are followed, since going around a loop again says nothing new: the path
    /// starts with a wildcard, which stands for any number of earlier iterations.
    ///
    /// There can be exponentially many simple paths, e.g. `2^k` through `((a|b){k})+` under a
    /// wildcard, yet far fewer distinct results, as those all read `*`. What a partial path can
    /// still produce depends only on its last state, its edges so far, and the states it can still
    /// reach without revisiting one: a simple continuation never leaves that set, and every simple
    /// path inside it is a continuation. So of the partial paths agreeing on all three, only the
    /// first is continued. This is exact, and it is what keeps the walk from being exponential when
    /// the results are not.
    fn compute_scc_path(
        &self,
        entry: &NfaState,
        spec: &ParsingSpec,
        tarjan: &TarjanSccs,
        finished: &mut Vec<(PartialPath, NfaIdx)>,
    ) {
        let entry_scc: usize = tarjan.vertices[entry.idx.0].scc;
        let scc: &[usize] = &tarjan.sccs[entry_scc];
        let positions: FxHashMap<usize, usize> = FxHashMap::from_iter(
            scc.iter()
                .enumerate()
                .map(|(position, &vertex)| (vertex, position)),
        );
        // The edges that stay inside the SCC, by position.
        let successors: Vec<Vec<usize>> = Vec::from_iter(scc.iter().map(|&vertex| {
            Vec::from_iter(
                self.states[vertex]
                    .transitions
                    .successors()
                    .filter_map(|target| positions.get(&target.0).copied()),
            )
        }));

        let mut prefixes: PrefixTrie = PrefixTrie::new();
        // `(last state, edges so far, states still reachable)` of the partial paths continued.
        let mut continued: FxHashSet<(usize, usize, SccSubset)> = FxHashSet::default();
        let mut pending: Vec<usize> = Vec::new();

        // `(last state, edges so far, states on the path)`.
        let mut stack: Vec<(usize, usize, SccSubset)> = {
            let position: usize = positions[&entry.idx.0];
            let mut seen: SccSubset = SccSubset::new(scc.len());
            seen.insert(position);
            vec![(
                position,
                prefixes.push(PrefixTrie::ROOT, &PathEdge::Wildcard),
                seen,
            )]
        };

        while let Some((position, prefix, seen)) = stack.pop() {
            let state: &NfaState = &self.states[scc[position]];
            assert!(state.transitions.len() > 0);

            let mut reachable: SccSubset = SccSubset::new(scc.len());
            pending.push(position);
            while let Some(from) = pending.pop() {
                for &next in successors[from].iter() {
                    if !seen.contains(next) && reachable.insert(next) {
                        pending.push(next);
                    }
                }
            }
            if !continued.insert((position, prefix, reachable)) {
                continue;
            }

            match &state.transitions {
                Transitions::Interval(transitions) => {
                    // For search, the 2nd NFA (and consequently the intersection) only ever has 1
                    // interval for symbol transitions; either a literal character or a wildcard.
                    assert_eq!(transitions.len(), 1);

                    // Because `transitions.len() == 1`, this for-loop is unnecessary/could be
                    // simplified, but it's written out regardless since the core idea doesn't need
                    // to rely on the fact above (and it mirrors the other cases below).
                    for (interval, &target) in transitions.iter() {
                        assert_eq!(tarjan.vertices[target.0].scc, entry_scc);

                        let next: usize = positions[&target.0];
                        let mut seen: SccSubset = seen.clone();
                        let inserted: bool = seen.insert(next);
                        assert!(inserted);

                        let edge: PathEdge = if interval.start() == interval.end() {
                            let ch: char = char::try_from(interval.start()).unwrap();
                            PathEdge::Literal(ch)
                        } else {
                            PathEdge::Wildcard
                        };
                        stack.push((next, prefixes.push(prefix, &edge), seen));
                    }
                },
                Transitions::Spontaneous(transitions) => {
                    for &target in transitions.iter() {
                        assert!(tarjan.vertices[target.0].scc >= entry_scc);

                        if tarjan.vertices[target.0].scc != entry_scc {
                            finished.push((prefixes.path(prefix), target));
                            continue;
                        }

                        let next: usize = positions[&target.0];
                        let mut seen: SccSubset = seen.clone();
                        if !seen.insert(next) {
                            continue;
                        }

                        stack.push((next, prefix, seen));
                    }
                },
                Transitions::Tagged {
                    tag,
                    positive,
                    target,
                } => {
                    assert_eq!(tarjan.vertices[target.0].scc, entry_scc);

                    let next: usize = positions[&target.0];
                    let mut seen: SccSubset = seen;
                    if !seen.insert(next) {
                        continue;
                    }

                    let capture_ref: CaptureRef = CaptureRef {
                        rule_idx: tag.rule_idx,
                        capture_id: tag.capture_id,
                    };
                    let prefix: usize = if *positive
                        && let Some((_, fully_qualified_name)) = spec
                            .resolve_capture(capture_ref)
                            .filter(|(info, _)| info.is_leaf())
                    {
                        let edge: PathEdge = PathEdge::Capture {
                            capture: ResolvedCapture {
                                capture: capture_ref,
                                fully_qualified_name,
                            },
                            is_open: !tag.is_close,
                        };
                        prefixes.push(prefix, &edge)
                    } else {
                        prefix
                    };
                    stack.push((next, prefix, seen));
                },
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::parsing_spec::ParsingSpec;
    use crate::parsing_spec::ParsingSpecBuilder;
    use crate::regex::Regex;

    #[test]
    fn nfa_decomp() {
        let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
        builder
            .add_rule("rule", r"(?<user>\w+)@((?<parts>\w+)\.)+(?<tld>\w+)")
            .unwrap();
        let spec: ParsingSpec = builder.build();

        let rule: &crate::parsing_spec::RootRule = &spec.rules[0];
        let nfa: Tnfa = Tnfa::for_single_rule(rule.idx, &rule.regex.regex, &[]);
        let search: Tnfa = nfa_for("abc@.*mail.*example.*");

        let paths = nfa
            .intersect::<true>(&search)
            .expect("the test query intersects the rule")
            .compute_paths(&spec);
        let mut paths = paths.iter().map(ToString::to_string).collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        println!("===");
        for path in paths.iter() {
            println!("- {path}");
        }
        println!("=== {} paths", paths.len());
    }

    fn nfa_for(pattern: &str) -> Tnfa {
        let regex: Regex = Regex::from_pattern(pattern).unwrap();
        Tnfa::for_regex(&regex)
    }
}
