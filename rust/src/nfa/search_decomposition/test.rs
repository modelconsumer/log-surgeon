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
