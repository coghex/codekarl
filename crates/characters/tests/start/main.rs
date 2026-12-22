//! The 768 start on a small world (CK-370 §3): figures with their fixed aspects, dead parents and archived figures, ancestry, households, slots, the
//! relatives of clergy, the safety net, the burn-in, the known strands and determinism. The shipped scenario runs in the application's tests.

#![expect(
    clippy::format_push_string,
    reason = "a test fixture builds its two files as text, a line at a time"
)]

#[path = "../support/mod.rs"]
mod support;

use ck_characters::{
    Archive, ArchiveSink, Character, CharacterStore, Departure, Office, Populations, Sex, UNKNOWN,
    figures::FigureData,
    start::{StartError, StartReport},
};

use ck_sim::{Canonical, GameTime};

use support::{Env, Pops, date, locator, shipped, without_relative_deaths, world};

fn start_day() -> GameTime {
    date(768, 10, 9)
}

/// One figure of the fixture, with the fields both files hold.
#[derive(Clone)]
struct Fig {
    key: &'static str,
    name: &'static str,
    sex: &'static str,
    place: &'static str,
    kind: &'static str,
    born: u16,
    house: &'static str,
    house_of_birth: &'static str,
    office: &'static str,
    father: &'static str,
    mother: &'static str,
    spouse: &'static str,
    byname: &'static str,
    genitive: &'static str,
    patronymic: &'static str,
    tongue: &'static str,
    latin: bool,
    forced: &'static str,
    alive: bool,
    died: Option<u16>,
    died_date: &'static str,
    before_start: bool,
}

fn fig(
    key: &'static str,
    place: &'static str,
    kind: &'static str,
    sex: &'static str,
    born: u16,
) -> Fig {
    Fig {
        key,
        name: key,
        sex,
        place,
        kind,
        born,
        house: "",
        house_of_birth: "",
        office: "",
        father: "",
        mother: "",
        spouse: "",
        byname: "",
        genitive: "",
        patronymic: "",
        tongue: "old_irish",
        latin: false,
        forced: "",
        alive: true,
        died: None,
        died_date: "",
        before_start: false,
    }
}

/// A dead parent: key, sex, born, died (none for unknown), house, kind and place.
type Dead = (
    &'static str,
    &'static str,
    u16,
    Option<u16>,
    &'static str,
    &'static str,
    &'static str,
);

/// The two files of a fixture.
fn files(
    figures: &[Fig],
    dead: &[Dead],
    strands: &[(&str, &str, &str, u8)],
    slots: &str,
    excluded: &str,
) -> (String, String) {
    let mut research = format!("[defaults]\nexcluded = [{excluded}]\n\n");
    let mut load = String::new();
    for f in figures {
        research += &format!(
            "[[figure]]\nkey = \"{}\"\nname = \"{}\"\nsex = \"{}\"\nlocation = \"{}\"\nmother_tongue = \"{}\"\nforced = [{}]\n",
            f.key, f.name, f.sex, f.place, f.tongue, f.forced
        );
        if f.latin {
            research += "second_languages = { latin = [0.6, 0.95] }\n";
        } else {
            research += "second_languages = {}\n";
        }
        if !f.byname.is_empty() {
            research += &format!("byname = \"{}\"\n", f.byname);
        }
        for (field, value) in [("genitive", f.genitive), ("patronymic", f.patronymic)] {
            if !value.is_empty() {
                research += &format!("{field} = \"{value}\"\n");
            }
        }
        research += "\n";
        load += &format!(
            "[[figure]]\nkey = \"{}\"\nborn = {}\nborn_estimated = true\n",
            f.key, f.born
        );
        for (field, value) in [
            ("house", f.house),
            ("house_of_birth", f.house_of_birth),
            ("office", f.office),
            ("father", f.father),
            ("mother", f.mother),
            ("spouse", f.spouse),
            ("died_date", f.died_date),
        ] {
            if !value.is_empty() {
                load += &format!("{field} = \"{value}\"\n");
            }
        }
        if let Some(died) = f.died {
            load += &format!("died = {died}\n");
        }
        if f.before_start {
            load += "died_before_start = true\n";
        }
        load += &format!(
            "alive_at_start = {}\npop_kind = \"{}\"\n\n",
            f.alive,
            if f.kind == "clergy" {
                "clergy"
            } else {
                "noble"
            }
        );
    }
    for (key, sex, born, died, house, kind, place) in dead {
        load += &format!(
            "[[dead_parent]]\nkey = \"{key}\"\nname = \"{key}\"\ngenitive = \"{key}s\"\nsex = \"{sex}\"\nborn = {born}\nhouse = \"{house}\"\npop_kind = \"{kind}\"\nlocation = \"{place}\"\n"
        );
        if let Some(died) = died {
            load += &format!("died = {died}\n");
        }
        load += "\n";
    }
    for (a, b, kind, strength) in strands {
        load += &format!(
            "[[strand]]\na = \"{a}\"\nb = \"{b}\"\nkind = \"{kind}\"\nstrength = {strength}\n\n"
        );
    }
    load += slots;
    (research, load)
}

/// The slots of the fixture: a court with the king's household, a lord's court with a generated wife, a church community with students, and a
/// small seat whose ruler has no wife.
const SLOTS: &str = r#"
[[slot]]
key = "court_slot"
location = "court"
[[slot.member]]
role = "spouse_of_ruler"
count = 1
pop = "noble"
sex = "f"
[[slot.member]]
role = "household_woman"
count = 2
pop = "noble"
sex = "f"
[[slot.member]]
role = "court_cleric"
count = 1
pop = "noble"
sex = "m"
[[slot.member]]
role = "retainer"
count = 2
pop = "noble"
sex = "m"
[[slot.member]]
role = "judge"
count = 1
pop = "noble"
sex = "m"
[[slot.member]]
role = "poet"
count = 1
pop = "noble"
sex = "m"
[[slot.member]]
role = "herdsman"
count = 1
pop = "noble"
sex = "m"

[[slot]]
key = "lord_slot"
location = "court"
[[slot.member]]
role = "spouse_of_lord"
count = 1
pop = "noble"
sex = "f"
[[slot.member]]
role = "retainer"
count = 1
pop = "noble"
sex = "m"
[[slot.member]]
role = "lord"
count = 1
pop = "noble"
sex = "m"

[[slot]]
key = "church_slot"
location = "church"
[[slot.member]]
role = "scribe"
count = 2
pop = "clergy"
sex = "m"
[[slot.member]]
role = "student"
count = 2
pop = "clergy"
sex = "m"
from_noble_families = true

[[slot]]
key = "fost_m"
location = "court"
[[slot.member]]
role = "fosterling"
count = 3
pop = "noble"
sex = "m"

[[slot]]
key = "fost_f"
location = "court"
[[slot.member]]
role = "fosterling"
count = 3
pop = "noble"
sex = "f"

[[slot]]
key = "spouse_again"
location = "court"
[[slot.member]]
role = "spouse_of_ruler"
count = 1
pop = "noble"
sex = "f"

[[slot]]
key = "fort_slot"
location = "fort"
[[slot.member]]
role = "spouse_of_ruler"
count = 1
pop = "noble"
sex = "f"
"#;

/// The figures of the fixture.
fn figures() -> Vec<Fig> {
    let mut all = vec![
        Fig {
            name: "Zzking",
            house: "ui_x",
            office: "ruler",
            spouse: "queen",
            byname: "Oirdnide",
            ..fig("king", "court", "noble", "m", 720)
        },
        Fig {
            name: "Zzqueen",
            house: "ui_x",
            house_of_birth: "ui_y",
            father: "ui_y_dad",
            spouse: "king",
            ..fig("queen", "court", "noble", "f", 730)
        },
        Fig {
            name: "Zzprince",
            house: "ui_x",
            father: "king",
            mother: "queen",
            ..fig("prince", "court", "noble", "m", 760)
        },
        Fig {
            name: "Zzeithne",
            house: "ui_x",
            spouse: "king",
            alive: false,
            died: Some(768),
            ..fig("eithne", "court", "noble", "f", 735)
        },
        Fig {
            name: "Zzmay",
            house: "ui_z",
            alive: false,
            died_date: "0768-05-18",
            died: Some(768),
            ..fig("died_may", "court", "noble", "m", 700)
        },
        Fig {
            name: "Zzunknown",
            house: "ui_z",
            alive: false,
            before_start: true,
            ..fig("unknown_end", "court", "noble", "m", 690)
        },
        Fig {
            name: "Zzabbot",
            office: "high_cleric",
            father: "suibne",
            byname: "Odar",
            latin: true,
            ..fig("abbot", "church", "clergy", "m", 700)
        },
        Fig {
            name: "Zzking2",
            house: "ui_w",
            office: "ruler",
            ..fig("king2", "fort", "noble", "m", 738)
        },
    ];
    for (n, born) in (750..756).enumerate() {
        let (isle, english): (&'static str, &'static str) = [
            ("isle1", "eng1"),
            ("isle2", "eng2"),
            ("isle3", "eng3"),
            ("isle4", "eng4"),
            ("isle5", "eng5"),
            ("isle6", "eng6"),
        ][n];
        all.push(Fig {
            name: isle,
            ..fig(isle, "isle", "clergy", "m", born)
        });
        all.push(Fig {
            name: english,
            tongue: "old_english",
            ..fig(english, "mayo", "clergy", "m", born)
        });
    }
    for (n, born) in [750_u16, 751].into_iter().enumerate() {
        let key = ["hermit1", "hermit2"][n];
        all.push(Fig {
            name: key,
            ..fig(key, "hermit", "clergy", "m", born)
        });
    }
    all
}

/// The dead parents of the fixture.
fn dead_parents() -> Vec<Dead> {
    vec![
        ("ui_y_dad", "m", 700, Some(750), "ui_y", "noble", "court"),
        ("suibne", "m", 680, None, "", "clergy", "church"),
    ]
}

/// The traits no figure of the fixture is given: three of the shipped list, and two common enough to show.
const EXCLUDED: &str = "\"blind\", \"madness\", \"fool:S\", \"left_handed\", \"beauty\"";

fn data_with(excluded: &str, figures: &[Fig]) -> FigureData {
    let (research, load) = files(
        figures,
        &dead_parents(),
        &[
            ("abbot", "isle1", "rival", 2),
            ("died_may", "abbot", "rival", 3),
        ],
        SLOTS,
        excluded,
    );
    FigureData::parse(&research, &load).expect("the fixture loads")
}

fn data() -> FigureData {
    data_with(EXCLUDED, &figures())
}

/// The pops of the fixture: a court and a small seat of nobles; a church with peasants; a hermitage with labourers and no peasants; an isle of monks
/// alone, near the church and a farm; and a Northumbrian monastery of a culture no other pop has.
fn pops(court_heads: u64) -> Pops {
    Pops::new()
        .pop("court", 0, "noble", "mumu", court_heads)
        .pop("court", 1, "labourer", "mumu", 30)
        .pop("fort", 0, "noble", "mumu", 60)
        .pop("church", 0, "clergy", "mumu", 40)
        .pop("church", 1, "peasant", "mumu", 100_000)
        .pop("hermit", 0, "clergy", "mumu", 5)
        .pop("hermit", 1, "labourer", "mumu", 40)
        .pop("isle", 0, "clergy", "mumu", 12)
        .pop("farm", 0, "peasant", "mumu", 100_000)
        .pop("mayo", 0, "clergy", "northumbrian", 20)
        .pop("crag", 0, "noble", "mumu", 200)
        .pop("crag", 1, "labourer", "mumu", 20)
        .pop("glen", 0, "noble", "mumu", 300)
        .pop("glen", 1, "peasant", "mumu", 100_000)
        .apart("church", "court", 30_000)
        .apart("fort", "court", 10_000)
        .apart("isle", "church", 20_000)
        .apart("isle", "farm", 40_000)
        .apart("church", "farm", 25_000)
        .apart("hermit", "farm", 70_000)
        .apart("crag", "farm", 25_000)
        .apart("crag", "church", 45_000)
}

/// A finished start.
struct Started {
    store: CharacterStore,
    env: Env,
    pops: Pops,
    report: StartReport,
}

fn started(tag: &str, seed: u64, court_heads: u64, net: bool) -> Result<Started, StartError> {
    started_on(tag, seed, court_heads, net, &data())
}

fn started_on(
    tag: &str,
    seed: u64,
    court_heads: u64,
    net: bool,
    data: &FigureData,
) -> Result<Started, StartError> {
    started_with(
        tag,
        seed,
        court_heads,
        net,
        data,
        (shipped(), &support::rules().events),
    )
}

/// A start on `data` under the life-cycle and event data given.
fn started_with(
    tag: &str,
    seed: u64,
    court_heads: u64,
    net: bool,
    data: &FigureData,
    (lifecycle, events): (
        &'static ck_economy::LifeCycle,
        &'static ck_economy::EventRules,
    ),
) -> Result<Started, StartError> {
    let pops = pops(court_heads);
    pops.net.set(net);
    let mut env = Env::new(tag);
    let mut store = CharacterStore::default();
    let report = {
        let mut w = support::world_with(events, lifecycle, &mut env, &pops, seed);
        store.start_768(&mut w, data, start_day())?
    };
    Ok(Started {
        store,
        env,
        pops,
        report,
    })
}

fn go(tag: &str) -> Started {
    started(tag, 1, 400, false).expect("the start")
}

/// The record of the character called `name`, live or archived.
fn named(s: &Started, name: &str) -> Character {
    if let Some(live) = s.store.iter().find(|c| c.name == name) {
        return live.clone();
    }
    s.env
        .archived_ids()
        .into_iter()
        .filter_map(|id| s.env.archive.get(id).expect("readable"))
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no character called {name}"))
}

fn live(s: &Started, name: &str) -> Character {
    s.store
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no live character called {name}"))
        .clone()
}

fn year_of(time: GameTime) -> u16 {
    time.date().expect("a date").year
}

/// The shipped life-cycle data edited by `edit`, leaked for the life of the test.
fn custom(edit: impl FnOnce(&mut ck_economy::LifeCycle)) -> &'static ck_economy::LifeCycle {
    let mut data = shipped().clone();
    edit(&mut data);
    Box::leak(Box::new(data))
}

/// A data set of `figures` alone (no dead parents, strands or slots beyond `slots`).
fn data_of(figures: &[Fig], strands: &[(&str, &str, &str, u8)], slots: &str) -> FigureData {
    let (research, load) = files(figures, &[], strands, slots, EXCLUDED);
    FigureData::parse(&research, &load).expect("the data loads")
}

/// Every archived record of a start.
fn archived(s: &Started) -> Vec<Character> {
    s.env
        .archived_ids()
        .into_iter()
        .filter_map(|id| s.env.archive.get(id).expect("readable"))
        .collect()
}

/// A ruler at `fort` and the slot that names his wife.
const FORT_SLOT: &str = r#"
[[slot]]
key = "fort_slot"
location = "fort"
[[slot.member]]
role = "spouse_of_ruler"
count = 1
pop = "noble"
sex = "f"
"#;

/// Life-cycle data in which every man and woman marries in the first year of marriageable age and every month is a conception, so that a rule
/// of the household's timeline decides what happens and no chance does; `edit` forces the deaths.
fn certain(edit: impl FnOnce(&mut ck_economy::LifeCycle)) -> &'static ck_economy::LifeCycle {
    let full = u64::from(ck_economy::genetics::PPB);
    custom(|l| {
        l.marriage.wish.men = vec![(14, full), (90, full)];
        l.marriage.wish.women = vec![(12, full), (60, full)];
        l.conception.monthly_ppb = u32::try_from(full).expect("a probability");
        l.conception.women = vec![(15, full), (60, full)];
        l.conception.men = vec![(15, full), (90, full)];
        l.conception.church_abstinence_ppb = full;
        l.conception.twins_ppb = 0;
        l.conception.triplets_ppb = 0;
        edit(l);
    })
}

fn men_of(prefix: &str, place: &'static str, sex: &'static str, count: u16, from: u16) -> Vec<Fig> {
    (0..count)
        .map(|n| {
            let key: &'static str = Box::leak(format!("{prefix}{n}").into_boxed_str());
            Fig {
                name: key,
                house: "ui_t",
                ..fig(key, place, "noble", sex, from + n % 18)
            }
        })
        .collect()
}

fn live_in(store: &CharacterStore, name: &str) -> Character {
    store
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no live {name}"))
        .clone()
}

mod burn_in;
mod clergy_relatives;
mod figures_ancestry;
mod generated_deaths;
mod slots_households;
