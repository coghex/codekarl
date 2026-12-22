//! The accepted interleaved serial walk is the oracle for the new dispatch.

use super::*;
use crate::{
    Employment, PlaceState, SexCounts, conditions, deaths, disease, fixtures, place_death_plan,
    population::{Memberships, Sex},
    trade::{Hands, Job, JobKind},
};
use ck_sim::{Date, GameTime, exact_ratio::ExactRatio};

fn serial_apply(
    rules: &Rules,
    economy: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    enum Staged {
        Events(Box<PlaceState>),
        Quiet(Vec<QuietPop>),
    }
    let date = inputs.when.date().map_err(|_| fail())?;
    let mut staged = Vec::with_capacity(economy.places.len());
    let mut contracts = economy.contracts.clone();
    for place in &economy.places {
        let named = inputs.named.get(&place.id).ok_or_else(fail)?;
        let temperature = *inputs.temperature.get(&place.id).ok_or_else(fail)?;
        let quiet_work =
            crate::place_accidents::quiet(rules, place, named, inputs.seed, inputs.when)?;
        let quiet = if quiet_work {
            quiet_populations(rules, place, named, temperature)?
        } else {
            None
        };
        if let Some(pops) = quiet {
            staged.push(Staged::Quiet(pops));
        } else {
            let mut next = place.clone();
            prepare_place_counters(&mut next, date);
            crate::place_accidents::hour_in_place(
                rules,
                &mut next,
                named,
                inputs.seed,
                inputs.when,
                Some(&mut contracts),
            )?;
            crate::place_deliveries::hour_in_place(rules, &mut next, named, Some(&mut contracts))?;
            place_death_plan::hour_at_temperature_in_place(
                rules,
                &mut next,
                named,
                temperature,
                Some(&mut contracts),
            )?;
            staged.push(Staged::Events(Box::new(next)));
        }
    }
    for (place, changes) in economy.places.iter_mut().zip(staged) {
        match changes {
            Staged::Events(next) => *place = *next,
            Staged::Quiet(pops) => {
                prepare_place_counters(place, date);
                for (pop, change) in place.pops.iter_mut().zip(pops) {
                    pop.delivery_plan = change.delivery;
                    pop.cold_state = change.cold;
                    pop.death_plans = change.deaths;
                }
            }
        }
    }
    economy.contracts = contracts;
    Ok(())
}

fn rules() -> Rules {
    let mut rules = fixtures::herd_rules();
    rules.causes = fixtures::shipped().causes;
    rules.genetics = crate::Genetics::default();
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .truncate(4);
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    rules
}

/// All these fixtures keep their disease and condition rows in sync with
/// the anonymous people at home, excluding named people and away workers.
fn place_with_people(
    rules: &Rules,
    id: &str,
    serial: u64,
    cells: Population,
    home: &Population,
) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    place.id = id.into();
    let pop = &mut place.pops[0];
    pop.id = ck_sim::pop_id(serial);
    pop.cells = cells;
    pop.workers = pop.cells.men.adults + pop.cells.women.adults;
    pop.dependents = pop.cells.men.elders + pop.cells.women.elders;
    let counts = [
        home.men.infants,
        home.women.infants,
        home.men.children,
        home.women.children,
        home.men.adults,
        home.women.adults,
        home.men.disabled,
        home.women.disabled,
        home.men.elders,
        home.women.elders,
    ];
    let members = std::array::from_fn(|cell| {
        let n = counts[cell];
        pop.disease_state.plague[cell] = disease::PlagueCell::new(n, 0, 0, 0);
        Memberships::new(n, vec![vec![n, 0, 0, 0]]).unwrap()
    });
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: std::array::from_fn(|cell| disease::DiseaseCell::new(counts[cell], 0, 0)),
        },
    );
    place_death_plan::opening(rules, &mut place, 12).unwrap();
    place
}

fn elders(n: u64) -> Population {
    let mut population = Population::default();
    population.men.elders = n;
    population
}

fn adults(sex: Sex, n: u64) -> Population {
    let mut population = Population::default();
    match sex {
        Sex::Man => population.men.adults = n,
        Sex::Woman => population.women.adults = n,
    }
    population
}

fn due_death(rules: &Rules, id: &str, serial: u64) -> PlaceState {
    let mut place = place_with_people(rules, id, serial, elders(1), &elders(1));
    let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
    expected[0] = ExactRatio::from(30_000_000);
    place.pops[0].death_plans.cells[8] = Some(
        deaths::DayPlan::new(
            deaths::Ledger::new(rules.causes.cause.len()),
            expected,
            &rules.causes,
        )
        .unwrap(),
    );
    place.pops[0].stock[fixtures::good(rules, "oats")] = 10;
    place
}

fn due_delivery(rules: &Rules) -> (PlaceState, Population) {
    let named = adults(Sex::Woman, 1);
    let mut place = place_with_people(rules, "child", 4, adults(Sex::Woman, 2), &named);
    place.pops[0].delivery_plan.plan_day(24_000_000);
    (place, named)
}

fn accident_with_away_worker(rules: &Rules) -> PlaceState {
    let mut place = place_with_people(rules, "work", 5, adults(Sex::Man, 2), &adults(Sex::Man, 1));
    let building = crate::swap_tests::add_building(rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![crate::away::AwayRow {
                building: Some(u32::try_from(building).unwrap()),
                job: Some("peasant_labour".into()),
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    place
}

fn when(hour: u8) -> GameTime {
    GameTime::from_date(Date {
        year: 768,
        month: 3,
        day: 1,
        hour,
    })
    .unwrap()
}

fn inputs_for(places: &[PlaceState]) -> (BTreeMap<String, Vec<Population>>, BTreeMap<String, i64>) {
    let named = places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![Population::default(); place.pops.len()],
            )
        })
        .collect();
    let temperatures = places
        .iter()
        .map(|place| (place.id.clone(), -100))
        .collect();
    (named, temperatures)
}

fn compare(
    rules: &Rules,
    original: &EconomyState,
    inputs: &Inputs<'_>,
) -> (Result<(), DataError>, EconomyState) {
    let mut serial = original.clone();
    let expected = serial_apply(rules, &mut serial, inputs);
    for threads in [1, 8] {
        let mut actual = original.clone();
        let result = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| apply(rules, &mut actual, inputs));
        assert_eq!(result, expected);
        assert_eq!(actual, serial);
        if result.is_err() {
            assert_eq!(&actual, original);
        }
    }
    if expected.is_err() {
        assert_eq!(&serial, original);
    }
    (expected, serial)
}

#[test]
fn ck635_interleaved_events_and_quiet_places_match_serial_in_both_work_windows() {
    let rules = rules();
    let mut quiet = place_with_people(&rules, "zeta", 1, elders(2), &elders(2));
    quiet.pops[0].demography.prepare_month(768, 2);
    quiet.pops[0].counters.current.deaths = 2;
    quiet.counters.current.deaths = 2;
    let duplicate = place_with_people(&rules, "zeta", 3, elders(9), &elders(9));
    let (delivery, mothers) = due_delivery(&rules);
    let places = vec![
        quiet,
        due_death(&rules, "alpha", 2),
        duplicate,
        delivery,
        accident_with_away_worker(&rules),
        due_death(&rules, "middle", 6),
        fixtures::place(&rules, 0),
    ];
    let (mut named, temperatures) = inputs_for(&places);
    named.insert("child".into(), vec![mothers]);
    let source = EconomyState {
        places,
        next_pop_serial: 7,
        ..EconomyState::default()
    };
    for hour in [5, 12] {
        let inputs = Inputs {
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(hour),
        };
        assert_eq!(
            crate::place_accidents::quiet(
                &rules,
                &source.places[4],
                &named["work"],
                42,
                when(hour)
            )
            .unwrap(),
            hour == 5
        );
        let (result, settled) = compare(&rules, &source, &inputs);
        result.unwrap();
        assert_eq!(settled.places[0].pops[0].counters.last.deaths, 2);
        assert!(settled.places[0].pops[0].cold_state.cold_day > ExactRatio::ZERO);
        assert_eq!(settled.places[0].pops[0].cells.men.elders, 2);
        assert_eq!(settled.places[2].pops[0].cells.men.elders, 9);
        assert!(settled.contracts.estates.contains_key(&ck_sim::pop_id(2)));
        assert!(settled.contracts.estates.contains_key(&ck_sim::pop_id(6)));
        assert_eq!(settled.places[1].pops[0].dependents, 0);
        assert_eq!(settled.places[5].pops[0].dependents, 0);
        assert_eq!(
            settled.places[3].pops[0].demography.current.births.women
                + settled.places[3].pops[0].demography.current.births.men,
            1
        );
        assert_eq!(
            settled.places[4].pops[0].cells.men.adults,
            if hour == 5 { 2 } else { 1 }
        );
        assert_eq!(
            settled.places[4].trade.jobs[0]
                .hands
                .as_ref()
                .unwrap()
                .count,
            1
        );
    }
}

#[test]
fn ck635_earlier_event_failure_beats_later_preparation_and_rolls_back() {
    let rules = rules();
    let after_event = due_death(&rules, "first", 1);
    let mut bad_event = due_death(&rules, "second", 2);
    bad_event.pops[0].death_plans.cells[9] = None;
    let missing = place_with_people(&rules, "third", 3, elders(2), &elders(2));
    for reverse in [false, true] {
        let mut places = vec![after_event.clone(), bad_event.clone(), missing.clone()];
        if reverse {
            places.reverse();
        }
        let (named, mut temperatures) = inputs_for(&places);
        temperatures.remove("third");
        let source = EconomyState {
            places,
            next_pop_serial: 4,
            ..EconomyState::default()
        };
        let inputs = Inputs {
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(12),
        };
        let (result, _) = compare(&rules, &source, &inputs);
        assert_eq!(
            result.unwrap_err().entry,
            if reverse {
                "demography.hour"
            } else {
                "deaths.plan"
            }
        );
    }
    let places = vec![after_event, missing];
    let (mut named, temperatures) = inputs_for(&places);
    named.get_mut("third").unwrap().clear();
    let source = EconomyState {
        places,
        next_pop_serial: 4,
        ..EconomyState::default()
    };
    let inputs = Inputs {
        named: &named,
        temperature: &temperatures,
        seed: 42,
        when: when(12),
    };
    let (result, _) = compare(&rules, &source, &inputs);
    assert!(result.is_err());
}

#[test]
fn ck635_empty_and_singleton_worlds_match_serial() {
    let rules = rules();
    for places in [vec![], vec![due_death(&rules, "only", 1)]] {
        let (named, temperatures) = inputs_for(&places);
        let source = EconomyState {
            places,
            next_pop_serial: 2,
            ..EconomyState::default()
        };
        let inputs = Inputs {
            named: &named,
            temperature: &temperatures,
            seed: 42,
            when: when(12),
        };
        compare(&rules, &source, &inputs).0.unwrap();
    }
}
