use super::*;
use crate::parsing_spec::ParsingSpecBuilder;
use crate::search::SymbolicChar;

const CONTAINS: Pinned = Pinned {
    start: false,
    end: false,
};
const PREFIX: Pinned = Pinned {
    start: true,
    end: false,
};
const SUFFIX: Pinned = Pinned {
    start: false,
    end: true,
};
const EXACT: Pinned = Pinned {
    start: true,
    end: true,
};

fn spec_with_rules(rules: &[(&str, &str)]) -> ParsingSpec {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    for &(name, pattern) in rules.iter() {
        builder.add_rule(name, pattern).unwrap();
    }
    builder.build()
}

fn test_spec() -> ParsingSpec {
    spec_with_rules(&[
        ("digits", "[0-9]+"),
        ("word", "[a-z]+"),
        ("level", "INFO|WARN|ERROR"),
        ("path", r"/[a-z]+"),
    ])
}

/// The split points at which the rule can supply a leading part of the run: `k` such that the rule
/// can *end* with `run[..k]`, with the end pinned.
fn suffix_splits(cache: &RunFitCache, spec: &ParsingSpec, name: &str, run: &str) -> Vec<usize> {
    let characters: Vec<char> = run.chars().collect::<Vec<_>>();
    Vec::from_iter((0..=characters.len()).filter(|&k| {
        let piece: String = characters[..k].iter().collect::<String>();
        cache.matches_piece(
            spec,
            name,
            &piece,
            Pinned {
                start: false,
                end: true,
            },
        )
    }))
}

/// The split points at which the rule can supply a trailing part of the run: `k` such that the rule
/// can *begin* with `run[k..]`, with the start pinned.
fn prefix_splits(cache: &RunFitCache, spec: &ParsingSpec, name: &str, run: &str) -> Vec<usize> {
    let characters: Vec<char> = run.chars().collect::<Vec<_>>();
    Vec::from_iter((0..=characters.len()).filter(|&k| {
        let piece: String = characters[k..].iter().collect::<String>();
        cache.matches_piece(
            spec,
            name,
            &piece,
            Pinned {
                start: true,
                end: false,
            },
        )
    }))
}

#[test]
fn whole_run_inside_a_rule() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();
    let unpinned: Pinned = Pinned {
        start: false,
        end: false,
    };

    assert!(
        cache.matches_piece(&spec, "digits", "123", unpinned),
        "a digit run sits inside a digit rule"
    );
    assert!(
        !cache.matches_piece(&spec, "digits", "abc", unpinned),
        "a letter run cannot sit inside a digits-only rule"
    );
}

#[test]
fn empty_contributions_are_always_available() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();

    // Supplying *none* of the run is always possible -- it wraps to the query `*`, which matches
    // any rule -- and is how a rule irrelevant to the run is represented.
    for pinned in [
        Pinned {
            start: false,
            end: false,
        },
        Pinned {
            start: false,
            end: true,
        },
        Pinned {
            start: true,
            end: false,
        },
    ] {
        assert!(
            cache.matches_piece(&spec, "digits", "", pinned),
            "{pinned:?}"
        );
    }
}

#[test]
fn straddle_splits_for_a_partially_matching_run() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();

    // Run `12x`: the digits rule can end with `1` or `12`, but not `12x`, and cannot contain it
    // whole either.
    assert_eq!(vec![0, 1, 2], suffix_splits(&cache, &spec, "digits", "12x"));
    assert!(
        !cache.matches_piece(
            &spec,
            "digits",
            "12x",
            Pinned {
                start: false,
                end: false,
            },
        ),
        "`12x` cannot sit wholly inside `[0-9]+`"
    );

    // Run `x12`: the digits rule can begin with `12` (split at 1) or `2` (split at 2).
    assert_eq!(vec![1, 2, 3], prefix_splits(&cache, &spec, "digits", "x12"));
}

#[test]
fn straddle_is_bounded_by_the_rules_language() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();

    // `level` is a fixed alternation, so only genuine suffixes of a branch qualify: the rule can
    // *end* with a piece of `INFOx` only for the empty piece and `INFO`.
    assert_eq!(vec![0, 4], suffix_splits(&cache, &spec, "level", "INFOx"));
}

#[test]
fn run_with_no_relationship_to_the_rule_matches_nothing() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();

    assert!(
        !cache.matches_piece(
            &spec,
            "level",
            "zzz",
            Pinned {
                start: false,
                end: false,
            },
        ),
        "`zzz` shares nothing with INFO|WARN|ERROR"
    );
}

#[test]
fn special_characters_in_a_run_are_escaped() {
    let spec: ParsingSpec = spec_with_rules(&[("star", r"a\*b"), ("slash", r"a\\b")]);
    let cache: RunFitCache = RunFitCache::new();
    let unpinned: Pinned = Pinned {
        start: false,
        end: false,
    };

    // A literal `*` in the run must not be read as a wildcard.
    assert!(cache.matches_piece(&spec, "star", "a*b", unpinned));

    // A literal backslash likewise.
    assert!(cache.matches_piece(&spec, "slash", r"a\b", unpinned));

    // And a `*` run must not match a rule that has no literal star.
    assert!(!cache.matches_piece(&spec, "slash", "a*b", unpinned));
}

#[test]
fn unknown_rule_matches_nothing() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();

    // Callers must treat this as "cannot conclude", not as a proof of no match.
    assert!(!cache.matches_piece(
        &spec,
        "nonexistent",
        "abc",
        Pinned {
            start: false,
            end: false,
        },
    ));
}

#[test]
fn cache_reuses_computations() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();
    assert!(cache.is_empty());

    let unpinned: Pinned = Pinned {
        start: false,
        end: false,
    };
    assert!(cache.matches_piece(&spec, "digits", "123", unpinned));
    assert_eq!(1, cache.len());

    // A hit does not add an entry. Note the four pinnings are four queries.
    assert!(cache.matches_piece(&spec, "digits", "123", unpinned));
    assert_eq!(1, cache.len());

    // Distinct keys are cached separately.
    let _ = cache.matches_piece(
        &spec,
        "digits",
        "123",
        Pinned {
            start: false,
            end: true,
        },
    );
    let _ = cache.matches_piece(&spec, "word", "123", unpinned);
    assert_eq!(3, cache.len());

    cache.clear();
    assert!(cache.is_empty());
}

#[test]
fn cache_clone_shares_entries() {
    let spec: ParsingSpec = test_spec();
    let cache: RunFitCache = RunFitCache::new();
    let unpinned: Pinned = Pinned {
        start: false,
        end: false,
    };
    assert!(cache.matches_piece(&spec, "digits", "123", unpinned));

    let cloned: RunFitCache = cache.clone();
    assert_eq!(1, cloned.len());
    // The clone holds the same answer rather than recomputing it.
    assert!(cloned.matches_piece(&spec, "digits", "123", unpinned));
}

fn literal(text: &str) -> Vec<SymbolicChar> {
    Vec::from_iter(text.chars().map(|c| match c {
        '*' => SymbolicChar::GlobStar,
        _ => SymbolicChar::Literal(c),
    }))
}

/// The rule's own answer to "can it emit text beside the value?", per side.
#[test]
fn slack_is_what_the_rule_can_emit_beside_the_value() {
    let spec: ParsingSpec = spec_with_rules(&[
        ("level", "INFO|WARN|ERROR"),
        ("digits", "[0-9]+"),
        ("hex", "0x[0-9a-f]+"),
        ("alt", "a|ba"),
    ]);
    let cache: RunFitCache = RunFitCache::new();

    // An alternation of whole words has no slack around one of them.
    assert!(!cache.has_slack(&spec, "level", &literal("INFO"), Side::Before));
    assert!(!cache.has_slack(&spec, "level", &literal("INFO"), Side::After));
    // Nor between pieces of one word, e.g. `IN*O`: no level is `?IN*O` or `IN*O?`.
    assert!(!cache.has_slack(&spec, "level", &literal("IN*O"), Side::Before));
    assert!(!cache.has_slack(&spec, "level", &literal("IN*O"), Side::After));

    // A repetition has slack on both sides.
    assert!(cache.has_slack(&spec, "digits", &literal("12"), Side::Before));
    assert!(cache.has_slack(&spec, "digits", &literal("12"), Side::After));

    // A fixed prefix removes slack on one side only.
    assert!(!cache.has_slack(&spec, "hex", &literal("0xff"), Side::Before));
    assert!(cache.has_slack(&spec, "hex", &literal("0xff"), Side::After));

    // The case a glob query cannot decide: `a*` is satisfiable (by `a`), yet `ba` is a match with
    // text before `a`, so the leading `*` of `*a` is used.
    assert!(cache.has_slack(&spec, "alt", &literal("a"), Side::Before));
    assert!(!cache.has_slack(&spec, "alt", &literal("a"), Side::After));

    // An unknown rule keeps its padding.
    assert!(cache.has_slack(&spec, "missing", &literal("a"), Side::Before));
}

#[test]
fn guarantees_agree_with_every_value_of_finite_rules() {
    let spec: ParsingSpec = spec_with_rules(&[
        ("mixed", "a[ab]a"),
        ("mixed", "aaaba|ababa"),
        ("fixed", "ababa"),
        ("wide", "[a-c]b"),
        ("bounded", "a{1,3}b"),
    ]);
    let cache: RunFitCache = RunFitCache::new();
    let languages: [(&str, &[&str]); 4] = [
        ("mixed", &["aaa", "aba", "aaaba", "ababa"]),
        ("fixed", &["ababa"]),
        ("wide", &["ab", "bb", "cb"]),
        ("bounded", &["ab", "aab", "aaab"]),
    ];
    for (name, values) in languages {
        for piece in [
            "", "a", "b", "aa", "ab", "ba", "aba", "aab", "ababa", "ababaa",
        ] {
            for pinned in [CONTAINS, PREFIX, SUFFIX, EXACT] {
                let expected: bool = values.iter().all(|&value| match pinned {
                    CONTAINS => value.contains(piece),
                    PREFIX => value.starts_with(piece),
                    SUFFIX => value.ends_with(piece),
                    EXACT => value == piece,
                });
                assert_eq!(
                    expected,
                    cache.guarantees_piece(&spec, name, piece, pinned),
                    "name={name} piece={piece:?} pinned={pinned:?}",
                );
            }
        }
    }
}

#[test]
fn guarantees_follow_loops_tags_and_overlapping_matches() {
    let spec: ParsingSpec = spec_with_rules(&[
        ("outer", "<(?<inner>[^x]*ababa)>"),
        ("outer", "<(?<inner>aba)>"),
        ("repeat", "a+ab.*"),
        ("tail", "aba[ab]*"),
        ("choice", "a[a-b]b"),
        ("other", "a[a-c]b"),
        ("escaped", "\u{E9}\\\\\\*\u{1F980}"),
    ]);
    let cache: RunFitCache = RunFitCache::new();
    assert!(cache.guarantees_piece(&spec, "outer", "aba>", SUFFIX));
    assert!(cache.guarantees_piece(&spec, "outer.inner", "aba", SUFFIX));
    assert!(!cache.guarantees_piece(&spec, "outer.inner", "ababa", SUFFIX));
    assert!(cache.guarantees_piece(&spec, "repeat", "aab", CONTAINS));
    assert!(!cache.guarantees_piece(&spec, "repeat", "aab", PREFIX));
    assert!(cache.guarantees_piece(&spec, "tail", "aba", PREFIX));
    assert!(!cache.guarantees_piece(&spec, "tail", "aba", SUFFIX));
    // Either choice of the middle character gives an occurrence, at different positions. A third
    // character outside the literal alphabet breaks that guarantee.
    assert!(cache.guarantees_piece(&spec, "choice", "ab", CONTAINS));
    assert!(!cache.guarantees_piece(&spec, "other", "ab", CONTAINS));
    assert!(cache.guarantees_piece(&spec, "escaped", "\u{E9}\\*\u{1F980}", EXACT));
    assert!(!cache.guarantees_piece(&spec, "escaped", "\u{E9}*\u{1F980}", EXACT));
}

#[test]
fn empty_guarantees_distinguish_nullable_from_empty_only() {
    let spec: ParsingSpec = spec_with_rules(&[("outer", "<(?<inner>a*)>")]);
    let cache: RunFitCache = RunFitCache::new();
    for pinned in [CONTAINS, PREFIX, SUFFIX, EXACT] {
        assert!(guarantee::prove(&[Tnfa::epsilon()], "", pinned));
        assert!(!cache.guarantees_piece(&spec, "missing", "", pinned));
        assert!(!cache.guarantees_piece(&spec, "outer.inner", "a", pinned));
        assert_eq!(
            !pinned.exact(),
            cache.guarantees_piece(&spec, "outer.inner", "", pinned),
        );
    }
}

#[test]
fn guarantee_budget_bounds_work_even_when_few_pairs_are_reachable() {
    // Each wildcard interval branches on the whole literal alphabet. Most of the resulting pairs
    // coincide, but the walk should still give up rather than promise the mandatory suffix.
    let suffix: String = String::from_iter((0..512).map(|i| char::from_u32(i).unwrap()));
    let mut items: Vec<Regex> = vec![Regex::AnyChar; 16];
    items.extend(suffix.chars().map(Regex::Literal));
    let rule: Tnfa = Tnfa::for_regex(&Regex::Sequence(items));
    assert!(!guarantee::prove(
        std::slice::from_ref(&rule),
        &suffix,
        SUFFIX
    ));
    assert!(guarantee::prove(&[rule], "\u{1FF}", SUFFIX));

    let cache: RunFitCache = RunFitCache::new();
    let oversized: String = "x".repeat(guarantee::MAX_PIECE_BYTES + 1);
    assert!(!cache.guarantees_piece(&test_spec(), "word", &oversized, EXACT));
    assert!(cache.is_empty());
}

#[test]
fn guarantees_and_possible_matches_are_cached_separately() {
    let spec: ParsingSpec = spec_with_rules(&[("var", "a|ab"), ("fixed", "a")]);
    let cache: RunFitCache = RunFitCache::new();
    assert!(!cache.guarantees_piece(&spec, "var", "a", EXACT));
    assert!(!cache.is_empty());
    assert!(cache.matches_piece(&spec, "var", "a", EXACT));
    assert!(!cache.guarantees_piece(&spec, "var", "a", EXACT));
    assert!(cache.guarantees_piece(&spec, "var", "a", PREFIX));
    assert!(cache.guarantees_piece(&spec, "fixed", "a", EXACT));
    assert_eq!(4, cache.len());
    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(0, cache.len());
}

fn engine_matches(spec: &ParsingSpec, name: &str, query: &str) -> bool {
    SearchString::parse(query)
        .map(|parsed| !parsed.search_by_name(spec, name).is_empty())
        .unwrap_or(false)
}

#[test]
fn queries_and_pieces_agree_with_the_engine() {
    let spec: ParsingSpec = spec_with_rules(&[
        ("digits", "[0-9]+"),
        ("word", "[a-z]+"),
        ("level", "INFO|WARN|ERROR"),
        ("star", r"a\*b"),
        ("slash", r"a\\b"),
        ("num", "[0-9]+"),
        ("num", "0x[0-9a-f]+"),
        ("blockID", r"blk_(?<num>[0-9]+)"),
    ]);
    let cache: RunFitCache = RunFitCache::new();
    let names: [&str; 9] = [
        "digits", "word", "level", "star", "slash", "num", "blockID", "blockID.num", "missing",
    ];
    let queries: [&str; 13] = [
        "", "*", "123", "*123*", "12*", "*12", "INFO", "IN*O", "a*b", r"a\*b", "0xff", "*a*a*",
        r"\",
    ];

    for name in names {
        for query in queries {
            assert_eq!(
                engine_matches(&spec, name, query),
                cache.matches_query(&spec, name, query),
                "name={name:?} query={query:?}",
            );
        }
    }

    let pieces: [&str; 6] = ["", "123", "INFO", "a*b", r"a\b", "\u{e9}"];
    let pinnings: [Pinned; 4] = [
        Pinned {
            start: false,
            end: false,
        },
        Pinned {
            start: true,
            end: false,
        },
        Pinned {
            start: false,
            end: true,
        },
        Pinned {
            start: true,
            end: true,
        },
    ];
    for name in names {
        for piece in pieces {
            for pinned in pinnings {
                let query: String = pinned.wrap(piece);
                assert_eq!(
                    engine_matches(&spec, name, &query),
                    cache.matches_piece(&spec, name, piece, pinned),
                    "name={name:?} piece={piece:?} pinned={pinned:?}",
                );
            }
        }
    }
}
