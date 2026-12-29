//! Peasants without work take a monastery's empty places in the opening (CK-707): by the game's way, with named people, and by
//! the measuring run's, with conditions and disease sown.

use super::life_cycle::{assets, character, store_of};
use ck_characters::{PopLocator, Sex};
use ck_economy::{
    EconomyState, Employment, OpeningPeople, Rules, ScenarioEconomy, StartDefaults, StartLocation,
    StartOverride,
    population::{Population, Stages},
};
use ck_sim::{Date, GameTime};
use std::collections::BTreeMap;

const START: Date = Date {
    year: 768,
    month: 10,
    day: 9,
    hour: 0,
};

struct Fort {
    rules: Rules,
    data: ScenarioEconomy,
    starts: [StartLocation; 1],
    state: EconomyState,
}

/// A place whose monastery has the given number of field hands' places, all empty, and no labourers. The peasants have the given
/// numbers of workers and others; the named steps then split them.
fn fort(places: u16, workers: u64, dependents: u64) -> Fort {
    let mut rules = Rules::load(assets().join("game/economy.toml")).unwrap();
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "monastic_farming")
        .unwrap()
        .jobs
        .iter_mut()
        .find(|job| job.id == "field_hands")
        .unwrap()
        .places = places;
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".into(),
            BTreeMap::from([(
                "1".into(),
                StartDefaults {
                    peasants: 60,
                    clergy: 6,
                    labourers: 0,
                    farm_levels: 1,
                    monastery_levels: 1,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".into(),
            StartOverride {
                culture: Some("ulaid".into()),
                religion: Some("christianity".into()),
                clergy_religion: Some("christianity".into()),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let starts = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: ck_economy::LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 300)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 300_000)]),
            fertile_cells: 300,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 300)]),
            ..ck_economy::LandCounts::default()
        },
    }];
    let (mut state, _) =
        ck_economy::build_structural_state(&rules, &data, &starts, START, 42, &BTreeMap::new())
            .unwrap();
    let place = &mut state.places[0];
    for row in place
        .pops
        .iter_mut()
        .flat_map(|pop| &mut pop.employment)
        .chain(place.buildings.iter_mut().flat_map(|b| &mut b.employment))
    {
        *row = Employment::default();
    }
    let peasants = place.pops.iter_mut().find(|p| p.kind == "peasant").unwrap();
    (peasants.workers, peasants.dependents) = (workers, dependents);
    peasants.cells = Population::opening(workers, dependents, false);
    let mut fort = Fort {
        rules,
        data,
        starts,
        state,
    };
    fort.only_method("monastery", "monastic_farming");
    fort
}

impl Fort {
    fn only_method(&mut self, kind: &str, method: &str) {
        let def = self.rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let index = def.methods.iter().position(|m| m.id == method).unwrap();
        let building = self.state.places[0]
            .buildings
            .iter_mut()
            .find(|building| building.kind == kind)
            .unwrap();
        building.level_records.truncate(1);
        // The start gives a house only work that it has the hands for (CK-815), which may be other work on its pasture.
        let record = &mut building.level_records[0];
        assert_eq!(record.ground.as_deref(), Some("pasture"));
        record.method = u32::try_from(index).unwrap();
        building.method_levels.fill(0);
        building.method_levels[index] = 1;
        building.levels = 1;
        building.units = def.methods[index].size_units;
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
        (building.method_suitability, building.herd_grazing_sums) =
            ck_economy::derive_level_sums(&self.rules, def, &building.level_records).unwrap();
    }

    fn slot(&self, kind: &str) -> Option<usize> {
        self.state.places[0]
            .pops
            .iter()
            .position(|pop| pop.kind == kind)
    }

    fn at_work(&self, kind: &str, pop: usize) -> u64 {
        self.state.places[0]
            .buildings
            .iter()
            .filter(|building| building.kind == kind)
            .map(|building| building.employment[pop].workers)
            .sum()
    }

    fn finish(&mut self, named: &ck_economy::NamedPeople) {
        ck_economy::complete_stage_a(
            &self.rules,
            &self.data,
            &self.starts,
            START,
            &OpeningPeople { seed: 42, named },
            &mut self.state,
        )
        .unwrap();
    }
}

/// Two named people of the peasants, a man of thirty and a boy of ten, and the game's own steps up to the replayed year.
fn named_way(fort: &mut Fort) -> (ck_characters::CharacterStore, PopLocator) {
    let pop = PopLocator {
        place: "fort".into(),
        slot: u32::try_from(fort.slot("peasant").unwrap()).unwrap(),
    };
    let born = |year| GameTime::from_date(Date { year, ..START }).unwrap();
    let characters = store_of(vec![
        character(1, born(738), &pop, Sex::Male),
        character(2, born(758), &pop, Sex::Male),
    ]);
    let named = crate::game::setup::initialize_character_cells(
        &fort.rules,
        &mut fort.state,
        &characters,
        GameTime::from_date(START).unwrap(),
        &mut |_, _| {},
    )
    .unwrap();
    fort.finish(&named);
    (characters, pop)
}

fn men(adults: u64, children: u64) -> Stages {
    Stages {
        adults,
        children,
        ..Stages::default()
    }
}

#[test]
fn named_peasants_stay_when_a_monastery_hires() {
    // A named man and boy, one other man and one woman: one of the two places finds a man, and the woman goes with him.
    let mut fort = fort(2, 3, 1);
    let old = fort.state.places[0].pops.len();
    let (characters, pop) = named_way(&mut fort);
    let place = &fort.state.places[0];
    assert_eq!(place.pops.len(), old + 1);
    let labourers = fort.slot("labourer").unwrap();
    assert_eq!(
        place.pops[labourers].cells,
        Population {
            men: men(1, 0),
            women: men(1, 0)
        }
    );
    assert_eq!(fort.at_work("monastery", labourers), 1);
    let people = &place.pops[pop.slot as usize];
    assert_eq!(people.kind, "peasant");
    assert_eq!(
        people.cells,
        Population {
            men: men(1, 1),
            women: men(0, 0)
        }
    );
    let census = characters
        .population_census(GameTime::from_date(START).unwrap())
        .unwrap();
    assert_eq!(census, BTreeMap::from([(pop, people.cells.clone())]));
}

#[test]
fn nobody_moves_where_every_anonymous_man_has_work() {
    // Three men, one of them named; the two others work on the farm.
    let mut fort = fort(1, 4, 1);
    let slot = fort.slot("peasant").unwrap();
    let place = &mut fort.state.places[0];
    let farm = place
        .buildings
        .iter()
        .position(|b| b.kind == "farm")
        .unwrap();
    let row = &mut place.buildings[farm].employment[slot];
    assert!(row.add_sex_job("peasant_labour", ck_economy::population::Sex::Man, 2));
    place.pops[slot].employment[farm] = row.clone();
    let old = place.pops.len();
    named_way(&mut fort);
    assert_eq!(fort.state.places[0].pops.len(), old);
    assert_eq!(fort.at_work("farm", slot), 2);
    assert_eq!(fort.at_work("monastery", slot), 0);
    assert_eq!(
        fort.state.places[0].pops[slot].cells,
        Population {
            men: men(3, 1),
            women: men(1, 0)
        }
    );
}

/// Every mark of condition and disease at the place, by cell, over all its households.
fn marks(state: &EconomyState) -> BTreeMap<String, u64> {
    let mut marks = BTreeMap::new();
    for pop in &state.places[0].pops {
        for cell in 0..10 {
            if let Some(conditions) = &pop.condition_states {
                for (id, states) in conditions
                    .ids()
                    .iter()
                    .zip(conditions.cell(cell).unwrap().states())
                {
                    for (state, &count) in states.iter().enumerate() {
                        *marks.entry(format!("{id} {cell} {state}")).or_default() += count;
                    }
                }
            }
            let plague = &pop.disease_state.plague[cell];
            for (name, count) in [
                ("s", plague.susceptible),
                ("b", plague.bubonic),
                ("p", plague.pneumonic),
                ("m", plague.immune),
            ] {
                *marks.entry(format!("plague {cell} {name}")).or_default() += count;
            }
            for (id, track) in &pop.disease_state.diseases {
                let row = &track.cells[cell];
                for (name, count) in [
                    ("s", row.susceptible),
                    ("i", row.infected),
                    ("m", row.immune),
                ] {
                    *marks.entry(format!("{id} {cell} {name}")).or_default() += count;
                }
            }
        }
    }
    marks.retain(|_, count| *count > 0);
    marks
}

#[test]
fn marks_go_with_the_people_where_disease_is_sown_first() {
    // A hundred men and women without work, eighty places and no labourers yet.
    let mut fort = fort(80, 200, 0);
    let named =
        crate::economy_soak::initialize_people(&fort.rules, &mut fort.state, START, 42, None)
            .unwrap();
    let before = marks(&fort.state);
    fort.finish(&named);
    let place = &fort.state.places[0];
    let (peasants, labourers) = (
        fort.slot("peasant").unwrap(),
        fort.slot("labourer").unwrap(),
    );
    let cells = |women, men_| Population {
        women: men(women, 0),
        men: men(men_, 0),
    };
    // Eighty of two hundred adults are hired, and four tenths of the hundred and twenty others go.
    assert_eq!(place.pops[labourers].cells, cells(40, 88));
    assert_eq!(place.pops[peasants].cells, cells(60, 12));
    assert_eq!(fort.at_work("monastery", labourers), 80);
    assert_eq!(marks(&fort.state), before);
    let ill = |pop: usize| {
        let states = place.pops[pop].condition_states.as_ref().unwrap();
        (0..10)
            .flat_map(|cell| states.cell(cell).unwrap().states())
            .map(|counts| counts[1..].iter().sum::<u64>())
            .sum::<u64>()
    };
    assert!(
        ill(peasants) + ill(labourers) > 0,
        "some marks are above nothing"
    );
}
