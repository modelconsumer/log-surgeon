//! Walk the product of a rule TNFA and a deterministic matcher for one pinned literal. If the rule
//! accepts but the matcher does not, we have a counterexample. Unlike a query NFA, the matcher has
//! just one state after reading a value, so no other matcher path could accept that same value.

use rustc_hash::FxHashSet;

use crate::nfa::NfaIdx;
use crate::nfa::Tnfa;
use crate::nfa::Transitions;
use crate::search::decompose::Pinned;

// Bound matcher construction separately from the walk. Count *attempted* product edges, not just
// visited pairs: an interval may fan out into many symbols, even when they all lead to the same
// pair. Also charge each KMP fallback, since branching paths need not amortize their cost.
pub(super) const MAX_PIECE_BYTES: usize = 4_096;

pub(super) fn prove(rules: &[Tnfa], piece: &str, pinned: Pinned) -> bool {
    if rules.is_empty() {
        return false;
    }
    if piece.is_empty() && !pinned.exact() {
        return true;
    }
    let matcher: Matcher = Matcher::new(piece, pinned);
    let mut work: usize = MAX_WORK;
    rules
        .iter()
        .all(|rule| matcher.check(rule, &mut work).is_some())
}

const MAX_WORK: usize = 65_536;
const MISMATCH: usize = usize::MAX;

/// State `k` means the longest prefix of `piece` matching a suffix of the input has length `k`.
/// With a pinned start only the entire input qualifies; a mismatch is then permanent. With a free
/// end a complete match is permanent, so the walk can stop exploring that branch.
struct Matcher {
    piece: Vec<u32>,
    pinned: Pinned,
    /// Length of the longest proper border of each nonempty prefix, indexed by its last character.
    failure: Vec<usize>,
    /// Sorted for finding just the distinct literal symbols on a TNFA interval.
    alphabet: Vec<u32>,
}

impl Matcher {
    fn new(piece: &str, pinned: Pinned) -> Self {
        let piece: Vec<u32> = Vec::from_iter(piece.chars().map(u32::from));
        let mut failure: Vec<usize> = Vec::new();
        if !pinned.start {
            failure.resize(piece.len(), 0);
            for i in 1..piece.len() {
                let mut k: usize = failure[i - 1];
                while k > 0 && piece[k] != piece[i] {
                    k = failure[k - 1];
                }
                failure[i] = k + usize::from(piece[k] == piece[i]);
            }
        }
        let mut alphabet: Vec<u32> = piece.clone();
        alphabet.sort_unstable();
        alphabet.dedup();
        Self {
            piece,
            pinned,
            failure,
            alphabet,
        }
    }

    fn advance(&self, mut k: usize, symbol: u32, work: &mut usize) -> Option<usize> {
        loop {
            if self.piece.get(k) == Some(&symbol) {
                return Some(k + 1);
            }
            if self.pinned.start {
                return Some(MISMATCH);
            }
            if k == 0 {
                return Some(0);
            }
            // Also applies after a full suffix match: a later, overlapping match may be needed.
            *work = work.checked_sub(1)?;
            k = self.failure[k - 1];
        }
    }

    /// `None` means either a counterexample or exhaustion of the budget shared by all rule rows.
    fn check(&self, rule: &Tnfa, work: &mut usize) -> Option<()> {
        *work = work.checked_sub(1)?;
        let mut pending: Vec<(NfaIdx, usize)> = vec![(NfaIdx::BEGIN, 0)];
        let mut seen: FxHashSet<(NfaIdx, usize)> = FxHashSet::default();
        while let Some((idx, k)) = pending.pop() {
            if k == self.piece.len() && !self.pinned.end {
                continue;
            }
            if rule[idx].is_accepting() && k != self.piece.len() {
                return None;
            }
            if !seen.insert((idx, k)) {
                continue;
            }
            match &rule[idx].transitions {
                Transitions::Tagged { target, .. } => {
                    *work = work.checked_sub(1)?;
                    pending.push((*target, k));
                },
                Transitions::Spontaneous(targets) => {
                    *work = work.checked_sub(targets.len())?;
                    pending.extend(targets.iter().map(|&target| (target, k)));
                },
                Transitions::Interval(edges) => {
                    for (interval, &target) in edges.iter() {
                        *work = work.checked_sub(1)?;
                        let low: u32 = interval.start();
                        let high: u32 = interval.end();
                        if low == high || k == MISMATCH {
                            pending.push((target, self.advance(k, low, work)?));
                            continue;
                        }

                        let start: usize = self.alphabet.partition_point(|&c| c < low);
                        let end: usize = self.alphabet.partition_point(|&c| c <= high);
                        let symbols: &[u32] = &self.alphabet[start..end];
                        *work = work.checked_sub(symbols.len())?;
                        for &symbol in symbols {
                            pending.push((target, self.advance(k, symbol, work)?));
                        }
                        // All other symbols have the same effect. Counting non-scalars in a
                        // complemented range can only add counterexamples. Compare against width
                        // minus one because `high` may be u32::MAX.
                        if high - low >= symbols.len() as u32 {
                            pending.push((target, if self.pinned.start { MISMATCH } else { 0 }));
                        }
                    }
                },
            }
        }
        Some(())
    }
}
