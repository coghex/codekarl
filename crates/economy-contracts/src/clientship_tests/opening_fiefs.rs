//! The cattle a household keeps at the start are its fief (CK-708).

use super::*;

const START: Date = Date {
    year: 768,
    month: 10,
    day: 9,
    hour: 12,
};

fn scenario(entries: Vec<OpeningContract>) -> ScenarioEconomy {
    let mut data = fixtures::shipped_scenario();
    data.opening_contracts = entries;
    data
}

fn entry(kind: &str, made: &str) -> OpeningContract {
    OpeningContract {
        place: "seat".into(),
        kind: kind.into(),
        lord: "noble".into(),
        client: "peasant".into(),
        made: made.into(),
        good: (kind == "loan").then(|| "oats".into()),
        amount: (kind == "loan").then_some(40),
    }
}

/// A noble and a peasant household whose farm keeps `cattle`; with `shared`, two households of the
/// same size own it half and half.
fn world(rules: &Rules, people: u64, cattle: u64, credit: u16, shared: bool) -> EconomyState {
    let mut state = obligations::clientship_world(rules, "mumu", "mumu", people, 0, credit);
    let place = &mut state.places[0];
    place.buildings[1].herds[species_index(rules, "cattle")] = cattle;
    if shared {
        let mut pop = place.pops[0].clone();
        pop.id = ck_sim::pop_id(3);
        place.buildings[0].employment.push(Employment::default());
        let own = place.buildings[1].employment[0].clone();
        place.buildings[1].employment.push(own);
        state
            .contracts
            .credit
            .insert(pop.id, Credit::new(credit).unwrap());
        place.pops.push(pop);
    }
    state.waters.seed = 42;
    state
}

fn heads(rules: &Rules, record: &Contract) -> u64 {
    let herd = Resource::Herd(u32::try_from(species_index(rules, "cattle")).unwrap());
    assert_eq!(
        record.directions[0].initial[&herd],
        record.directions[1].final_payment[&herd]
    );
    record.directions[1].final_payment[&herd]
}

fn records(state: &EconomyState) -> Vec<&Contract> {
    state.contracts.records.values().collect()
}

#[test]
fn a_household_beside_a_lord_holds_its_cattle_in_the_lightest_grade_it_may() {
    let rules = fixtures::shipped();
    let data = scenario(Vec::new());
    for (people, cattle, credit, expected) in [
        (80, 18, 400, Some(("free_clientship", 18))),
        (80, 18, 280, Some(("base_clientship", 18))),
        (80, 18, 190, None),
        (20, 18, 400, Some(("free_clientship", 10))),
        (80, 0, 400, None),
    ] {
        let mut state = world(&rules, people, cattle, credit, false);
        let places = state.places.clone();
        clientship::record_opening_contracts(&rules, &data, &mut state, START).unwrap();
        assert_eq!(state.places, places, "nothing moves");
        let Some((kind, fief)) = expected else {
            assert!(state.contracts.records.is_empty());
            continue;
        };
        let [record] = records(&state)[..] else {
            panic!("one contract");
        };
        assert_eq!(record.kind, kind);
        assert_eq!(heads(&rules, record), fief);
        assert_eq!(record.parties, [ck_sim::pop_id(2), ck_sim::pop_id(1)]);
        let kind = rules
            .contract_kinds
            .iter()
            .find(|item| item.id == kind)
            .unwrap();
        assert_eq!(i64::from(record.directions[1].rate_pm), kind.rate_pm);
        let render = build_render_bundle(&rules, &places[0], kind, fief, false).unwrap();
        for item in render.iter() {
            let term = &record.directions[1].term[&item.resource];
            assert_eq!(term.base_millionths, item.value.base_millionths);
            assert_eq!(term.arrears, 0);
        }
        assert_eq!(record.schedule.next_due_date(), Some(date(768, 11, 1)));
    }

    // No lord with people, or a culture no kind fits.
    let mut state = world(&rules, 80, 18, 400, false);
    set_pop_people(&mut state.places[0].pops[1], 0, 0);
    clientship::record_opening_contracts(&rules, &data, &mut state, START).unwrap();
    assert!(state.contracts.records.is_empty());
    let mut state = world(&rules, 80, 18, 400, false);
    state.places[0].pops[0].culture = "northumbrian".to_owned();
    clientship::record_opening_contracts(&rules, &data, &mut state, START).unwrap();
    assert!(state.contracts.records.is_empty());
}

#[test]
fn a_named_household_and_its_neighbour_each_hold_their_half_of_one_herd() {
    let rules = fixtures::shipped();
    let data = scenario(vec![entry("base_clientship", "764-03-01")]);
    for cattle in [32, 33] {
        let mut state = world(&rules, 500, cattle, 400, true);
        clientship::record_opening_contracts(&rules, &data, &mut state, START).unwrap();
        let [named, own] = records(&state)[..] else {
            panic!("two contracts");
        };
        assert_eq!(named.parties, [ck_sim::pop_id(2), ck_sim::pop_id(1)]);
        assert_eq!(named.kind, "base_clientship");
        assert_eq!(
            named.start,
            GameTime::from_date(date(764, 3, 1)).unwrap().hours()
        );
        assert_eq!(named.schedule.periods_paid(), 55);
        assert_eq!(own.parties, [ck_sim::pop_id(2), ck_sim::pop_id(3)]);
        assert_eq!(own.kind, "free_clientship");
        assert_eq!((heads(&rules, named), heads(&rules, own)), (16, 16));
    }
}

#[test]
fn a_named_client_needs_cattle_and_one_name_and_a_loan_stands_apart() {
    let rules = fixtures::shipped();
    let mut state = world(&rules, 80, 18, 400, false);
    let twice = scenario(vec![
        entry("base_clientship", "764-03-01"),
        entry("free_clientship", "766-03-01"),
    ]);
    let error = clientship::record_opening_contracts(&rules, &twice, &mut state, START)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("opening_contracts[0]") && error.contains("opening_contracts[1]"),
        "{error}"
    );

    let mut state = world(&rules, 80, 0, 400, false);
    let named = scenario(vec![entry("base_clientship", "764-03-01")]);
    let error = clientship::record_opening_contracts(&rules, &named, &mut state, START)
        .unwrap_err()
        .to_string();
    assert!(error.contains("opening_contracts[0]"), "{error}");

    // A named entry holds whatever the credit; a loan leaves its borrower a clientship of its own.
    let mut state = world(&rules, 80, 18, 100, false);
    clientship::record_opening_contracts(&rules, &named, &mut state, START).unwrap();
    assert_eq!(records(&state)[0].kind, "base_clientship");
    let mut state = world(&rules, 80, 18, 400, false);
    let loan = scenario(vec![entry("loan", "768-04-01")]);
    clientship::record_opening_contracts(&rules, &loan, &mut state, START).unwrap();
    let [loan, own] = records(&state)[..] else {
        panic!("two contracts");
    };
    let oats = Resource::Good(u32::try_from(good_index(&rules, "oats")).unwrap());
    assert_eq!(loan.kind, "loan");
    assert_eq!(loan.schedule.periods_paid(), 6);
    assert_eq!(loan.directions[0].principal[&oats].millionths, 40_000_000);
    assert_eq!(
        (own.kind.as_str(), heads(&rules, own)),
        ("free_clientship", 18)
    );
    assert_eq!(own.parties[1], loan.parties[1]);
}

#[test]
fn seeded_days_are_firsts_of_the_months_before_the_start() {
    let rules = fixtures::shipped();
    let data = scenario(Vec::new());
    let days = |seed: u64, start: Date| -> Vec<Date> {
        let mut found = Vec::new();
        for place in 0..40 {
            let mut state = world(&rules, 80, 18, 400, false);
            state.places[0].id = format!("seat_{place}");
            state.waters.seed = seed;
            clientship::record_opening_contracts(&rules, &data, &mut state, start).unwrap();
            let record = records(&state)[0].clone();
            let next = record.schedule.next_due_date().unwrap();
            assert!((next.year, next.month, next.day) > (start.year, start.month, start.day));
            found.push(GameTime::from_hours(record.start).date().unwrap());
        }
        found
    };
    let first = days(1, START);
    assert_eq!(first, days(1, START));
    assert_ne!(first, days(2, START));
    let month = |day: &Date| u32::from(day.year) * 12 + u32::from(day.month);
    for made in &first {
        assert_eq!(made.day, 1);
        assert!((1..=83).contains(&(month(&START) - month(made))));
    }
    assert!(
        first
            .iter()
            .map(month)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 20,
        "the contracts end one after another"
    );

    let march = days(1, date(1, 3, 9));
    assert!(
        march
            .iter()
            .all(|made| made.year == 1 && made.month < 3 && made.day == 1)
    );
    assert!(march.iter().any(|made| made.month == 1) && march.iter().any(|made| made.month == 2));
    assert!(
        days(1, date(1, 1, 9))
            .iter()
            .all(|made| (made.year, made.month, made.day) == (1, 1, 1))
    );
}
