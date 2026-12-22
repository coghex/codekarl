//! Life-cycle data contracts (CK-364): the shipped files load and state what they say, and each validation rule refuses the data it
//! names.

use crate::{
    DataError, LifeCycle, Rules,
    lifecycle::{Ages, Files, Registry},
};
use std::{path::Path, sync::OnceLock};

fn asset(name: &str) -> String {
    // Read at run time, not with `include_str!`, so a crate built without the assets directory still compiles.
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/game/lifecycle/")
            .join(name),
    )
    .expect("shipped data")
}
fn life_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| asset("life-cycle.toml"))
}
fn names_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| asset("names.toml"))
}
fn epithets_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| asset("epithets.toml"))
}
fn connections_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| asset("connections.toml"))
}
fn generator_text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| asset("generator.toml"))
}
fn shipped_rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .expect("shipped rules")
    })
}
fn parse(life: &str, names: &str) -> Result<LifeCycle, DataError> {
    parse_all(life, names, epithets_text())
}
fn parse_all(life: &str, names: &str, epithets: &str) -> Result<LifeCycle, DataError> {
    let rules = shipped_rules();
    let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
    LifeCycle::parse(
        &Files {
            life: ("life-cycle.toml", life),
            names: ("names.toml", names),
            epithets: ("epithets.toml", epithets),
            connections: ("connections.toml", connections_text()),
            generator: ("generator.toml", generator_text()),
        },
        &Registry {
            events: &rules.events,
            genetics: &rules.genetics,
            peoples: &rules.peoples,
            pop_types: &pop_types,
            religions: &rules.religions,
        },
    )
}
fn edit(text: &str, from: &str, to: &str) -> String {
    assert!(
        text.contains(from),
        "the shipped text no longer contains {from:?}"
    );
    text.replacen(from, to, 1)
}
fn refused_life(from: &str, to: &str, entry: &str, problem: &str) {
    let error = parse(&edit(life_text(), from, to), names_text()).unwrap_err();
    assert!(
        error.entry.contains(entry) && error.problem.contains(problem),
        "expected `{entry}` / `{problem}`, got {error:?}"
    );
    assert_eq!(error.file, "life-cycle.toml");
}
fn refused_names(from: &str, to: &str, entry: &str, problem: &str) {
    let error = parse(life_text(), &edit(names_text(), from, to)).unwrap_err();
    assert!(
        error.entry.contains(entry) && error.problem.contains(problem),
        "expected `{entry}` / `{problem}`, got {error:?}"
    );
    assert_eq!(error.file, "names.toml");
}

mod death;
mod family;
mod generator;
mod rules;
