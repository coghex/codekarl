use super::*;
use crate::{
    LandCounts, NobleStart, ScenarioEconomy, StartDefaults, build_structural_state,
    complete_stage_a,
    fixtures::shipped,
    noble_tests::{pasture, start_data},
    opening_replay::OPENING_STOCKS_RULE_VERSION,
    population::{HireCarry, Stages},
    starting_state_for_opening,
    tests::sync_levels,
};

const START: Date = Date {
    year: 768,
    month: 7,
    day: 1,
    hour: 0,
};

/// One place, `fort`, as the opening builds it, whose people and work the test then sets.
struct Fort {
    rules: Rules,
    data: ScenarioEconomy,
    starts: [StartLocation; 1],
    state: EconomyState,
}

impl Fort {
    fn new(rules: Rules, noble: Option<NobleStart>, set: impl FnOnce(&mut StartDefaults)) -> Self {
        let mut data = start_data(noble, 4, 1, 1);
        let defaults = data
            .defaults
            .get_mut("ringfort")
            .and_then(|sizes| sizes.get_mut("1"))
            .unwrap();
        defaults.clergy = 6;
        set(defaults);
        let starts = [StartLocation {
            id: "fort".into(),
            kind: "ringfort".into(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                sea: 4,
                ..pasture(300, 1000)
            },
        }];
        let (mut state, _) =
            build_structural_state(&rules, &data, &starts, START, 4, &BTreeMap::new()).unwrap();
        let place = &mut state.places[0];
        for row in place
            .pops
            .iter_mut()
            .flat_map(|pop| &mut pop.employment)
            .chain(place.buildings.iter_mut().flat_map(|b| &mut b.employment))
        {
            *row = crate::Employment::default();
        }
        for building in &mut place.buildings {
            building.hire_carries.clear();
        }
        Self {
            rules,
            data,
            starts,
            state,
        }
    }

    fn place(&self) -> &PlaceState {
        &self.state.places[0]
    }

    fn slot(&self, kind: &str) -> usize {
        self.place()
            .pops
            .iter()
            .position(|pop| pop.kind == kind)
            .unwrap()
    }

    fn building(&self, kind: &str) -> usize {
        self.place()
            .buildings
            .iter()
            .position(|building| building.kind == kind)
            .unwrap()
    }

    fn people(&mut self, kind: &str, cells: Population) {
        let slot = self.slot(kind);
        let pop = &mut self.state.places[0].pops[slot];
        pop.workers = cells.workers();
        pop.dependents = cells.dependents();
        pop.cells = cells;
    }

    fn cells(&self, kind: &str) -> &Population {
        &self.place().pops[self.slot(kind)].cells
    }

    /// Give a building one level each of the named methods and nothing else.
    fn methods(&mut self, kind: &str, methods: &[&str]) {
        let index = self.building(kind);
        let def = self.rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let building = &mut self.state.places[0].buildings[index];
        building.method_levels = def
            .methods
            .iter()
            .map(|method| u32::from(methods.contains(&method.id.as_str())))
            .collect();
        building.levels = u32::try_from(methods.len()).unwrap();
        building.units = def
            .methods
            .iter()
            .filter(|method| methods.contains(&method.id.as_str()))
            .map(|method| method.size_units)
            .sum();
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
        sync_levels(&self.rules, building);
    }

    fn staff(&mut self, building: &str, job: &str, kind: &str, women: u64, men: u64) {
        let (index, slot) = (self.building(building), self.slot(kind));
        let place = &mut self.state.places[0];
        let row = &mut place.buildings[index].employment[slot];
        for (sex, count) in [(Sex::Woman, women), (Sex::Man, men)] {
            assert!(count == 0 || row.add_sex_job(job, sex, count));
        }
        place.pops[slot].employment[index] = row.clone();
    }

    /// The women and men of a household kind in a job, the same in both records of employment.
    fn at_work(&self, building: &str, job: &str, kind: &str) -> (u64, u64) {
        let (index, slot) = (self.building(building), self.slot(kind));
        let row = &self.place().buildings[index].employment[slot];
        assert_eq!(row, &self.place().pops[slot].employment[index]);
        row.sex_jobs
            .get(job)
            .map_or((0, 0), |counts| (counts.women, counts.men))
    }

    fn turn(&mut self) {
        let people = OpeningPeople::unnamed(4);
        fill_house_places(&self.rules, &self.starts, START, &people, &mut self.state).unwrap();
    }

    /// The people of the place in each cell.
    fn heads(&self) -> [u64; 10] {
        let mut heads = [0; 10];
        for pop in &self.place().pops {
            assert_eq!(
                (pop.workers, pop.dependents),
                (pop.cells.workers(), pop.cells.dependents())
            );
            for stage in STAGES {
                for sex in [Sex::Woman, Sex::Man] {
                    heads[DeathPlans::index(sex, stage)] += pop.cells.cell_count(sex, stage);
                }
            }
        }
        heads
    }

    fn vacancies(&self) -> Vec<String> {
        opening_staffing_report(&self.rules, &self.state).unwrap()
    }
}

fn adults(women: u64, men: u64) -> Population {
    let of = |adults| Stages {
        adults,
        ..Stages::default()
    };
    Population {
        women: of(women),
        men: of(men),
    }
}

/// The shipped rules with other numbers of places in some jobs.
fn rules_with_places(places: &[(&str, &str, &str, u32)]) -> Rules {
    let mut rules = shipped();
    for &(building, method, job, count) in places {
        rules
            .buildings
            .iter_mut()
            .find(|def| def.id == building)
            .unwrap()
            .methods
            .iter_mut()
            .find(|def| def.id == method)
            .unwrap()
            .jobs
            .iter_mut()
            .find(|def| def.id == job)
            .unwrap()
            .places = count.try_into().unwrap();
    }
    rules
}

/// Six field hands' places, two of them held by the only two labourer men; the peasants have no work.
fn six_field_places(peasants: Population) -> Fort {
    let rules = rules_with_places(&[("monastery", "monastic_farming", "field_hands", 6)]);
    let mut fort = Fort::new(rules, None, |_| {});
    fort.methods("monastery", &["monastic_farming"]);
    fort.people("labourer", adults(2, 2));
    fort.staff("monastery", "field_hands", "labourer", 0, 2);
    fort.staff("monastery", "prior", "clergy", 0, 1);
    fort.people("peasant", peasants);
    fort
}

#[test]
fn peasants_take_the_empty_places_and_become_labourers() {
    let mut fort = six_field_places(adults(5, 5));
    fort.turn();
    assert_eq!(fort.at_work("monastery", "field_hands", "labourer"), (0, 6));
    assert_eq!(fort.at_work("monastery", "field_hands", "peasant"), (0, 0));
    assert_eq!(fort.cells("labourer"), &adults(4, 6));
    assert_eq!(fort.cells("peasant"), &adults(3, 1));
    assert!(
        !fort
            .vacancies()
            .iter()
            .any(|line| line.contains("field_hands"))
    );
    // The replayed year keeps them where they are.
    let people = OpeningPeople::unnamed(4);
    let mut fort = six_field_places(adults(5, 5));
    complete_stage_a(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        &people,
        &mut fort.state,
    )
    .unwrap();
    assert_eq!(fort.at_work("monastery", "field_hands", "labourer"), (0, 6));
    assert_eq!(fort.cells("labourer"), &adults(4, 6));
}

#[test]
fn children_and_the_old_go_with_them() {
    let of = |adults| Stages {
        infants: 2,
        children: 2,
        adults,
        elders: 1,
        ..Stages::default()
    };
    let mut fort = six_field_places(Population {
        women: of(5),
        men: of(5),
    });
    let before = fort.heads();
    fort.turn();
    // Four of ten adults are hired, so four tenths of the other sixteen go: six, two of them women without work.
    let one_each = |adults| Stages {
        infants: 1,
        children: 1,
        adults,
        ..Stages::default()
    };
    assert_eq!(
        fort.cells("labourer"),
        &Population {
            women: one_each(4),
            men: one_each(6)
        }
    );
    assert_eq!(fort.heads(), before);
}

#[test]
fn a_family_is_reckoned_once_for_the_hired_of_both_passes() {
    let rules = rules_with_places(&[("monastery", "monastic_farming", "field_hands", 1)]);
    let mut fort = Fort::new(rules, None, |_| {});
    // Field hands are called in the first pass; the two shearers' places aim at no sex and wait for the second.
    fort.methods("monastery", &["monastic_farming", "shearing"]);
    fort.people("labourer", Population::default());
    fort.people("peasant", adults(5, 5));
    fort.staff("farm", "peasant_labour", "peasant", 0, 3);
    let home = fort.cells("peasant").clone();
    fort.turn();
    assert_eq!(fort.at_work("monastery", "field_hands", "labourer"), (0, 1));
    assert_eq!(fort.at_work("monastery", "shearers", "labourer"), (1, 1));
    // Three of ten adults go and leave four without work: 1.2 of them, so one, a woman.
    assert_eq!(fort.cells("labourer"), &adults(2, 2));
    assert_eq!(fort.cells("peasant"), &adults(3, 3));
    // Each reckoned alone would bring one, three in all.
    let employed = SexCounts { women: 0, men: 3 };
    let alone = |women, men| {
        let hired = SexCounts { women, men };
        population_transfer::plan_group(&home, &employed, &hired, &hired)
            .unwrap()
            .iter()
            .sum::<u64>()
            - 1
    };
    assert_eq!(alone(0, 1) + alone(0, 1) + alone(1, 0), 3);
}

#[test]
fn the_limits_and_the_carry_of_a_job_hold() {
    // Field hands may be women to one in ten: none of six.
    let mut fort = six_field_places(adults(5, 5));
    fort.staff("farm", "peasant_labour", "peasant", 0, 5);
    let before = fort.state.clone();
    fort.turn();
    assert_eq!(fort.state, before);

    // Ten fishers, nine of them men: the tenth called is a woman, though men are free.
    let rules = rules_with_places(&[("monastery", "sea_fishing", "fishers", 10)]);
    let mut fort = Fort::new(rules, None, |_| {});
    fort.methods("monastery", &["sea_fishing"]);
    fort.people("labourer", adults(0, 9));
    fort.staff("monastery", "fishers", "labourer", 0, 9);
    fort.people("peasant", adults(5, 5));
    let house = fort.building("monastery");
    fort.state.places[0].buildings[house]
        .hire_carries
        .insert("fishers".into(), HireCarry::from_permille(900).unwrap());
    fort.turn();
    assert_eq!(fort.at_work("monastery", "fishers", "labourer"), (1, 9));
    assert_eq!(
        fort.place().buildings[house].hire_carries["fishers"],
        HireCarry::default()
    );
}

#[test]
fn a_household_of_labourers_is_set_up_where_there_is_none() {
    let mut fort = Fort::new(shipped(), None, |defaults| {
        defaults.labourers = 0;
        defaults.storehouse_levels = 1;
    });
    fort.methods("monastery", &["monastic_farming"]);
    fort.people("peasant", adults(5, 10));
    let store = fort.building("storehouse");
    let old = fort.place().pops.len();
    let goods = fort.rules.goods.len();
    let carries = &mut fort.state.places[0].buildings[store].fee_carries;
    *carries = (0..=old as u64).map(|row| vec![row + 1; goods]).collect();
    let before = carries.clone();
    let heads = fort.heads();
    let serial = fort.state.next_pop_serial;
    fort.turn();

    let place = fort.place();
    assert_eq!(place.pops.len(), old + 1);
    let (peasant, joined) = (&place.pops[fort.slot("peasant")], &place.pops[old]);
    assert_eq!(joined.kind, "labourer");
    assert_eq!(
        (&joined.culture, &joined.religion),
        (&peasant.culture, &peasant.religion)
    );
    // Five men of fifteen adults go to the five places, and a third of the ten others with them.
    assert_eq!(joined.cells, adults(2, 6));
    assert_eq!(fort.heads(), heads);
    assert_eq!(fort.state.next_pop_serial, serial + 1);
    assert!(place.pops[..old].iter().all(|pop| pop.id != joined.id));
    assert!(fort.state.contracts.credit.contains_key(&joined.id));
    assert_eq!(joined.employment.len(), place.buildings.len());
    assert!(
        place
            .buildings
            .iter()
            .all(|building| building.employment.len() == old + 1)
    );
    assert_eq!(fort.at_work("monastery", "field_hands", "labourer"), (0, 5));
    let accounts = place.buildings[store].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops.len(), old + 1);
    let carries = &place.buildings[store].fee_carries;
    assert_eq!(carries[..old], before[..old]);
    assert_eq!(carries[old], vec![0; goods]);
    assert_eq!(carries[old + 1], before[old]);

    let people = OpeningPeople::unnamed(4);
    complete_stage_a(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        &people,
        &mut fort.state,
    )
    .unwrap();
}

fn noble() -> NobleStart {
    NobleStart {
        culture: "ulaid".into(),
        religion: "christianity".into(),
        people: 10,
        demesne_levels: 1,
    }
}

#[test]
fn a_seat_beside_a_monastery_offers_its_places_too() {
    let rules = rules_with_places(&[
        ("monastery", "monastic_farming", "field_hands", 1),
        ("demesne", "demesne_farming", "field_hands", 2),
    ]);
    let mut fort = Fort::new(rules, Some(noble()), |_| {});
    fort.methods("monastery", &["monastic_farming"]);
    fort.methods("demesne", &["demesne_farming"]);
    fort.people("labourer", adults(1, 1));
    fort.staff("demesne", "field_hands", "labourer", 0, 1);
    fort.people("peasant", adults(5, 5));
    fort.staff("farm", "peasant_labour", "peasant", 1, 2);
    let before = fort.heads();
    fort.turn();
    assert_eq!(fort.at_work("demesne", "field_hands", "labourer"), (0, 2));
    assert_eq!(fort.at_work("monastery", "field_hands", "labourer"), (0, 1));
    assert_eq!(fort.at_work("farm", "peasant_labour", "peasant"), (1, 2));
    // Two of ten adults, and two tenths of the five without work left: one, a woman (0.8) before a man (0.2).
    assert_eq!(fort.cells("labourer"), &adults(2, 3));
    assert_eq!(fort.heads(), before);
}

#[test]
fn work_not_yet_harvested_is_seeded_once_from_the_final_hands() {
    let mut fort = six_field_places(adults(5, 5));
    fort.staff("farm", "peasant_labour", "peasant", 1, 0);
    let (house, farm) = (fort.building("monastery"), fort.building("farm"));
    let quality = crate::FarmlandQuality::of(&fort.starts[0].land).unwrap();
    let first_payday = first_payday_for_start(START);
    let place = &mut fort.state.places[0];
    for building in [house, farm] {
        // Fresh accounts, seeded from the hands before the turn.
        sync_levels(&fort.rules, &mut place.buildings[building]);
    }
    seed_unpaid_work(
        &fort.rules,
        &place.pops,
        &mut place.buildings,
        &quality,
        first_payday,
    )
    .unwrap();
    let accounts = |fort: &Fort, building: usize| {
        fort.place().buildings[building]
            .level_records
            .iter()
            .map(|record| record.unpaid_work.clone())
            .collect::<Vec<_>>()
    };
    let (house_before, farm_before) = (accounts(&fort, house), accounts(&fort, farm));
    let empty = super::super::bigint::Big::default();
    assert!(
        house_before
            .iter()
            .any(|goods| goods.values().any(|sum| *sum != empty))
    );
    fort.turn();
    assert_ne!(accounts(&fort, house), house_before);
    assert_eq!(accounts(&fort, farm), farm_before);

    let mut fresh = fort.place().buildings[house].clone();
    sync_levels(&fort.rules, &mut fresh);
    seed_unpaid_work(
        &fort.rules,
        &fort.place().pops,
        std::slice::from_mut(&mut fresh),
        &quality,
        first_payday,
    )
    .unwrap();
    let fresh: Vec<_> = fresh
        .level_records
        .into_iter()
        .map(|record| record.unpaid_work)
        .collect();
    assert_eq!(accounts(&fort, house), fresh);
}

#[test]
fn owners_food_follows_the_shares_the_turn_changed() {
    // A monastery without clergy belongs to those who work there.
    let rules = rules_with_places(&[("monastery", "monastic_farming", "field_hands", 6)]);
    let mut data = start_data(Some(noble()), 4, 1, 1);
    data.places.get_mut("fort").unwrap().pagan_share_pm = Some(400);
    let mut fort = Fort::new(rules, None, |_| {});
    let (built, _) =
        build_structural_state(&fort.rules, &data, &fort.starts, START, 4, &BTreeMap::new())
            .unwrap();
    let quality = crate::FarmlandQuality::of(&fort.starts[0].land).unwrap();
    let calendar = settled_month(first_payday_for_start(START), START.year, START.month);
    let mut again = built.places[0].clone();
    reckon_owners_food(&fort.rules, &mut again, calendar, &quality).unwrap();
    assert_eq!(
        again.pops, built.places[0].pops,
        "as the builder reckons it"
    );

    fort.state = built;
    // Nobody has worked at the monastery yet, so nobody owns it.
    let house = fort.building("monastery");
    let place = &mut fort.state.places[0];
    for slot in 0..place.pops.len() {
        if matches!(place.pops[slot].kind.as_str(), "labourer" | "peasant") {
            place.buildings[house].employment[slot] = crate::Employment::default();
            place.pops[slot].employment[house] = crate::Employment::default();
        }
    }
    place.buildings[house].heir = None;
    reckon_owners_food(&fort.rules, place, calendar, &quality).unwrap();
    let food_before: Vec<_> = place
        .pops
        .iter()
        .map(|pop| pop.consumption.food_history.clone())
        .collect();
    let shares = food_shares(fort.place()).unwrap();
    fort.turn();
    assert_ne!(food_shares(fort.place()).unwrap(), shares);
    let mut again = fort.place().clone();
    reckon_owners_food(&fort.rules, &mut again, calendar, &quality).unwrap();
    assert_eq!(fort.place().pops, again.pops);
    assert!(
        fort.place()
            .pops
            .iter()
            .zip(&food_before)
            .any(|(pop, food)| pop.consumption.food_history != *food)
    );
}

#[test]
fn the_reports_that_go_out_count_the_final_hands() {
    // Six places, four of which the peasants can take.
    let mut fort = six_field_places(adults(0, 4));
    fort.people("labourer", adults(2, 0));
    let slot = fort.slot("labourer");
    let house = fort.building("monastery");
    let place = &mut fort.state.places[0];
    place.buildings[house].employment[slot] = crate::Employment::default();
    place.pops[slot].employment[house] = crate::Employment::default();
    let line = |state: &[String]| {
        state
            .iter()
            .filter(|line| line.contains("field_hands"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let before = line(&fort.vacancies());
    let vacancies = |count| {
        [format!(
            "fort: building {house} (monastery) job field_hands: {count} vacancies"
        )]
    };
    assert_eq!(before, vacancies(6));
    let people = OpeningPeople::unnamed(4);
    let (handoff, _) = complete_stage_a(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        &people,
        &mut fort.state,
    )
    .unwrap();
    let after = line(&handoff.staffing);
    assert_eq!(after, vacancies(2));
    assert_eq!(handoff.staffing, fort.vacancies());

    // The library's own start gives back the final reports, and no structural one that they replace.
    let (_, structural) = build_structural_state(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    let (state, report, handoff) = starting_state_for_opening(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        handoff.staffing,
        opening_staffing_report(&fort.rules, &state).unwrap()
    );
    let gone: Vec<_> = structural
        .iter()
        .filter(|line| !report.contains(line))
        .collect();
    assert!(!gone.is_empty());
    assert!(handoff.staffing.iter().all(|line| report.contains(line)));
}

#[test]
fn nothing_changes_without_peasants_to_spare_or_without_a_monastery() {
    let mut fort = six_field_places(Population::default());
    let before = fort.state.clone();
    fort.turn();
    assert_eq!(fort.state, before);

    let mut fort = Fort::new(shipped(), Some(noble()), |defaults| {
        defaults.monastery_levels = 0;
        defaults.clergy = 0;
    });
    fort.methods("demesne", &["demesne_farming"]);
    fort.people("peasant", adults(5, 5));
    let before = fort.state.clone();
    assert!(
        fort.vacancies()
            .iter()
            .any(|line| line.contains("field_hands"))
    );
    fort.turn();
    assert_eq!(fort.state, before);
}

#[test]
fn the_opening_rules_have_a_new_version() {
    assert_eq!(OPENING_STOCKS_RULE_VERSION, 13);
}
