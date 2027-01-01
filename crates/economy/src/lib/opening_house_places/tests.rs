use super::*;
use crate::{
    LandCounts, NobleStart, ScenarioEconomy, StartDefaults, build_structural_state,
    complete_stage_a,
    fixtures::shipped,
    food_energy::FoodHistory,
    largest_remainder,
    noble_tests::{pasture, start_data},
    opening_replay::OPENING_STOCKS_RULE_VERSION,
    population::{HireCarry, Stages},
    starting_state_for_opening,
    tests::sync_levels,
};

#[path = "tests/later_kinds.rs"]
mod later_kinds;
#[path = "tests/workshops.rs"]
mod workshops;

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
        state.opening_peasant_reservations = crate::OpeningPeasantReservations::default();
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
        let levels: Vec<_> = methods.iter().map(|&method| (method, 1)).collect();
        self.levels(kind, &levels);
    }

    /// Give a building these levels of the named methods and nothing else.
    fn levels(&mut self, kind: &str, levels: &[(&str, u32)]) {
        let index = self.building(kind);
        let def = self.rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let building = &mut self.state.places[0].buildings[index];
        building.method_levels = def
            .methods
            .iter()
            .map(|method| {
                let level = levels.iter().find(|(id, _)| *id == method.id);
                level.map_or(0, |(_, count)| *count)
            })
            .collect();
        building.levels = building.method_levels.iter().sum();
        building.units = def
            .methods
            .iter()
            .zip(&building.method_levels)
            .map(|(method, &count)| method.size_units * count)
            .sum();
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
        sync_levels(&self.rules, building);
    }

    fn staff(&mut self, building: &str, job: &str, kind: &str, women: u64, men: u64) {
        self.staff_slot(building, job, self.slot(kind), women, men);
    }

    fn staff_slot(&mut self, building: &str, job: &str, slot: usize, women: u64, men: u64) {
        let index = self.building(building);
        let place = &mut self.state.places[0];
        let row = &mut place.buildings[index].employment[slot];
        for (sex, count) in [(Sex::Woman, women), (Sex::Man, men)] {
            assert!(count == 0 || row.add_sex_job(job, sex, count));
        }
        place.pops[slot].employment[index] = row.clone();
    }

    /// Another household of a kind the place has, of another religion, at the end of the list.
    fn second(&mut self, kind: &str, cells: Population) -> usize {
        let culture = self.place().pops[self.slot(kind)].culture.clone();
        let mut pop = make_pop(&self.rules, kind, &culture, "irish_paganism", 0).unwrap();
        pop.id = allocate_pop_id(&mut self.state.next_pop_serial).unwrap();
        pop.workers = cells.workers();
        pop.dependents = cells.dependents();
        pop.cells = cells;
        append_pop(&mut self.state.places[0], pop)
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
        fill_house_places(
            &self.rules,
            &self.data,
            &self.starts,
            START,
            &people,
            &mut self.state,
        )
        .unwrap();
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
    // No monk is free for the fields.
    fort.people("clergy", adults(0, 1));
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
    // The builder's forecasts were for that hiring alone.
    assert!(fort.place().opening_food.is_empty());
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
        .iter()
        .map(|record| record.unpaid_work.clone())
        .collect();
    assert_eq!(accounts(&fort, house), fresh);
}

/// What each household is forecast to eat of these buildings' years, by the shares that hold now.
fn shared_out(place: &PlaceState, forecasts: &[(usize, u64)], kcal: u64) -> Vec<FoodHistory> {
    let mut yearly = vec![0; place.pops.len()];
    let shares = food_shares(place).unwrap();
    for (building, units) in forecasts {
        let (_, owners) = shares.iter().find(|(index, _)| index == building).unwrap();
        for (total, part) in yearly
            .iter_mut()
            .zip(largest_remainder(*units, owners).unwrap())
        {
            *total += part * kcal;
        }
    }
    yearly.into_iter().map(FoodHistory::seeded).collect()
}

fn histories(place: &PlaceState) -> Vec<FoodHistory> {
    let pops = place.pops.iter();
    pops.map(|pop| pop.consumption.food_history.clone())
        .collect()
}

#[test]
fn each_buildings_own_year_follows_the_shares_the_turn_changed() {
    // A monastery without clergy belongs to those who work there.
    let rules = rules_with_places(&[("monastery", "monastic_farming", "field_hands", 6)]);
    let mut data = start_data(Some(noble()), 4, 1, 1);
    data.places.get_mut("fort").unwrap().pagan_share_pm = Some(400);
    let mut fort = Fort::new(rules, None, |_| {});
    let (built, _) =
        build_structural_state(&fort.rules, &data, &fort.starts, START, 4, &BTreeMap::new())
            .unwrap();
    fort.state = built;
    let (house, farm) = (fort.building("monastery"), fort.building("farm"));
    let place = &mut fort.state.places[0];
    let of_builder = place.opening_food.iter().map(|(building, _)| *building);
    let of_builder = of_builder.collect::<BTreeSet<_>>();
    assert!(of_builder.contains(&house) && of_builder.contains(&farm));
    // Nobody has worked at the monastery yet, so nobody owns it.
    for slot in 0..place.pops.len() {
        if matches!(place.pops[slot].kind.as_str(), "labourer" | "peasant") {
            place.buildings[house].employment[slot] = crate::Employment::default();
            place.pops[slot].employment[house] = crate::Employment::default();
        }
    }
    place.buildings[house].heir = None;
    // Both had the same catch. The house's curer worked and lost a fifth of its calories, and the farm's found no salt.
    let forecasts = [(house, 80_000), (farm, 100_000)];
    let fish = |units: u64| BTreeMap::from([("white_fish".to_owned(), units)]);
    place.opening_food = forecasts
        .map(|(building, units)| (building, fish(units)))
        .into();
    let shares = food_shares(place).unwrap();
    fort.turn();
    let place = fort.place();
    let now = food_shares(place).unwrap();
    assert_ne!(now, shares);
    let owners = |index: usize| {
        let (_, owners) = now.iter().find(|(building, _)| *building == index).unwrap();
        let owners = owners.iter().enumerate().filter(|(_, share)| **share > 0);
        owners.map(|(slot, _)| slot).collect::<BTreeSet<_>>()
    };
    assert!(!owners(house).is_empty() && owners(house) != owners(farm));
    let goods = &fort.rules.goods;
    let kcal = goods
        .iter()
        .find(|good| good.id == "white_fish")
        .unwrap()
        .kcal;
    assert_eq!(histories(place), shared_out(place, &forecasts, kcal));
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

/// A seat without a monastery whose demesne has these levels. Of the nobles two women and two men are grown and named.
fn seat(levels: &[(&str, u32)], labourers: Population) -> (Fort, NamedPeople) {
    let mut fort = Fort::new(shipped(), Some(noble()), |defaults| {
        defaults.monastery_levels = 0;
        defaults.clergy = 0;
    });
    fort.levels("demesne", levels);
    fort.people("noble", adults(2, 2));
    fort.people("labourer", labourers);
    let mut named = vec![Population::default(); fort.place().pops.len()];
    named[fort.slot("noble")] = adults(2, 2);
    (fort, BTreeMap::from([("fort".to_owned(), named)]))
}

/// The turn with these named people, after which `stewards` more women and men of a kind are stewards and every other post is held as
/// before.
fn stewards_after(fort: &mut Fort, named: &NamedPeople, kind: &str, women: u64, men: u64) {
    let before = fort.state.clone();
    let people = OpeningPeople { seed: 4, named };
    fill_house_places(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        &people,
        &mut fort.state,
    )
    .unwrap();
    let after = std::mem::replace(&mut fort.state, before);
    fort.staff("demesne", "steward", kind, women, men);
    let (expected, place) = (fort.place(), &after.places[0]);
    assert_eq!(place.pops.len(), expected.pops.len());
    for (pop, expected) in place.pops.iter().zip(&expected.pops) {
        assert_eq!(pop.employment, expected.employment);
        assert_eq!(pop.id, expected.id);
    }
    for (building, expected) in place.buildings.iter().zip(&expected.buildings) {
        assert_eq!(building.employment, expected.employment);
    }
    fort.state = after;
    assert!(!fort.vacancies().iter().any(|line| line.contains("steward")));
}

#[test]
fn a_labourer_without_work_takes_the_stewards_place() {
    let (mut fort, named) = seat(&[("demesne_farming", 1)], adults(1, 4));
    fort.staff("demesne", "field_hands", "labourer", 0, 4);
    let heads = fort.heads();
    let demesne = fort.building("demesne");
    let quality = crate::FarmlandQuality::of(&fort.starts[0].land).unwrap();
    let seeded = |fort: &Fort| {
        let mut fresh = fort.place().buildings[demesne].clone();
        sync_levels(&fort.rules, &mut fresh);
        let first_payday = first_payday_for_start(START);
        let pops = &fort.place().pops;
        seed_unpaid_work(
            &fort.rules,
            pops,
            std::slice::from_mut(&mut fresh),
            &quality,
            first_payday,
        )
        .unwrap();
        fresh.level_records
    };
    let before = seeded(&fort);
    fort.state.places[0].buildings[demesne].level_records = before.clone();
    stewards_after(&mut fort, &named, "labourer", 1, 0);
    assert_eq!(fort.cells("labourer"), &adults(1, 4));
    assert_eq!(fort.heads(), heads);
    // A steward alone changes what the fields will give, so their work is reckoned again.
    let after = &fort.place().buildings[demesne].level_records;
    assert_ne!(*after, before);
    assert_eq!(*after, seeded(&fort));
}

#[test]
fn a_labourer_household_at_work_gets_one_worker_more() {
    let levels = [
        ("demesne_farming", 1),
        ("cattle_herding", 2),
        ("milking", 1),
    ];
    // Five men and four women, all at work, and five who are not grown up or able, one of them a named boy.
    let mut boy = Population::default();
    boy.men.children = 1;
    let cells = |workers, dependents| {
        Population::opening_with_named(workers, dependents, false, &boy).unwrap()
    };
    let (mut fort, mut named) = seat(&levels, cells(9, 5));
    let slot = fort.slot("labourer");
    named.get_mut("fort").unwrap()[slot] = boy.clone();
    fort.staff("demesne", "field_hands", "labourer", 0, 4);
    fort.staff("demesne", "herder", "labourer", 2, 1);
    fort.staff("demesne", "milkers", "labourer", 2, 0);
    stewards_after(&mut fort, &named, "labourer", 1, 0);
    assert_eq!(labourer_household_heads(&fort.rules, 10).unwrap(), 16);
    assert_eq!(fort.cells("labourer"), &cells(10, 6));
    let pop = &fort.place().pops[slot];
    assert_eq!((pop.workers, pop.dependents), (10, 6));
}

#[test]
fn a_household_grows_by_a_worker_for_each_empty_stewards_place() {
    let levels = [
        ("demesne_farming", 2),
        ("cattle_herding", 4),
        ("milking", 4),
    ];
    let (mut fort, named) = seat(&levels, Population::opening(24, 15, false));
    fort.staff("demesne", "field_hands", "labourer", 0, 8);
    fort.staff("demesne", "herder", "labourer", 4, 4);
    fort.staff("demesne", "milkers", "labourer", 8, 0);
    stewards_after(&mut fort, &named, "labourer", 1, 1);
    let pop = &fort.place().pops[fort.slot("labourer")];
    assert_eq!((pop.workers, pop.dependents), (26, 16));
    assert_eq!(pop.cells, Population::opening(26, 16, false));
}

#[test]
fn a_household_whose_named_people_lost_all_work_there_still_grows() {
    // Every grown labourer has a name, so none of them is at work any more.
    let named_labourers = adults(3, 4);
    let cells =
        |workers| Population::opening_with_named(workers, 4, false, &named_labourers).unwrap();
    let (mut fort, mut named) = seat(&[("demesne_farming", 1)], cells(7));
    let slot = fort.slot("labourer");
    named.get_mut("fort").unwrap()[slot] = named_labourers.clone();
    // The one person without a name is a man.
    stewards_after(&mut fort, &named, "labourer", 0, 1);
    assert_eq!(labourer_household_heads(&fort.rules, 8).unwrap(), 12);
    assert_eq!(fort.cells("labourer"), &cells(8));
    let pop = &fort.place().pops[slot];
    assert_eq!((pop.workers, pop.dependents), (8, 4));
    assert!(pop.cells.without(&named_labourers).is_some());
    let vacancies = fort.vacancies();
    assert!(
        vacancies
            .iter()
            .any(|line| line.contains("field_hands: 4 vacancies"))
    );
}

#[test]
fn a_noble_without_a_name_goes_before_a_labourer() {
    // The free labourer is a woman, and then a man, whom the job would call before the noblewoman if all were asked at once.
    for labourers in [adults(1, 4), adults(0, 5)] {
        let (mut fort, named) = seat(&[("demesne_farming", 1)], labourers.clone());
        fort.people("noble", adults(3, 2));
        fort.staff("demesne", "field_hands", "labourer", 0, 4);
        stewards_after(&mut fort, &named, "noble", 1, 0);
        assert_eq!(fort.cells("labourer"), &labourers);
    }
}

#[test]
fn a_start_whose_list_names_nobody_offers_no_stewards_place() {
    let (mut fort, mut named) = seat(&[("demesne_farming", 1)], adults(1, 4));
    named.get_mut("fort").unwrap().fill(Population::default());
    let before = fort.state.clone();
    let people = OpeningPeople {
        seed: 4,
        named: &named,
    };
    fill_house_places(
        &fort.rules,
        &fort.data,
        &fort.starts,
        START,
        &people,
        &mut fort.state,
    )
    .unwrap();
    assert_eq!(fort.state, before);
}

#[test]
fn ck745_an_estate_takes_peasants_from_the_household_with_most_of_them_idle() {
    let rules = rules_with_places(&[("monastery", "monastic_farming", "field_hands", 20)]);
    let mut fort = Fort::new(rules, None, |_| {});
    fort.methods("monastery", &["monastic_farming"]);
    fort.staff("monastery", "prior", "clergy", 0, 1);
    // Ten of the first household's hundred men have no work, and thirty of the second's.
    fort.people("peasant", adults(0, 100));
    fort.staff("farm", "peasant_labour", "peasant", 0, 90);
    let second = fort.second("peasant", adults(0, 100));
    fort.staff_slot("farm", "peasant_labour", second, 0, 70);
    let heads = fort.heads();
    let old = fort.place().pops.len();
    fort.turn();

    // All twenty are the second's. They are of its religion, so they set up a household of their own.
    assert_eq!(fort.cells("peasant"), &adults(0, 100));
    let place = fort.place();
    assert_eq!(place.pops.len(), old + 1);
    let joined = &place.pops[old];
    assert_eq!(
        (joined.kind.as_str(), &joined.religion),
        ("labourer", &place.pops[second].religion)
    );
    let monastery = &place.buildings[fort.building("monastery")];
    let hands = |slot: usize| monastery.employment[slot].sex_jobs.get("field_hands");
    assert_eq!(hands(old).map(|counts| counts.men), Some(20));
    assert!((0..old).all(|slot| hands(slot).is_none()));
    assert_eq!(fort.heads(), heads);
}

#[test]
fn ck745_a_manager_comes_from_the_household_with_most_of_its_people_idle() {
    let (mut fort, named) = seat(&[("demesne_farming", 1)], adults(0, 10));
    fort.staff("farm", "peasant_labour", "labourer", 0, 9);
    let second = fort.second("labourer", adults(0, 10));
    fort.staff_slot("farm", "peasant_labour", second, 0, 7);
    let named = &named["fort"];
    let hired = hire_managers(&fort.rules, &mut fort.state.places[0], named).unwrap();
    let demesne = fort.building("demesne");
    assert_eq!(hired, BTreeSet::from([demesne]));
    let employment = &fort.place().buildings[demesne].employment;
    let stewards: Vec<_> = (0..employment.len())
        .filter(|&slot| employment[slot].sex_jobs.contains_key("steward"))
        .collect();
    assert_eq!(stewards, [second]);
}

#[test]
fn the_opening_rules_have_a_new_version() {
    assert_eq!(OPENING_STOCKS_RULE_VERSION, 45);
}
