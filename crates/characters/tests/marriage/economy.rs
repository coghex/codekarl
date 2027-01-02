//! Economy ledger integration and deterministic marriage wishes.

use super::*;
use ck_economy_trade::{TradeOrders as _, validate_trade_state_at};

// --- Through the economy ----------------------------------------------------------------------------------------------------

fn pop(workers: u64, dependents: u64, mean: i64) -> PopState {
    let mut genetics = PopGenetics::default();
    genetics.mean[0] = mean;
    genetics.paternal.insert("p".to_owned(), 1000);
    genetics.maternal.insert("m".to_owned(), 1000);
    PopState {
        delivery_plan: ck_economy::births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: ck_economy::population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: ck_economy::weight::CellWeights::default(),
        cold_state: ck_economy::cold::ColdState::default(),
        clothing_state:
            ck_economy::internal::consumption::state_records::body::ClothingState::default(),
        disease_state: ck_economy::disease::DiseaseStates::default(),
        death_plans: ck_economy::deaths::DeathPlans::default(),
        demography: ck_economy::deaths::DemographyCounters::default(),
        cells: ck_economy::population::Population::opening(workers, dependents, false),
        id: 0,
        kind: "noble".to_owned(),
        culture: "ulaid".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers,
        dependents,
        employment: Vec::new(),
        stock: Vec::new(),
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics,
        pending_births: 0,
        pending_deaths: 0,
    }
}

fn place(id: &str, pop: PopState) -> PlaceState {
    PlaceState {
        month_food_reference: None,
        market: ck_economy::good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: ck_economy::internal::production::state_records::supply::Cache::default(),
        supply_year: 768,
        now: GameTime::from_hours(24),
        id: id.to_owned(),
        pops: vec![pop],
        buildings: Vec::new(),
        prices_milli: Vec::new(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: Vec::new(),
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: ck_economy::PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::default(),
        trade: PlaceTrade::default(),
        security: ck_economy::security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: ck_economy::food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    }
}

fn economy(source: PopState, destination: PopState) -> EconomyState {
    EconomyState {
        supper: ck_economy::SupperState::default(),
        contracts: ck_economy::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: ck_economy::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
        places: vec![place("a", destination), place("b", source)],
        trade: TradeCounters::default(),
    }
}

fn heads_in(state: &EconomyState, index: usize) -> (u64, u64) {
    (
        state.places[index].pops[0].workers,
        state.places[index].pops[0].dependents,
    )
}

#[test]
fn a_marriage_through_the_economy_moves_the_wifes_worker_head_and_blends_the_genetics() {
    let mut state = economy(pop(5, 2, 8000), pop(3, 1, 2000));
    let source = state.places[1].pops[0].genetics.clone();
    let mut expected = state.places[0].pops[0].genetics.clone();
    expected.blend(4, &source, 1).expect("blend");
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    let mut env = Env::new("economy");
    {
        let ledger = Ledger::new(&mut state);
        store
            .arrange_marriage(
                &mut world(quiet(), &rules().lifecycle, &mut env, &ledger, 7),
                1,
                2,
                today(),
            )
            .expect("marriage");
    }
    assert_eq!(get(&store, 2).pop, locator("a"));
    // The adult wife's worker head moved, unemployed; no death and no birth was counted; the destination's genetics blended.
    assert_eq!((heads_in(&state, 0), heads_in(&state, 1)), ((4, 1), (4, 2)));
    assert_eq!(state.places[0].pops[0].genetics, expected);
    for index in 0..2 {
        assert_eq!(state.places[index].pops[0].pending_deaths, 0);
        assert_eq!(state.places[index].pops[0].pending_births, 0);
    }
}

#[test]
fn a_marriageable_minor_bride_moves_her_child_cell() {
    // A bride of 12 is a child, even if the old aggregate cohort rule would have taken a worker.
    let mut state = economy(pop(0, 1, 8000), pop(1, 0, 2000));
    state.places[1].pops[0].cells = ck_economy::population::Population {
        women: ck_economy::population::Stages {
            children: 1,
            ..ck_economy::population::Stages::default()
        },
        ..ck_economy::population::Population::default()
    };
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 12, "b")]);
    let mut env = Env::new("economy-minor");
    let ledger = Ledger::new(&mut state);
    let wedding = store.arrange_marriage(
        &mut World {
            rules: quiet(),
            personality: &rules().personality,
            genetics: &rules().genetics,
            lifecycle: &rules().lifecycle,
            seed: 7,
            populations: &ledger,
            archive: &mut env.archive,
            logs: &mut env.logs,
        },
        1,
        2,
        today(),
    );
    wedding.expect("marriage");
    assert!(married(&store, 1, 2));
    assert_eq!((heads_in(&state, 0), heads_in(&state, 1)), ((1, 1), (0, 0)));
}

#[test]
fn a_source_that_cannot_write_the_pops_refuses_a_marriage_between_two_pops_but_not_within_one() {
    // The economy through a shared reference has spare heads at both ends but cannot move one: the wedding is refused whole, with
    // nothing changed, rather than committed with the pops' counts and genetics left as they were.
    let state = economy(pop(5, 2, 8000), pop(3, 1, 2000));
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    let before = bytes(&store);
    let mut env = Env::new("read-only");
    let error = store
        .arrange_marriage(
            &mut world(quiet(), &rules().lifecycle, &mut env, &state, 7),
            1,
            2,
            today(),
        )
        .expect_err("refused");
    assert!(matches!(
        error,
        EventError::Rules(ck_characters::Error::Lifecycle)
    ));
    assert_eq!(bytes(&store), before);
    assert_eq!((heads_in(&state, 0), heads_in(&state, 1)), ((3, 1), (5, 2)));
    // Two people of one pop have no head to move: they marry.
    let mut together = store_of(vec![man(1, 25, "a"), woman(2, 20, "a")]);
    together
        .arrange_marriage(
            &mut world(quiet(), &rules().lifecycle, &mut env, &state, 7),
            1,
            2,
            today(),
        )
        .expect("marriage");
    assert!(married(&together, 1, 2));
    // A bare head-count function cannot write either.
    let counts = |_: &PopLocator| Some(100_u64);
    let mut apart = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    let error = apart
        .arrange_marriage(
            &mut world(quiet(), &rules().lifecycle, &mut env, &counts, 7),
            1,
            2,
            today(),
        )
        .expect_err("refused");
    assert!(matches!(
        error,
        EventError::Rules(ck_characters::Error::Lifecycle)
    ));
}

/// The goods of those who move, where nobody does.
#[derive(Debug)]
struct NobodyMoves;

impl ck_economy::MovedAssets for NobodyMoves {
    fn carry_last_person_assets(
        &self,
        _: &mut EconomyState,
        _: &Rules,
        _: (&str, usize),
        _: (&str, usize),
        _: ck_economy::staged_assets::Snapshot,
    ) -> Result<(), ck_economy::DataError> {
        unreachable!("a death moves nobody")
    }

    fn carry_unfinished_load(
        &self,
        _: &mut EconomyState,
        _: &Rules,
        _: (&str, usize),
        _: (&str, usize),
        _: u64,
    ) -> Result<(), ck_economy::DataError> {
        unreachable!("a death moves nobody")
    }
}

#[test]
fn a_ledger_with_rules_ends_the_waiting_jobs_of_a_pop_whose_last_character_dies() {
    let rules = ck_economy::fixtures::shipped();
    let mut home = ck_economy::fixtures::place(&rules, 1);
    let man = ck_economy::population::PersonCell {
        sex: ck_economy::population::Sex::Man,
        stage: ck_economy::population::Stage::Adult,
        childhood_mark: false,
    };
    home.pops[0].cells = ck_economy::population::Population::default();
    assert!(home.pops[0].cells.add_person(man));
    home.pops[0].workers = 1;
    home.pops[0].dependents = 0;
    home.pops[0].stock.fill(100);
    let stock = home.pops[0].stock.clone();
    let locator = locator(&home.id);
    let mut state = ck_economy::fixtures::world(vec![home]);
    state.order_build(&rules, 0, 0, "hand_cart", 0).unwrap();
    assert_ne!(state.places[0].pops[0].stock, stock, "the job holds goods");
    validate_trade_state_at(&rules, &state, 0).unwrap();
    Ledger::new(&mut state)
        .with_economy_rules(&rules, &NobodyMoves)
        .remove_head_person(&locator, false, man, "age")
        .unwrap();
    assert!(state.places[0].trade.jobs.is_empty());
    assert_eq!(state.places[0].pops[0].stock, stock);
    validate_trade_state_at(&rules, &state, 0).unwrap();
}

#[test]
fn the_ledger_knows_the_distances_of_the_nearby_places_it_was_given() {
    let nearby: BTreeMap<String, Vec<NearbyPlace>> = BTreeMap::from([(
        "a".to_owned(),
        vec![NearbyPlace {
            id: "b".to_owned(),
            distance_m: 42_000,
        }],
    )]);
    let mut state = economy(pop(5, 2, 8000), pop(3, 1, 2000));
    let ledger = Ledger::with_nearby(&mut state, &nearby);
    assert_eq!(
        ledger.distance_m(&locator("a"), &locator("b")),
        Some(42_000)
    );
    assert_eq!(ledger.distance_m(&locator("a"), &locator("a")), Some(0));
    // Not listed (the reverse direction is its own entry), or no such place.
    assert_eq!(ledger.distance_m(&locator("b"), &locator("a")), None);
    assert_eq!(ledger.distance_m(&locator("a"), &locator("nowhere")), None);
    let bare = Ledger::new(&mut state);
    assert_eq!(bare.distance_m(&locator("a"), &locator("b")), None);
    assert_eq!(bare.distance_m(&locator("b"), &locator("b")), Some(0));
}

// --- Determinism ------------------------------------------------------------------------------------------------------------

#[test]
fn a_year_of_wishes_is_deterministic_under_the_seed_and_every_marriage_is_whole() {
    let lifecycle = &eager();
    // Twelve men of 20 to 31 and twelve women, half of them a place away, all with a birthday on the day: every wish is certain.
    let start = || {
        let mut all = Vec::new();
        for n in 0..12_u16 {
            all.push(seeker(1 + u64::from(n), 20 + n, "a", Sex::Male));
            all.push(person(
                100 + u64::from(n),
                date(748 - n, 3, 3),
                if n % 2 == 0 { "a" } else { "n" },
                Sex::Female,
            ));
        }
        all
    };
    let run = |seed: u64| {
        let pops = map().with_heads("a", 1000).with_heads("n", 1000);
        let mut store = store_of(start());
        let mut env = Env::new("year");
        store
            .run_birthdays(
                &mut world(quiet(), lifecycle, &mut env, &pops, seed),
                today(),
            )
            .expect("birthdays");
        (store, pops)
    };
    let mut marriages = 0;
    for seed in 0..6 {
        let ((first, pops), (again, _)) = (run(seed), run(seed));
        // The same seed, the same year.
        assert_eq!(bytes(&first), bytes(&again), "seed {seed}");
        for c in first.iter() {
            for spouse in &c.spouses {
                // Reciprocal, one spouse each, and the wife in her husband's pop with his house.
                let other = get(&first, *spouse);
                assert!(other.spouses.contains(&c.id));
                assert_eq!((c.spouses.len(), other.spouses.len()), (1, 1));
                if c.sex == Sex::Female {
                    assert_eq!(c.pop, other.pop);
                    assert_eq!(c.life.house, other.life.house);
                }
                marriages += 1;
            }
        }
        // Each marriage across places moved one head, and heads agree with characters.
        for place in ["a", "n"] {
            let held = u64::try_from(first.pop_count(&locator(place))).expect("count");
            assert!(pops.heads_of(place) >= held, "seed {seed} {place}");
        }
    }
    assert!(marriages > 0, "no marriage in any seed");
}

#[test]
fn indexed_ledger_reads_current_slots_after_safety_net_and_head_moves() {
    let mut state = economy(pop(5, 2, 8000), pop(3, 1, 2000));
    let ledger = Ledger::new(&mut state).with_start_safety_net();
    let a = locator("a");
    let b = locator("b");
    assert_eq!(ledger.heads(&a), Some(4));
    assert_eq!(ledger.heads(&b), Some(7));
    assert!(ledger.make_room(&a).unwrap());
    assert_eq!(ledger.heads(&a), Some(5));
    ledger.move_head(&b, &a, false).unwrap();
    assert_eq!(ledger.heads(&a), Some(6));
    assert_eq!(ledger.heads(&b), Some(6));
    assert_eq!(ledger.kind(&a).as_deref(), Some("noble"));
}
