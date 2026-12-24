use super::*;
use crate::parsing_spec::ParsingSpecBuilder;

/// An empty shape has no parts to truncate. The fallback path must start from the empty-string
/// automaton, not subtract one from an empty part list.
#[test]
fn truncated_automaton_of_empty_shape_is_epsilon() {
    let spec: ParsingSpec = ParsingSpecBuilder::new().build();
    let model: ShapeModel = ShapeModel::new(&spec, "");
    let shape: SearchString = SearchString::parse("*").unwrap();
    let query: Query<'_> = Query::new(&shape);

    let truncated: TruncatedShape = shape.truncated_automata(&spec, &model, &query, &None);
    assert_eq!(truncated.automata.states.len(), 1);
    assert!(truncated.automata.states[0].is_accepting());
    assert_eq!(truncated.dropped, Tail::Empty);
}

#[test]
fn placement_caps_do_not_hide_whole_table_matches() {
    let mut builder = ParsingSpecBuilder::new();
    builder.add_rule("x", "[ab]+").unwrap();
    builder.add_rule("fixed", "ab+").unwrap();
    let spec = builder.build();
    // Hit both the placement count cap and the unpinned split cap. A failed proof on either
    // large shape could send the engine into its path timeout.
    for (shape, text) in [
        (format!("{}abab", "%x% ".repeat(2050)), "*a*b*ab"),
        (format!("{}%fixed%", "%x% ".repeat(2050)), "*ab*"),
        (String::from("%x%%x%%x% abababababab"), "*abababababab*"),
    ] {
        let parsed = SearchString::parse(text).unwrap();
        let query = Query::new(&parsed);
        let fits = RunFitCache::new();
        let model = spec.shape_models().get(&spec, &shape);
        assert!(PlacementTable::compute(&spec, &model, &query, &fits).is_none());
        assert!(decompose::placement::guaranteed_match(
            &spec, &model, &query, &fits
        ));
        let result = parsed.search_by_log_shapes(&spec, &[&shape]);
        assert_eq!(1, result[0].len());
        let leaves = &result[0][0].leaf_queries;
        assert_eq!(1, leaves.len());
        assert!(leaves[0].is_static_text());
        assert_eq!("*", leaves[0].string_value);
    }
}

#[test]
fn search_email() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder
        .add_rule("email", r"(?<user>\w+)@((?<parts>\w+)\.)+(?<tld>\w+)")
        .unwrap();

    let spec: ParsingSpec = builder.build();

    {
        let interpretations: Vec<Interpretation> =
            do_search_by_name(&spec, "*a*@*mail*example*", "email");
        println!("===");

        for i in interpretations.iter() {
            println!("- {i:?}");
        }
    }
}

#[test]
fn search_block_id() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder
        .add_rule("block_id", r"blk_(?<blockNum>[0-9]+)_(?<genStamp>[0-9]+)")
        .unwrap();

    let spec: ParsingSpec = builder.build();

    {
        let interpretations: Vec<Interpretation> =
            do_search_by_name(&spec, "*blk*_566*", "block_id");
        println!("===");

        for i in interpretations.iter() {
            println!("- {i:?}");
        }

        assert_eq!(interpretations.len(), 2);
        assert_eq!(interpretations[0].leaf_queries[0].string_value, "blk_");
        assert_eq!(interpretations[0].leaf_queries[1].string_value, "566*");
        assert_eq!(
            &*interpretations[0].leaf_queries[1].fully_qualified_name,
            "block_id.blockNum"
        );
        assert_eq!(interpretations[0].leaf_queries[2].string_value, "*");
        assert_eq!(interpretations[0].leaf_queries[3].string_value, "*");
        assert_eq!(
            &*interpretations[0].leaf_queries[3].fully_qualified_name,
            "block_id.genStamp"
        );

        assert_eq!(interpretations[1].leaf_queries[0].string_value, "blk*");
        assert_eq!(interpretations[1].leaf_queries[1].string_value, "*");
        assert_eq!(
            &*interpretations[1].leaf_queries[1].fully_qualified_name,
            "block_id.blockNum"
        );
        assert_eq!(interpretations[1].leaf_queries[2].string_value, "_");
        assert_eq!(interpretations[1].leaf_queries[3].string_value, "566*");
        assert_eq!(
            &*interpretations[1].leaf_queries[3].fully_qualified_name,
            "block_id.genStamp"
        );
    }
}

#[test]
fn search_nested_name_without_leaf_capture() {
    let spec: ParsingSpec = spec! {
        r#"
		foo: "_(?<bar>[a-z]+|(?<baz>[0-9]+))_"
		"#
    };

    {
        let interpretations: Vec<Interpretation> = do_search_by_name(&spec, "_a*b_", "foo");
        println!("===");

        for i in interpretations.iter() {
            println!("- {i:?}");
        }

        assert_eq!(interpretations.len(), 1);
        assert_eq!(interpretations[0].leaf_queries[0].string_value, "_a*b_");
        assert_eq!(
            &*interpretations[0].leaf_queries[0].fully_qualified_name,
            "foo"
        );
    }

    {
        let interpretations: Vec<Interpretation> = do_search_by_name(&spec, "a*b", "foo.bar");
        println!("===");

        for i in interpretations.iter() {
            println!("- {i:?}");
        }

        assert_eq!(interpretations.len(), 2);
        assert_eq!(interpretations[0].leaf_queries[0].string_value, "*a*b*");
        assert_eq!(
            &*interpretations[0].leaf_queries[0].fully_qualified_name,
            ""
        );
        assert_eq!(interpretations[1].leaf_queries[0].string_value, "*a*b*");
        assert_eq!(
            &*interpretations[1].leaf_queries[0].fully_qualified_name,
            "foo"
        );
    }

    {
        let interpretations: Vec<Interpretation> = do_search_by_name(&spec, "0*1", "foo.bar.baz");
        println!("===");

        for i in interpretations.iter() {
            println!("- {i:?}");
        }

        assert_eq!(interpretations.len(), 1);
        assert_eq!(interpretations[0].leaf_queries[0].string_value, "0*1");
        assert_eq!(
            &*interpretations[0].leaf_queries[0].fully_qualified_name,
            "foo.bar.baz"
        );
    }
}

#[test]
fn test_covers() {
    let a: LeafQuery =
        LeafQuery::new_static_text(vec![SymbolicChar::Literal('a'), SymbolicChar::GlobStar]);
    let b: LeafQuery = LeafQuery::new_static_text(vec![SymbolicChar::Literal('a')]);
    let c: LeafQuery =
        LeafQuery::new_static_text(vec![SymbolicChar::GlobStar, SymbolicChar::Literal('a')]);
    let d: LeafQuery = LeafQuery::new_static_text(vec![SymbolicChar::Literal('a')]);
    let e: LeafQuery = LeafQuery::new_static_text(vec![SymbolicChar::GlobStar]);
    let f: LeafQuery = LeafQuery::new_static_text(vec![
        SymbolicChar::GlobStar,
        SymbolicChar::Literal('a'),
        SymbolicChar::GlobStar,
    ]);

    assert!(a.covers(&b));
    assert!(!b.covers(&a));

    assert!(c.covers(&d));
    assert!(!d.covers(&e));

    assert!(!a.covers(&c));
    assert!(!c.covers(&a));

    assert!(a.covers(&a));
    assert!(b.covers(&b));
    assert!(c.covers(&c));
    assert!(d.covers(&d));
    assert!(e.covers(&e));

    assert!(e.covers(&a));
    assert!(e.covers(&b));
    assert!(e.covers(&c));
    assert!(e.covers(&d));
    assert!(e.covers(&f));
}

/// Whether the glob `pattern` matches the whole of `text`.
fn glob_matches(pattern: &[SymbolicChar], text: &[char]) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some(SymbolicChar::GlobStar) => {
            (0..=text.len()).any(|skip| glob_matches(&pattern[1..], &text[skip..]))
        },
        Some(&SymbolicChar::Literal(expected)) => {
            !text.is_empty() && (text[0] == expected) && glob_matches(&pattern[1..], &text[1..])
        },
    }
}

/// Every value up to `length` symbols over `alphabet` and `*`, including ones with adjacent
/// wildcards.
fn all_values(alphabet: &[char], length: usize) -> Vec<Vec<SymbolicChar>> {
    let mut found: Vec<Vec<SymbolicChar>> = vec![Vec::new()];
    let mut frontier: Vec<Vec<SymbolicChar>> = vec![Vec::new()];

    for _ in 0..length {
        let mut next: Vec<Vec<SymbolicChar>> = Vec::new();
        for value in frontier.iter() {
            next.push([value.as_slice(), &[SymbolicChar::GlobStar]].concat());
            for &character in alphabet.iter() {
                next.push([value.as_slice(), &[SymbolicChar::Literal(character)]].concat());
            }
        }
        found.extend(next.iter().cloned());
        frontier = next;
    }

    found
}

/// `covers` is exactly glob containment: it holds iff every word matching the specific value
/// matches the general one.
///
/// Values are over `{a, b}` and words over `{a, b, c}`, so `c` serves as the fresh symbol: a failed
/// containment always has a counterexample of at most the specific value's length (each of its `*`
/// replaced by `c`), which the word bound exceeds.
#[test]
fn covers_is_exactly_glob_containment() {
    let values: Vec<Vec<SymbolicChar>> = all_values(&['a', 'b'], 4);

    let mut words: Vec<Vec<char>> = vec![Vec::new()];
    let mut frontier: Vec<Vec<char>> = vec![Vec::new()];
    for _ in 0..5 {
        let mut next: Vec<Vec<char>> = Vec::new();
        for word in frontier.iter() {
            for character in ['a', 'b', 'c'] {
                next.push([word.as_slice(), &[character]].concat());
            }
        }
        words.extend(next.iter().cloned());
        frontier = next;
    }

    let languages: Vec<Vec<bool>> = Vec::from_iter(
        values
            .iter()
            .map(|value| Vec::from_iter(words.iter().map(|word| glob_matches(value, word)))),
    );

    let render = |value: &[SymbolicChar]| String::from_iter(value.iter().map(ToString::to_string));
    let mut covering: usize = 0;
    for (general, general_language) in values.iter().zip(languages.iter()) {
        for (specific, specific_language) in values.iter().zip(languages.iter()) {
            let contained: bool = std::iter::zip(specific_language, general_language)
                .all(|(&in_specific, &in_general)| !in_specific || in_general);
            let covers: bool = LeafQuery::new_static_text(general.clone())
                .covers(&LeafQuery::new_static_text(specific.clone()));
            assert_eq!(
                contained,
                covers,
                "{:?} against {:?}",
                render(general),
                render(specific),
            );
            covering += usize::from(covers);
        }
    }
    assert!(0 < covering, "expected some pair to be covered");
}

/// Containments a segment-by-segment comparison would miss.
#[test]
fn covers_sees_through_misaligned_wildcards() {
    let value = |text: &str| {
        LeafQuery::new_static_text(Vec::from_iter(text.chars().map(|character| {
            if '*' == character {
                SymbolicChar::GlobStar
            } else {
                SymbolicChar::Literal(character)
            }
        })))
    };
    assert!(value("aa*").covers(&value("aaa*")));
    assert!(value("*a*").covers(&value("b*ab")));
    assert!(value("a*").covers(&value("a**")));
    assert!(value("a**").covers(&value("a*")));
    assert!(!value("aa*").covers(&value("a*a")));
    assert!(!value("").covers(&value("*")));
    assert!(value("*").covers(&value("")));
}

/// `covers` is reflexive and transitive, which is what makes `dedup_covered_interpretations` reach
/// a fixpoint.
#[test]
fn covers_is_a_partial_order() {
    let values: Vec<LeafQuery> = Vec::from_iter(
        all_values(&['a', 'b'], 3)
            .into_iter()
            .map(LeafQuery::new_static_text),
    );

    for value in values.iter() {
        assert!(
            value.covers(value),
            "not reflexive: {:?}",
            value.string_value
        );
    }

    for general in values.iter() {
        for middle in values.iter().filter(|middle| general.covers(middle)) {
            for specific in values.iter().filter(|specific| middle.covers(specific)) {
                assert!(
                    general.covers(specific),
                    "not transitive: {:?} > {:?} > {:?}",
                    general.string_value,
                    middle.string_value,
                    specific.string_value,
                );
            }
        }
    }
}

/// `dedup_covered_interpretations` keeps exactly the interpretations no other one covers, however
/// it buckets them. Checked against comparing every pair, on interpretations whose literals differ
/// in total (bucketed by names only) and ones that all carry the same literals (bucketed by
/// literals too, as the engine's paths are).
#[test]
fn dedup_covered_matches_comparing_every_pair() {
    let mut state: u64 = 0x243F6A8885A308D3;
    let mut next = move |bound: usize| -> usize {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % u64::try_from(bound).unwrap()).unwrap()
    };

    // Values in canonical form (no adjacent wildcards), so equal languages are equal values and
    // the uncovered interpretations are a unique set.
    let values: Vec<Vec<SymbolicChar>> =
        Vec::from_iter(all_values(&['a', 'b'], 3).into_iter().filter(|value| {
            !value
                .windows(2)
                .any(|pair| pair.iter().all(SymbolicChar::is_wildcard))
        }));
    let names: [&str; 3] = ["", "x", "y"];
    let leaf = |name: &str, value: Vec<SymbolicChar>| -> LeafQuery {
        if name.is_empty() {
            LeafQuery::new_static_text(value)
        } else {
            LeafQuery::new_rule(Arc::from(name), value)
        }
    };

    for round in 0..400 {
        let mut interpretations: Vec<Interpretation> = Vec::new();
        for _ in 0..(1 + next(40)) {
            let leaf_queries: Vec<LeafQuery> = if round % 2 == 0 {
                Vec::from_iter(
                    (0..(1 + next(2)))
                        .map(|_| leaf(names[next(3)], values[next(values.len())].clone())),
                )
            } else {
                // The literals `abab`, split in two at a random point, with wildcards sprinkled in.
                let split: usize = next(5);
                let mut halves: [Vec<SymbolicChar>; 2] = [Vec::new(), Vec::new()];
                for (index, character) in "abab".chars().enumerate() {
                    let half: &mut Vec<SymbolicChar> = &mut halves[usize::from(index >= split)];
                    if next(3) == 0 && half.last().is_none_or(|last| !last.is_wildcard()) {
                        half.push(SymbolicChar::GlobStar);
                    }
                    half.push(SymbolicChar::Literal(character));
                }
                for half in halves.iter_mut() {
                    if next(3) == 0 && half.last().is_none_or(|last| !last.is_wildcard()) {
                        half.push(SymbolicChar::GlobStar);
                    }
                }
                let [first, second] = halves;
                vec![leaf(names[1 + next(2)], first), leaf("", second)]
            };
            interpretations.push(Interpretation { leaf_queries });
        }

        let mut expected: Vec<Interpretation> = Vec::from_iter(
            interpretations
                .iter()
                .filter(|candidate| {
                    !interpretations
                        .iter()
                        .any(|other| (other != *candidate) && other.covers(candidate))
                })
                .cloned(),
        );
        expected.sort();
        expected.dedup();

        let before: String = format!("{interpretations:?}");
        Interpretation::dedup_covered_interpretations(&mut interpretations);
        assert_eq!(interpretations, expected, "from {before}");
    }
}

#[test]
fn full_log_search() {
    let mut builder: ParsingSpecBuilder = ParsingSpecBuilder::new();
    builder
        .add_rule("email", r"(?<user>\w+)@((?<parts>\w+)\.)+(?<tld>\w+)")
        .unwrap();

    let spec: ParsingSpec = builder.build();

    let interpretations: Vec<Interpretation> =
        do_full_search(&spec, "a@com*", "hello a@com.example");

    println!("=== Interpretations");
    for interpretation in interpretations.iter() {
        println!("- {interpretation:?}");
    }
}

#[test]
fn kv_ip_pattern() {
    let spec: ParsingSpec = spec! {
        r#"
		kv: "(?<key>[\w_./\\-]+)([:=]|: )(?<ip_value>/?\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}(:\d{1,5})?)"
		"#
    };

    let interpretations: Vec<Interpretation> = do_full_search(
        &spec,
        "*172.31.17.135*",
        "hello %kv.key%: %kv.ip_value% world",
    );

    println!("=== Interpretations");
    for interpretation in interpretations.iter() {
        println!("- {interpretation:?}");
    }

    // assert_eq!(interpretations.len(), 2);
}

fn do_full_search(spec: &ParsingSpec, query: &str, shape: &str) -> Vec<Interpretation> {
    let query: SearchString = SearchString::parse(query).unwrap();

    let mut interpretations: Vec<Vec<Interpretation>> = query.search_by_log_shapes(&spec, &[shape]);

    interpretations.pop().unwrap()
}

fn do_search_by_name(spec: &ParsingSpec, query: &str, name: &str) -> Vec<Interpretation> {
    let query: SearchString = SearchString::parse(query).unwrap();

    let interpretations: Vec<Interpretation> = query.search_by_name(&spec, name);

    interpretations
}

/// The engine enumerates one path per interpretation, and a shape's static text is one state per
/// character, so enumeration must stay linear in the length of a path.
#[test]
fn engine_handles_long_static_text() {
    let spec: ParsingSpec = spec! {
        r#"
        digits: "[0-9]+"
        "#
    };

    let text: String = "ab".repeat(16000);
    let query: SearchString = SearchString::parse(&format!("{text}*")).unwrap();
    let interpretations: Vec<Interpretation> =
        query.interpretations_for_log_shape_via_engine(&spec, &format!("{text}%digits%"));

    // The trailing `*` stands for the unconstrained `%digits%` after the static text.
    assert_eq!(interpretations.len(), 1);
    assert_eq!(interpretations[0].leaf_queries.len(), 1);
    assert!(interpretations[0].leaf_queries[0].is_static_text());
    assert_eq!(
        interpretations[0].leaf_queries[0].string_value,
        format!("{text}*")
    );
}

/// A loop can have exponentially many routes through it that all read the same: `2^18` here, one
/// per choice of `a` or `b` at each step, each of them just `*`. Only distinct results may cost
/// anything, so the routes must not each be walked.
///
/// Walking them all takes about 30 s here (and 4x the time and memory per 2 more steps, which is
/// why this is not a larger loop: that would exhaust memory rather than fail). Not walking them
/// takes milliseconds, so the bound has room for a slow machine.
#[test]
fn engine_does_not_walk_every_route_through_a_loop() {
    let spec: ParsingSpec = spec! {
        r#"
        r: "((a|b){18})+"
        "#
    };

    now!(t0);
    for query in ["*", "*a*", "*a*b*"] {
        let interpretations: Vec<Interpretation> = do_search_by_name(&spec, query, "r");
        assert_eq!(interpretations.len(), 1, "query {query:?}");
        assert_eq!(interpretations[0].leaf_queries.len(), 1);
        assert_eq!(interpretations[0].leaf_queries[0].string_value, query);
        assert_eq!(
            &*interpretations[0].leaf_queries[0].fully_qualified_name,
            "r"
        );
    }
    now!(t1);
    assert!(
        millis!(t0, t1) < 5000,
        "took {} ms: every route through the loop is being walked",
        millis!(t0, t1)
    );
}

/// Routes through a loop that differ in the captures they pass are different results, and all of
/// them are reported: one or two iterations of the loop, each with 2 x 2 choices of capture.
#[test]
fn engine_keeps_routes_through_a_loop_that_differ_in_captures() {
    let spec: ParsingSpec = spec! {
        r#"
        r: "(((?<x>a)|(?<y>b)){2}c)+"
        "#
    };

    let interpretations: Vec<Interpretation> = do_search_by_name(&spec, "*", "r");
    let names: Vec<String> = Vec::from_iter(interpretations.iter().map(|interpretation| {
        String::from_iter(interpretation.leaf_queries.iter().map(|query| {
            match &*query.fully_qualified_name {
                "r.x" => 'x',
                "r.y" => 'y',
                "" => ' ',
                other => panic!("unexpected name {other:?}"),
            }
        }))
    }));

    let mut expected: Vec<String> = Vec::new();
    let pairs: [&str; 4] = ["xx ", "xy ", "yx ", "yy "];
    for first in pairs {
        expected.push(first.to_owned());
        for second in pairs {
            expected.push(format!("{first}{second}"));
        }
    }
    assert_eq!(names, expected);
}
