//! Whole-day clientship hospitality tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::opening::seasonal_accounts;
use ck_economy::population::{Population, Sex};
use contracts::{
    BundleItem, Contract, ContractBook, Credit, Direction, OrderedBundle, Period, Resource,
    Schedule, TermCarry, TermItem,
};

use super::*;

fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

fn good_index(rules: &Rules, id: &str) -> usize {
    rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .expect("good exists")
}

fn set_pop_people(pop: &mut PopState, men: u64, women: u64) {
    pop.cells = Population::default();
    pop.cells.men.adults = men;
    pop.cells.women.adults = women;
    pop.workers = men + women;
    pop.dependents = 0;
    pop.disease_state = disease::DiseaseStates::default();
    pop.condition_states = None;
}

fn make_building(
    rules: &Rules,
    kind: &str,
    method_levels: &[u32],
    pop_count: usize,
    herds: Vec<u64>,
) -> BuildingState {
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .expect("building kind exists");
    let mut records = Vec::new();
    let mut next_number = 1_u32;
    for (method, &count) in method_levels.iter().enumerate() {
        for _ in 0..count {
            records.push(LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                weight_pm: 1000,
                boat: None,
                boat_wear: boat_wear::BoatWear::default(),
                number: next_number,
                method: u32::try_from(method).expect("method fits"),
                ground: Some("pasture".to_owned()),
                paused: false,
                paydays: MATURE_PAYDAYS,
                paydays_at_pause: None,
                paused_month: None,
                upkeep_year: BTreeMap::new(),
                shear_month: upkeep::ShearMonth::default(),
                unpaid_work: seasonal_accounts(rules, def, &def.methods[method]),
                unpaid_month: BTreeMap::new(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
            });
            next_number += 1;
        }
    }
    let levels: u32 = method_levels.iter().sum();
    let units: u32 = method_levels
        .iter()
        .zip(&def.methods)
        .map(|(&count, method)| count * method.size_units)
        .sum();
    let (suitability, grazing) = derive_level_sums(rules, def, &records).expect("derive sums");
    BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: WorkersPart::default(),
        digging: Digging::default(),
        storage: None,
        owner_type: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: LocalTools::default(),
        heir: None,
        opening_owner: None,
        abandoned: false,
        kind: kind.to_owned(),
        levels,
        units,
        method_levels: method_levels.to_owned(),
        level_records: records.into(),
        herds,
        employment: vec![Employment::default(); pop_count],
        stock: vec![0; rules.goods.len()],
        storehouse_accounts: None,
        production_carries: vec![vec![0; rules.goods.len()]; def.methods.len()],
        method_suitability: suitability,
        herd_birth_carries: vec![0; rules.herd_species.len()],
        herd_death_carries: vec![0; rules.herd_species.len()],
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![
            0;
            rules
                .herd_species
                .iter()
                .map(|species| species.products.len())
                .sum()
        ],
        herd_grazing_sums: grazing,
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; 12],
        paid_years: vec![0; 12],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    }
}

fn add_building(place: &mut PlaceState, building: BuildingState) -> usize {
    let index = place.buildings.len();
    for (pop_index, pop) in place.pops.iter_mut().enumerate() {
        pop.employment.push(building.employment[pop_index].clone());
    }
    place.buildings.push(building);
    index
}

fn add_base_clientship(book: &mut ContractBook, lord: u64, client: u64, start: Date) -> u64 {
    let hours = GameTime::from_date(start).unwrap().hours();
    book.insert(Contract {
        kind: "base_clientship".to_owned(),
        parties: [lord, client],
        start: hours,
        number: 0,
        schedule: Schedule::new(start, Period::Monthly, Some(84)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap()
}

fn hospitality_world(rules: &Rules, clients: usize) -> EconomyState {
    let mut place = place(rules, 2);
    while place.pops.len() < 1 + clients {
        let extra = place.pops[1].clone();
        place.pops.push(extra);
    }
    place.pops.truncate(1 + clients);
    "seat".clone_into(&mut place.id);
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
        pop.stock.fill(0);
    }
    place.pops[0].id = ck_sim::pop_id(1);
    "noble".clone_into(&mut place.pops[0].kind);
    "mumu".clone_into(&mut place.pops[0].culture);
    set_pop_people(&mut place.pops[0], 3, 2);

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(place.pops[0].id, Credit::new(500).unwrap());

    let lord_id = place.pops[0].id;
    for index in 0..clients {
        let pop = &mut place.pops[1 + index];
        pop.id = ck_sim::pop_id((2 + index) as u64);
        "peasant".clone_into(&mut pop.kind);
        "mumu".clone_into(&mut pop.culture);
        set_pop_people(pop, 5, 5);
        contracts.credit.insert(pop.id, Credit::new(500).unwrap());
        add_base_clientship(&mut contracts, lord_id, pop.id, date(768, 3, 1));
    }

    EconomyState {
        places: vec![place],
        next_pop_serial: (2 + clients) as u64,
        contracts,
        ..EconomyState::default()
    }
}

fn cross_place_hospitality(rules: &Rules) -> EconomyState {
    let oats = good_index(rules, "oats");

    let mut seat = place(rules, 1);
    "seat".clone_into(&mut seat.id);
    seat.buildings.clear();
    seat.pops[0].employment.clear();
    seat.pops[0].stock.fill(0);
    seat.pops[0].id = ck_sim::pop_id(1);
    "noble".clone_into(&mut seat.pops[0].kind);
    "mumu".clone_into(&mut seat.pops[0].culture);
    set_pop_people(&mut seat.pops[0], 2, 2);

    let mut neighbour = place(rules, 1);
    "neighbour".clone_into(&mut neighbour.id);
    neighbour.buildings.clear();
    neighbour.pops[0].employment.clear();
    neighbour.pops[0].stock.fill(0);
    neighbour.pops[0].id = ck_sim::pop_id(2);
    "peasant".clone_into(&mut neighbour.pops[0].kind);
    "mumu".clone_into(&mut neighbour.pops[0].culture);
    set_pop_people(&mut neighbour.pops[0], 5, 5);
    neighbour.pops[0].stock[oats] = 200;

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(ck_sim::pop_id(1), Credit::new(500).unwrap());
    contracts
        .credit
        .insert(ck_sim::pop_id(2), Credit::new(500).unwrap());
    add_base_clientship(
        &mut contracts,
        ck_sim::pop_id(1),
        ck_sim::pop_id(2),
        date(768, 3, 1),
    );

    EconomyState {
        places: vec![seat, neighbour],
        next_pop_serial: 3,
        contracts,
        ..EconomyState::default()
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests 1 December full-allowance and partial-allowance render-then-hospitality flows together."
)]
fn december_first_render_and_hospitality_share_one_daily_building_allowance() {
    let rules = shipped();
    let oats = good_index(&rules, "oats");
    let barley = good_index(&rules, "barley");
    let barley_kcal = rules.goods[barley].kcal;
    let oats_res = Resource::Good(u32::try_from(oats).unwrap());
    let farm_def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let farm_crop = farm_def
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let mut farm_ml = vec![0; farm_def.methods.len()];
    farm_ml[farm_crop] = 1;

    let run_case = |render_oats: u64, owned: bool| -> (u64, u16) {
        let mut state = hospitality_world(&rules, 2);
        let p2_id = state.places[0].pops[2].id;
        // Replace pop 1's bare contract with a real base_clientship whose 1 December due render is `render_oats`.
        state.contracts.records.clear();
        let start = date(768, 11, 1);
        let term = OrderedBundle::new(vec![BundleItem {
            resource: oats_res,
            value: TermItem {
                // At rate_pm = 20 (2%), base_millionths = render_oats * 50_000_000 accrues exact `render_oats`.
                base_millionths: u128::from(render_oats) * 50_000_000,
                arrears: 0,
                carry: TermCarry::default(),
            },
        }])
        .unwrap();
        state
            .contracts
            .insert(Contract {
                kind: "base_clientship".to_owned(),
                parties: [state.places[0].pops[0].id, state.places[0].pops[1].id],
                start: GameTime::from_date(start).unwrap().hours(),
                number: 0,
                schedule: Schedule::new(start, Period::Monthly, Some(84)).unwrap(),
                directions: vec![
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 0,
                        initial: OrderedBundle::default(),
                        final_payment: OrderedBundle::default(),
                        term: OrderedBundle::default(),
                        principal: OrderedBundle::default(),
                        rate_pm: 0,
                        term_due_once: false,
                    },
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 1,
                        initial: OrderedBundle::default(),
                        final_payment: OrderedBundle::default(),
                        term,
                        principal: OrderedBundle::default(),
                        rate_pm: 20,
                        term_due_once: false,
                    },
                ],
            })
            .unwrap();
        assert_ne!(p2_id, state.places[0].pops[1].id);

        // Large lord (400 people) so hospitality wants far more than client's remaining personal barley.
        set_pop_people(&mut state.places[0].pops[0], 200, 200);
        set_pop_people(&mut state.places[0].pops[1], 2, 0);
        set_pop_people(&mut state.places[0].pops[2], 2, 0);
        // 50/50 co-owned farm with 10 bushels of oats -> client's daily allowance is 5 bushels.
        let mut farm = make_building(
            &rules,
            "farm",
            &farm_ml,
            3,
            vec![0; rules.herd_species.len()],
        );
        assert!(farm.employment[1].add_sex_job("peasant_labour", Sex::Man, 2));
        assert!(farm.employment[2].add_sex_job("peasant_labour", Sex::Man, 2));
        farm.stock[oats] = 10;
        add_building(&mut state.places[0], farm);

        // Give both peasant pops enough personal barley to clear Pass 1 without drawing the farm.
        for pop_idx in [1, 2] {
            let burn = food_energy::household_burn(&rules, &state.places[0], pop_idx)
                .unwrap()
                .total;
            let target: u64 = burn * u64::from(rules.food_energy.target_min_days);
            state.places[0].pops[pop_idx].stock[barley] = target.div_ceil(barley_kcal);
        }

        let dec1 = date(768, 12, 1);
        let now = GameTime::from_date(dec1).unwrap().hours();
        let contract_stages = if owned {
            let (updated, _, stages) =
                ck_economy_contracts::internal::testing::run_noon_stage_owned(
                    &rules,
                    state,
                    dec1,
                    &BTreeMap::new(),
                    now,
                )
                .unwrap();
            state = updated;
            stages
        } else {
            ck_economy_contracts::internal::testing::run_noon_stage_traced_with_stages(
                &rules,
                &mut state,
                dec1,
                &BTreeMap::new(),
                now,
            )
            .unwrap()
            .1
        };
        assert_eq!(
            state.places[0].buildings[0].stock[oats],
            10 - render_oats,
            "1 December render debited {render_oats} oats from the co-owned farm"
        );
        let prices = vec![state.places[0].prices_milli.clone()];
        let mut segments = Vec::new();
        ck_economy::internal::testing::run_noon_consumption_segments(
            &rules,
            &mut state,
            dec1,
            &prices,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            Some(&mut segments),
            contract_stages,
        )
        .unwrap();
        assert!(segments[0].reconciles());
        state.supper.finish_noon(&rules, &state.places).unwrap();
        assert_eq!(state.places[0].buildings[0].stock[oats], 10 - render_oats);
        let bytes = state.to_bytes().unwrap();
        let mut saved = EconomyState::from_bytes(&bytes).unwrap();
        rehydrate_market_prices(&rules, &mut saved).unwrap();
        for (place, original) in saved.places.iter_mut().zip(&state.places) {
            place.prices_milli.clone_from(&original.prices_milli);
        }
        let supper = Date { hour: 18, ..dec1 };
        let first = run_supper(&rules, &mut state, supper, &BTreeMap::new()).unwrap();
        let replay = run_supper(&rules, &mut saved, supper, &BTreeMap::new()).unwrap();
        assert_eq!(first, replay);
        assert_eq!(state.to_bytes().unwrap(), saved.to_bytes().unwrap());
        assert!(first.1.iter().all(daily_ledger::Segment::reconciles));
        let client_id = state.places[0].pops[1].id;
        (
            state.places[0].buildings[0].stock[oats],
            state.contracts.credit[&client_id].value(),
        )
    };

    // Full 5-bushel allowance used by render -> hospitality draws 0 additional bushels (farm stays at 5).
    let (farm_after_full, credit_after_full) = run_case(5, false);
    assert_eq!(run_case(5, true), (farm_after_full, credit_after_full));
    assert_eq!(
        farm_after_full, 5,
        "after 5-oat render exhausts daily allowance, hospitality must not touch co-owner's 5 oats"
    );
    assert!(credit_after_full < 500);

    // Partial 3-bushel render leaves 2 bushels in the allowance -> hospitality draws at most 2 (farm stays at 5).
    let (farm_after_partial, credit_after_partial) = run_case(3, false);
    assert_eq!(
        run_case(3, true),
        (farm_after_partial, credit_after_partial)
    );
    assert_eq!(
        farm_after_partial, 5,
        "after 3-oat render, hospitality draws only the remaining 2-bushel allowance, leaving 5 untouched"
    );
}

#[test]
fn ck622_remote_hospitality_uses_evening_census_and_december_dates() {
    let rules = shipped();
    for day in [1, 10, 11] {
        let mut state = cross_place_hospitality(&rules);
        let noon = date(768, 12, day);
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        let (_, ledger) = ck_economy::internal::testing::run_noon_consumption_segments(
            &rules,
            &mut state,
            noon,
            &prices,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            None,
        )
        .unwrap();
        assert_eq!(ledger.kcal_eaten, 0);
        assert_eq!(state.places[0].pops[0].consumption.last_food_eaten, 0);
        state.supper.finish_noon(&rules, &state.places).unwrap();
        let evening = Date { hour: 18, ..noon };
        let (meal, segments) = run_supper(&rules, &mut state, evening, &BTreeMap::new()).unwrap();
        let lord = &state.places[0].pops[0].consumption;
        assert_eq!(lord.last_food_eaten > 0, day <= 10);
        if day <= 10 {
            assert_eq!(lord.last_food_eaten, lord.last_food_burn.div_ceil(2));
        }
        assert!(meal.kcal_eaten > 0);
        assert!(segments.iter().all(daily_ledger::Segment::reconciles));
    }
}

/// A lord's place, and another where his client owns a farm with a curer and `fish` pounds of fish.
fn lord_and_curer(rules: &Rules, fish: u64) -> EconomyState {
    let mut state = hospitality_world(rules, 1);
    let mut seat = state.places.remove(0);
    let mut home = seat.clone();
    let client = seat.pops.pop().unwrap();
    home.id = "strand".into();
    home.pops = vec![client];
    let farm = fixtures::add_building(rules, &mut home, "farm", 1);
    own(&mut home, farm, 0, 2);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter();
    let curing = methods.position(|method| method.id == "fish_curing");
    let building = &mut home.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[curing.unwrap()] = 1;
    sync_levels(rules, building);
    for (id, units) in [("white_fish", fish), ("sea_salt", 50), ("hardwood", 20)] {
        building.stock[good_index(rules, id)] = units;
    }
    for (id, units) in [("oats", 100), ("hardwood", 400)] {
        home.pops[0].stock[good_index(rules, id)] = units;
    }
    prepare_test_people(&mut home);
    state.places = vec![seat, home];
    seed_planning_cells(&mut state);
    state
}

#[test]
fn a_lord_eats_of_the_fish_that_his_clients_curer_and_helpings_left() {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
    enrich(&mut rules, "oats");
    let fish = good_index(&rules, "white_fish");
    // The lord eats by the client's diet, so the client eats fish too.
    let diet = BTreeMap::from([("oats".into(), 500), ("fish".into(), 500)]);
    rules.diet_profiles.insert("peasant".into(), diet);
    // A cold home takes the farm's fuel first, so this curer needs none.
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter_mut();
    let curing = methods.find(|method| method.id == "fish_curing").unwrap();
    let fuel = RecipeInput::Class("fuel".into());
    for recipe in &mut curing.recipes {
        recipe.extra_inputs.retain(|extra| extra.input != fuel);
    }
    let mut state = lord_and_curer(&rules, 2000);
    let at = |hour| Date {
        year: 768,
        month: 12,
        day: 2,
        hour,
    };
    run_noon_economy(&rules, &mut state, at(12)).unwrap();
    for hour in 12..18 {
        run_trade_hour(&rules, &mut state, at(hour)).unwrap();
    }
    let before = state.clone();
    let (ledger, rows) = run_supper(&rules, &mut state, at(18), &BTreeMap::new()).unwrap();
    assert_eq!(rows.len(), 8);
    let opened = |row: &daily_ledger::Segment, from: &str| row.left[from][fish];
    // The curer works on what the client's plate left. The lord eats after it, of what the client then has, and what is opened for him is
    // booked at the client's place.
    assert!(opened(&rows[6], "inputs opened") > 0);
    let client = (state.places[1].id.clone(), state.places[1].pops[0].id);
    let [_, lords] = &ledger.pantry_meals[&client][..] else {
        panic!("the client's meal and the lord's");
    };
    let lord = &state.places[0].pops[0];
    let eaten: u128 = lords.eaten_kcal.iter().sum();
    assert_eq!(eaten, u128::from(lord.consumption.last_food_eaten));
    let taken = |good: &str| lords.opened_units[good_index(&rules, good)];
    let fishes = (taken("white_fish"), taken("cured_fish"));
    assert!(fishes.0 + fishes.1 > 0, "{fishes:?} of {eaten} kcal");
    for (all, one) in rows[7].left["goods opened"].iter().zip(&lords.opened_units) {
        assert!(all >= one);
    }
    assert!(rows[..4].iter().all(|row| row.closing == rows[0].opening));

    let prices = ck_economy::internal::testing::supper_pending_prices(&before);
    let mut again = before.clone();
    let mut serial = Vec::new();
    ck_economy::internal::testing::run_supper_phase(
        &rules,
        &mut again,
        at(18),
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut serial),
        None,
        false,
    )
    .unwrap();
    assert!((again, serial) == (state, rows));
}
