//! Character genetics contracts (CK-361): the arithmetic, the founders, the children and the creation path.
//!
//! Statistical tests use fixed seeds and integer arithmetic; each states its tolerance in the assertion.

use ck_characters::{
    Archive, Character, CharacterStore, Context, Error, GeneticRecord, Lineage, NewCharacter,
    Office, PopLocator, Populations, Sex, Tier, UNKNOWN, character_stream,
    genetics::{normal_draw, succeeds},
};

use ck_economy::{
    Genetics, PopGenetics, Rules,
    genetics::{ATTRIBUTES, PPB, attribute_index},
};

use ck_sim::{Canonical, Date, GameTime};

use std::{path::PathBuf, sync::OnceLock};

fn asset(name: &str) -> &'static str {
    static FILES: OnceLock<std::sync::Mutex<std::collections::BTreeMap<String, &'static str>>> =
        OnceLock::new();
    let mut files = FILES.get_or_init(Default::default).lock().expect("lock");
    files.entry(name.to_owned()).or_insert_with(|| {
        // Read at run time, not with `include_str!`, so a crate built without the assets directory still compiles.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/game/genetics")
            .join(name);
        Box::leak(
            std::fs::read_to_string(path)
                .expect("shipped genetic data")
                .into_boxed_str(),
        )
    })
}

fn haplogroups() -> &'static str {
    asset("haplogroups.toml")
}

fn traits() -> &'static str {
    asset("traits.toml")
}

fn date(year: u16, month: u8, day: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .expect("valid date")
}

fn pop() -> PopLocator {
    PopLocator {
        place: "a".into(),
        slot: 0,
    }
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .expect("shipped rules")
    })
}

/// The shipped rules, or the shipped rules plus extra trait text.
fn fixture(extra: &str) -> Genetics {
    Genetics::parse(
        ("haplogroups.toml", haplogroups()),
        ("traits.toml", &format!("{}\n{extra}", traits())),
        &[],
    )
    .expect("fixture rules")
}

fn context(genetics: &Genetics, seed: u64) -> Context<'_> {
    Context {
        rules: genetics,
        personality: &rules().personality,
        events: &rules().events,
        lifecycle: &rules().lifecycle,
        seed,
        tick: date(768, 1, 1),
    }
}

fn irish(genetics: &Genetics) -> PopGenetics {
    genetics.seed_pop("ulaid").expect("Irish start set")
}

/// Every pop is Irish (`ulaid`); the head count comes from the wrapped function.
struct Pops<F>(F);

impl<F: Fn(&PopLocator) -> Option<u64>> Populations for Pops<F> {
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        (self.0)(locator)
    }
    fn culture(&self, _: &PopLocator) -> Option<String> {
        Some("ulaid".to_owned())
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place).then_some(0)
    }
    fn move_head(
        &self,
        _: &PopLocator,
        _: &PopLocator,
        _: bool,
    ) -> Result<ck_economy::MoveUndo, Error> {
        Ok(ck_economy::MoveUndo::default())
    }
    fn restore_move(&self, _: &ck_economy::MoveUndo) {}
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the closure type `Pops` wraps is `Fn(&PopLocator) -> Option<u64>`"
)]
fn roomy(_: &PopLocator) -> Option<u64> {
    Some(1_000_000)
}

fn new(sex: Sex) -> NewCharacter {
    NewCharacter {
        name: "x".into(),
        sex,
        birth: date(768, 1, 1),
        pop: pop(),
        house: String::new(),
    }
}

fn founder(store: &mut CharacterStore, ctx: &Context<'_>, sex: Sex, state: &PopGenetics) -> u64 {
    store
        .create_founder(ctx, new(sex), state, &Pops(roomy))
        .expect("founder")
}

fn child(
    store: &mut CharacterStore,
    ctx: &Context<'_>,
    sex: Sex,
    parents: (u64, u64),
    state: &PopGenetics,
    archive: &Archive,
) -> Result<u64, Error> {
    store.state_create_child(
        ctx,
        new(sex),
        state,
        &Lineage {
            father: parents.0,
            mother: parents.1,
            archive,
        },
        &Pops(roomy),
    )
}

fn archive(tag: &str) -> Archive {
    let path: PathBuf =
        std::env::temp_dir().join(format!("ck-genetics-{}-{tag}", std::process::id()));
    std::fs::remove_file(&path).ok();
    Archive::open(path).expect("archive")
}

fn record(store: &CharacterStore, id: u64) -> &GeneticRecord {
    &store.get(id).expect("live").genetics
}

/// Per-mille of `count` in `total`.
fn permille(count: usize, total: usize) -> u64 {
    u64::try_from(count * 1000 / total).expect("fits")
}

/// A fixed, deterministic pick source.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((self.0 >> 33) % u64::try_from(n).expect("fits")).expect("fits")
    }
}

/// The sampling tolerance of a proportion `p` (per mille) over `n` draws: five standard errors plus 3 per mille.
fn tolerance(p: u64, n: usize) -> u64 {
    5 * (p * (1000 - p) / u64::try_from(n).expect("fits")).isqrt() + 3
}

fn within(actual: u64, expected: u64, tolerance: u64, what: &str) {
    assert!(
        actual.abs_diff(expected) <= tolerance,
        "{what}: {actual} per mille, expected {expected} +- {tolerance}"
    );
}

mod conditions;
mod quantitative;
mod records;
