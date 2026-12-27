//! The happenings of several births at one tick.

use super::super::*;
use crate::{GeneticRecord, LifeRecord, Mendel, PersonalityRecord};
use ck_economy::{
    Epithet, EpithetScope, EpithetTrigger, EventRules, HeadUndo, MoveUndo, PopGenetics, Rules,
    events::{Conditions, Event, Trigger},
};
use std::{io, path::Path};

const MOTHER: u64 = 1;
const FATHER: u64 = 2;
const OTHER_MOTHER: u64 = 3;
const HALF: u32 = PPB / 2;

struct OnePop(PopGenetics);

impl Populations for OnePop {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1000)
    }
    fn culture(&self, _: &PopLocator) -> Option<String> {
        Some("ulaid".into())
    }
    fn kind(&self, _: &PopLocator) -> Option<String> {
        Some("noble".into())
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(600)
    }
    fn genetics(&self, _: &PopLocator) -> Option<PopGenetics> {
        Some(self.0.clone())
    }
    fn distance_m(&self, _: &PopLocator, _: &PopLocator) -> Option<u64> {
        Some(0)
    }
    fn move_head(&self, _: &PopLocator, _: &PopLocator, _: bool) -> Result<MoveUndo, Error> {
        Err(Error::MissingPop)
    }
    fn restore_move(&self, _: &MoveUndo) {}
    fn remove_head(&self, _: &PopLocator, _: bool) -> Result<HeadUndo, Error> {
        Ok(HeadUndo::default())
    }
}

struct NoArchive;

impl ArchiveSink for NoArchive {
    fn append(&mut self, _: &Character) -> io::Result<()> {
        Ok(())
    }
    fn children_of(&self, _: u64) -> io::Result<Vec<u64>> {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct Lines(Vec<(u64, String)>);

impl LogSink for Lines {
    fn append(&mut self, id: u64, _: GameTime, text: &str) -> io::Result<()> {
        self.0.push((id, text.into()));
        Ok(())
    }
}

fn time(year: u16, month: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day: 1,
        hour: 0,
    })
    .unwrap()
}

fn person(rules: &Rules, id: u64, sex: Sex, birth: GameTime) -> Character {
    let mut genetics = GeneticRecord {
        value: [10_000; 13],
        ..GeneticRecord::default()
    };
    genetics.value[1] = 70_000;
    genetics.value[9..].copy_from_slice(&[5000; 4]);
    let life = LifeRecord {
        pool: "irish".into(),
        ..LifeRecord::default()
    };
    let mut person = Character {
        id,
        name: format!("c{id}"),
        sex,
        birth,
        death: None,
        pop: PopLocator {
            place: "a".into(),
            slot: 0,
        },
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(genetics),
        personality: PersonalityRecord::default(),
        life: Box::new(life),
        ties: Box::default(),
    };
    person.life.weight = person.base_weight(&rules.genetics);
    person
}

/// `born` always writes its line and, after it in data order, `joy` writes its own half the time, so a parent's log shows which
/// child's happening `joy` answered.
fn birth_events(rules: &Rules) -> EventRules {
    let event = |id: &str, chance_ppb| Event {
        id: id.into(),
        trigger: Trigger::Happening("child_born".into()),
        when: Conditions::default(),
        chance_ppb,
        factors: Vec::new(),
        effects: Vec::new(),
        text: id.into(),
    };
    let mut events = rules.events.clone();
    events.events = vec![event("born", PPB), event("joy", HALF)];
    events
}

/// The shipped life cycle with one epithet, gained half the time a child is born, in which a `twin_bearer` always bears twins (or
/// triplets, now and then) or always one child.
fn birth_lifecycle(rules: &Rules, twins: bool) -> LifeCycle {
    let mut lifecycle = rules.lifecycle.clone();
    lifecycle.conception.twin_bearer_milli = if twins { 80_000 } else { 0 };
    lifecycle.epithets = vec![Epithet {
        key: "glad".into(),
        shown: "the Glad".into(),
        importance: 1,
        scope: EpithetScope::Universal,
        trigger: EpithetTrigger::Happening("child_born".into()),
        when: Conditions::default(),
        chance_ppb: HALF,
    }];
    lifecycle
}

/// What the deliveries gave: for each mother and then the father, whether `joy` fired for each child in turn; and whether the father is
/// `glad`.
struct Births {
    joy: Vec<Vec<bool>>,
    glad: bool,
}

fn deliver(
    rules: &Rules,
    events: &EventRules,
    lifecycle: &LifeCycle,
    mothers: &[u64],
    seed: u64,
    when: GameTime,
    hourly: bool,
) -> Births {
    let mut store = CharacterStore::default();
    for id in mothers {
        let mut mother = person(rules, *id, Sex::Female, time(743, 6));
        mother.life.pregnant_by = Some(FATHER);
        mother.life.due = Some(when);
        mother.genetics.mendelian.insert(
            "twin_bearer".into(),
            Mendel {
                copies: 2,
                shows: true,
            },
        );
        store.put(mother);
    }
    store.put(person(rules, FATHER, Sex::Male, time(738, 6)));
    store.next_id = 4;
    let mut logs = Lines::default();
    let mut world = World {
        rules: events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle,
        seed,
        populations: &OnePop(rules.genetics.seed_pop("ulaid").unwrap()),
        archive: &mut NoArchive,
        logs: &mut logs,
    };
    if hourly {
        store.run_named_deliveries(&mut world, when).unwrap();
    } else {
        store.run_deliveries(&mut world, when).unwrap();
    }
    let joy = mothers
        .iter()
        .chain(&[FATHER])
        .map(|parent| {
            let mut fired = Vec::new();
            for (_, text) in logs.0.iter().filter(|(id, _)| id == parent) {
                match text.as_str() {
                    "born" => fired.push(false),
                    "joy" => *fired.last_mut().unwrap() = true,
                    _ => {}
                }
            }
            fired
        })
        .collect();
    let glad = store.get(FATHER).unwrap().epithets().next().is_some();
    Births { joy, glad }
}

#[test]
fn each_twin_rolls_its_parents_events_anew_and_the_first_as_a_single_child_does() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let events = birth_events(&rules);
    let [one, two] = [false, true].map(|twins| birth_lifecycle(&rules, twins));
    let when = time(768, 10);
    for hourly in [true, false] {
        let (mut pairs, mut joy_differs, mut glad_later) = (0, [false; 2], false);
        for seed in 0..64 {
            let single = deliver(&rules, &events, &one, &[MOTHER], seed, when, hourly);
            let twins = deliver(&rules, &events, &two, &[MOTHER], seed, when, hourly);
            // A stillbirth emits nothing.
            if single.joy[0].len() != 1 || twins.joy[0].len() != 2 {
                continue;
            }
            pairs += 1;
            for (index, parent) in [MOTHER, FATHER].into_iter().enumerate() {
                // The key is spelled out: it is the one single births have always rolled on.
                let mut stream = character_stream(seed, parent, "event.joy", when);
                let first = roll(&mut stream, HALF).unwrap();
                assert_eq!(single.joy[index], [first], "seed {seed} parent {parent}");
                assert_eq!(twins.joy[index][0], first, "seed {seed} parent {parent}");
                joy_differs[index] |= twins.joy[index][1] != first;
            }
            let mut stream = character_stream(seed, FATHER, "epithet.glad", when);
            let first = roll(&mut stream, HALF).unwrap();
            assert_eq!(single.glad, first, "seed {seed}");
            assert!(twins.glad || !first, "seed {seed}");
            glad_later |= twins.glad && !first;
        }
        assert!(pairs > 32, "{pairs} pairs of deliveries");
        assert_eq!(
            (joy_differs, glad_later),
            ([true; 2], true),
            "over {pairs} seeds (hourly: {hourly}), the second twin's rolls against the first's"
        );
    }
}

#[test]
fn a_father_rolls_anew_for_the_children_of_a_second_mother_at_one_tick() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let events = birth_events(&rules);
    let twins = birth_lifecycle(&rules, true);
    let when = time(768, 10);
    for hourly in [true, false] {
        for seed in 0..16 {
            // The keys are spelled out: the first two are those twins have always rolled on.
            let rolls = |parent, births: usize| -> Vec<bool> {
                (0..births)
                    .map(|nth| match nth {
                        0 => "event.joy".to_owned(),
                        n => format!("repeat.{n}.event.joy"),
                    })
                    .map(|key| roll(&mut character_stream(seed, parent, &key, when), HALF).unwrap())
                    .collect()
            };
            let alone = deliver(&rules, &events, &twins, &[MOTHER], seed, when, hourly).joy;
            let both = [MOTHER, OTHER_MOTHER];
            let both = deliver(&rules, &events, &twins, &both, seed, when, hourly).joy;
            let born = [alone[0].len(), both[0].len(), both[1].len()];
            let context = format!("seed {seed} hourly {hourly} born {born:?}");
            assert_eq!(alone[0], rolls(MOTHER, born[0]), "{context}");
            assert_eq!(alone[1], rolls(FATHER, born[0]), "{context}");
            assert_eq!(both[0], rolls(MOTHER, born[1]), "{context}");
            assert_eq!(both[1], rolls(OTHER_MOTHER, born[2]), "{context}");
            assert_eq!(both[2], rolls(FATHER, born[1] + born[2]), "{context}");
        }
    }
}
