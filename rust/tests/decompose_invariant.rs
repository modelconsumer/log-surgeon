use log_surgeon::parsing_spec::ParsingSpec;
use log_surgeon::parsing_spec::ParsingSpecBuilder;
use log_surgeon::search::SearchString;
use log_surgeon::search::decompose::ComposeBudget;
use log_surgeon::search::decompose::Composed;
use log_surgeon::search::decompose::PlacementTable;
use log_surgeon::search::decompose::Query;
use log_surgeon::search::decompose::RunFitCache;
use log_surgeon::search::decompose::ShapeModel;
use log_surgeon::search::decompose::compose;

const LOG_SHAPES: &[&str] = include!("../log_shapes.rs");

/// Literal attribution belongs to the composition. Rendering may discard guaranteed predicates,
/// but must keep the ordinal of every variable that remains.
#[test]
fn composition_preserves_runs_and_rendering_preserves_positions() {
    let spec: String = std::fs::read_to_string("spec3.cached.txt").unwrap();
    let spec: ParsingSpec = ParsingSpecBuilder::from_parsing_spec_definition(&spec)
        .unwrap()
        .build();

    const QUERIES: &[&str] = &[
        "*blk_1073746491_5667*",
        "*INFO*blk*",
        "*blk_-*",
        "*Receiving*",
        "*10.250.*",
        "*NameSystem.allocateBlock*",
        "*terminating*",
        // End-anchored: no trailing wildcard, so the last run must be the last thing in the
        // message.
        "*blk_1073746491_5667",
        "*terminating",
        "*Receiving",
    ];

    let mut checked: usize = 0;
    let mut shapes_with_output: usize = 0;

    for query_text in QUERIES.iter() {
        let query: SearchString = SearchString::parse(query_text).unwrap();
        // The runs and anchoring come from the Query, which is what carries the end-anchoring for a
        // runless query.
        let decomposed: Query<'_> = Query::new(&query);
        let expected = Vec::from_iter(decomposed.runs.iter().map(|r| r.text.clone()));
        let fits: RunFitCache = RunFitCache::new();

        for shape in LOG_SHAPES.iter() {
            let model: ShapeModel = ShapeModel::new(&spec, shape);
            // A cap was exceeded, so the table is incomplete; nothing to check for this shape.
            let Some(table) = PlacementTable::compute(&spec, &model, &decomposed, &fits) else {
                continue;
            };
            let composed: Composed = compose(
                &spec,
                &model,
                &table,
                &decomposed,
                &fits,
                ComposeBudget::default(),
            );
            let Composed::Compositions(compositions) = composed else {
                continue;
            };
            if !compositions.is_empty() {
                shapes_with_output += 1;
            }
            for composition in compositions.iter() {
                let mut parts = Vec::from_iter(
                    composition
                        .captures
                        .iter()
                        .map(|c| (c.part, &c.pieces))
                        .chain(composition.literals.iter().map(|l| (l.part, &l.pieces))),
                );
                parts.sort_by_key(|&(part, _)| part);
                let mut runs = vec![String::new(); expected.len()];
                let mut last_run = 0;
                for (_, pieces) in parts {
                    for piece in pieces {
                        assert!(piece.run >= last_run);
                        runs[piece.run].push_str(&piece.text);
                        last_run = piece.run;
                    }
                }
                assert_eq!(expected, runs, "query {query_text:?} on shape {shape:?}");

                let interpretation =
                    composition.to_interpretation(&spec, &model, &decomposed, &fits);
                let mut names = model.parts.iter().filter_map(|part| part.variable_name());
                for leaf in &interpretation.leaf_queries {
                    if !leaf.is_static_text() {
                        assert_eq!(names.next(), Some(leaf.fully_qualified_name.as_ref()));
                    }
                }
                checked += 1;
            }
        }
    }

    println!("checked {checked} interpretations over {shapes_with_output} (query, shape) pairs");
    assert!(checked > 1000, "only {checked} checked");
}

/// Time only query generation, excluding spec construction, cold shape resolution, counting and
/// destruction of the results. No timing assertions: comparison is between builds on one machine.
#[test]
#[ignore = "requires local spec4.txt and a release build for meaningful timings"]
fn benchmark_shape_search() {
    fn measure(spec: &ParsingSpec, shapes: &[&str], text: &str, rounds: usize) {
        let query = SearchString::parse(text).unwrap();
        let mut times = Vec::with_capacity(rounds);
        for round in 0..=rounds {
            let start = std::time::Instant::now();
            let results = query.search_by_log_shapes(spec, shapes);
            let elapsed = start.elapsed();
            if round == 0 {
                let nonempty = results.iter().filter(|r| !r.is_empty()).count();
                let count: usize = results.iter().map(Vec::len).sum();
                let leaves: usize = results.iter().flatten().map(|i| i.leaf_queries.len()).sum();
                println!("{text:.30}: {nonempty} shapes, {count} interpretations, {leaves} leaves");
            } else {
                times.push(elapsed);
            }
            std::hint::black_box(results);
        }
        times.sort_unstable();
        println!(
            "  median of {rounds} warm searches: {:?}",
            times[rounds / 2]
        );
    }

    let source = std::fs::read_to_string("spec4.txt").unwrap();
    let spec = ParsingSpecBuilder::from_parsing_spec_definition(&source)
        .unwrap()
        .build();
    measure(&spec, LOG_SHAPES, "*Container*", 13);
    measure(&spec, LOG_SHAPES, "*blk_1073746491_5667*", 9);
    measure(&spec, LOG_SHAPES, "*INFO*", 9);
    measure(&spec, LOG_SHAPES, "*INFO*blk*", 3);

    let mut builder = ParsingSpecBuilder::new();
    builder.add_rule("x", "[ab]+").unwrap();
    let spec = builder.build();
    measure(&spec, &["%x%%x%"], &"a".repeat(160), 7);
    let shape = format!("ababab {}", "%x% ".repeat(14));
    measure(&spec, &[&shape], "*a*b*a*b*a*b*", 3);
}
