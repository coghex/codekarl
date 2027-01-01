//! Tests for cohort holds, communal draws, projections, childhood tracking, and noon feeding.

use super::system_and_meal_checks::{
    ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths,
    ck518_household_meal_opens_and_consumes_proportional_age,
    food_data_refuses_the_removed_hunger_and_necessities_fields,
    history_replaces_one_expired_bucket_and_roundtrips,
    minimum_month_uses_the_cheapest_kcal_at_opening_prices, noon_credits_iodine_from_held_salt,
    profiled_meal_uses_unassigned_food_in_proportion,
};
use super::*;
use crate::TradeOrders as _;

fn empty_cohort_keeps_food_and_reports_no_sustainability() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].cells = crate::population::Population::default();
    let food = crate::fixtures::good(&rules, "oats");
    place.pops[0].stock[food] = 5;
    let prior_weights = place.pops[0].cell_weights.clone();
    let prior_nutrients = place.pops[0].consumption.nutrients;
    let mut ledger = crate::DailyConsumptionLedger::default();
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let meal = feed_noon(
        &rules,
        &mut place,
        0,
        &[],
        &mut allowances,
        &FoodAhead::year(0),
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(meal.sustainability, None);
    assert_eq!(place.pops[0].stock[food], 5);
    assert_eq!(place.pops[0].cell_weights, prior_weights);
    assert_eq!(place.pops[0].consumption.nutrients, prior_nutrients);
    assert_eq!(place.pops[0].consumption.food_part_pm, 1000);
}

fn inbound_cargo_leaves_forecast_when_it_unloads_into_store() {
    let mut rules = crate::fixtures::herd_rules();
    let mut state = crate::expedition_tests::two_places(&mut rules);
    let fish = crate::fixtures::good(&rules, "white_fish");
    let made = crate::expedition_tests::hours(crate::expedition_tests::at(10, 5));
    let mut plan = crate::expedition_tests::the_plan(&rules, 6, 5);
    // Four fish complete this fixture's first market exchange.
    plan.wanted[fish] = 4;
    state.order_trade(&rules, 0, 0, plan, made).unwrap();
    for hour in 5..=12 {
        crate::expedition_tests::tick(&rules, &mut state, crate::expedition_tests::at(10, hour));
    }
    let before = &state.places[0];
    let inbound = |place: &crate::PlaceState| FoodAhead::of(&rules, place, 0).unwrap().cargo();
    let on_the_way = inbound(before);
    assert!(on_the_way > 0);
    let fish_before = before.pops[0].stock[fish];
    for hour in 13..=16 {
        crate::expedition_tests::tick(&rules, &mut state, crate::expedition_tests::at(10, hour));
    }
    let after = &state.places[0];
    assert_eq!(inbound(after), 0);
    assert_eq!(
        u128::from((after.pops[0].stock[fish] - fish_before) * rules.goods[fish].kcal),
        on_the_way
    );
}

fn a_storehouse_claim_counts_once_even_when_the_pop_owns_the_building() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    rules.goods[oats].kcal = 1_000;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].stock[oats] = 2;
    place.pops[0].consumption.pantry_kcal[oats] = 500;
    let house = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    let mut accounts = crate::empty_storehouse_accounts(&rules, 1);
    accounts.pops[0][oats] = 4;
    accounts.communal[oats] = 6;
    place.buildings[house].stock[oats] = 10;
    place.buildings[house].storehouse_accounts = Some(accounts);
    assert_eq!(held_kcal(&rules, &place, 0, &[vec![1_000]]), Some(12_500));
}

fn communal_food_is_exactly_shared_and_a_coowner_draw_does_not_enter_rings() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    rules.goods[oats].kcal = 40_600;
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
    }
    let house = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    let mut accounts = crate::empty_storehouse_accounts(&rules, 2);
    accounts.communal[oats] = 9;
    place.buildings[house].stock[oats] = 9;
    place.buildings[house].storehouse_accounts = Some(accounts);
    let owners = vec![vec![750, 250]];
    assert_eq!(held_kcal(&rules, &place, 0, &owners), Some(274_050));
    assert_eq!(held_kcal(&rules, &place, 1, &owners), Some(91_350));
    crate::debit_storehouse(&mut place.buildings[house], None, oats, 3).unwrap();
    place.pops[0].stock[oats] = 3;
    assert_eq!(held_kcal(&rules, &place, 0, &owners), Some(304_500));
    assert_eq!(held_kcal(&rules, &place, 1, &owners), Some(60_900));
    for pop in &place.pops {
        assert_eq!(pop.consumption.food_history.expected_kcal(), 0);
        assert_eq!(pop.consumption.food_out_history.expected_kcal(), 0);
    }
    assert_eq!(held_kcal(&rules, &place, 1, &[vec![1_000, 0]]), Some(0));
}

fn communal_food_draw_moves_the_last_units_spoilage_age() {
    let rules = crate::fixtures::rules();
    let vegetables = crate::fixtures::good(&rules, "vegetables");
    let key = u32::try_from(vegetables).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    let house = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    crate::swap_tests::own(&mut place, house, 0, 1);
    let mut accounts = crate::empty_storehouse_accounts(&rules, 1);
    accounts.communal[vegetables] = 1;
    place.buildings[house].stock[vegetables] = 1;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.buildings[house]
        .recipe_state
        .communal_spoilage
        .set(key, 473_108);
    let mut allowances = vec![vec![0; rules.goods.len()]];
    allowances[0][vegetables] = 1;
    let prices = place.prices_milli.clone();
    draw_kcal_in_place(
        &rules,
        &mut place,
        0,
        &[vec![1_000]],
        &mut allowances,
        u128::MAX,
        &prices,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert_eq!(place.buildings[house].stock[vegetables], 0);
    assert_eq!(
        place.buildings[house]
            .recipe_state
            .communal_spoilage
            .get(key),
        0
    );
    assert_eq!(place.pops[0].stock[vegetables], 1);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 473_108);
    assert_eq!(allowances[0][vegetables], 0);
}

fn estate_locks_precede_recipe_protection_in_food_held() {
    let rules = crate::fixtures::rules();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.kind = "peasant".into();
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[milk] = 6;
    place.buildings[farm].stock[oats] = 4;
    place.pops[0].stock[oats] = 5;
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    crate::swap_tests::own(&mut place, farm, 0, 0);
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let supply = locks.supply_view(&place, &rules).unwrap();
    assert_eq!(supply.buildings[farm].stock[milk], 3);
    assert_eq!(supply.buildings[farm].stock[oats], 2);
    let (_, protected) =
        crate::building_supply_protection(&rules, &supply, &supply.prices_milli).unwrap();
    assert_eq!(protected[farm][milk], 3);
    let mut ownership = supply.clone();
    let resolved = crate::resolve_owner_shares(&mut ownership, farm).unwrap();
    assert_eq!(resolved, vec![0, 1000]);
    let shares = vec![resolved];
    assert_eq!(held_kcal(&rules, &supply, 1, &shares), Some(81_200));
    // The context reckons it from the place and its locks, and the picture has no copy of the place.
    let of_copy = PlaceFoodContext::new(&rules, &supply).unwrap();
    let of_locks = PlaceFoodContext::with_locks(&rules, &place, &locks).unwrap();
    let whole = PlaceFoodContext::new(&rules, &place).unwrap();
    for pop in 0..place.pops.len() {
        let held = of_locks.held_kcal(&rules, &place, pop);
        assert_eq!(held, of_copy.held_kcal(&rules, &supply, pop));
        assert!(held < whole.held_kcal(&rules, &place, pop));
    }
    // Locks that no longer fit the stores count for nothing.
    let mut emptied = place.clone();
    emptied.buildings[farm].stock.fill(0);
    assert!(locks.supply_view(&emptied, &rules).is_none());
    assert_eq!(
        PlaceFoodContext::with_locks(&rules, &emptied, &locks)
            .unwrap()
            .held_kcal(&rules, &emptied, 1),
        PlaceFoodContext::new(&rules, &emptied)
            .unwrap()
            .held_kcal(&rules, &emptied, 1)
    );
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts = book;
    let mut bytes = Vec::new();
    Canonical::encode(&state, &mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut restored = <crate::EconomyState as Canonical>::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut restored).unwrap();
    let locked =
        crate::contracts::PlaceEstateLocks::snapshot(&restored.places[0], &restored.contracts)
            .unwrap();
    let reloaded_supply = locked.supply_view(&restored.places[0], &rules).unwrap();
    assert_eq!(
        held_kcal(&rules, &reloaded_supply, 1, &shares),
        Some(81_200)
    );
}

fn negative_net_food_is_clamped_and_paid_months_change_the_projection() {
    let mut rules = crate::fixtures::rules();
    let food = crate::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 1_000;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock[food] = 1;
    place.pops[0]
        .consumption
        .food_out_history
        .receive(1_000_000);
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let ahead = FoodAhead::of(&rules, &place, 0).unwrap();
    let meal = feed_noon(
        &rules,
        &mut place,
        0,
        &[],
        &mut allowances,
        &ahead,
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(meal.sustainability, Some(0));
    assert_eq!(meal.requested, &meal.burn / 2);
    let projected = year_projection(
        &rules,
        &place,
        0,
        ck_sim::Date {
            year: 768,
            month: 1,
            day: 16,
            hour: 12,
        },
    )
    .unwrap();
    assert!(projected.iter().all(|(_, _, score)| *score == 0));
}

fn in_and_out_histories_roll_and_restore_together() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::rules();
    let mut state = crate::fixtures::world(vec![crate::fixtures::place(&rules, 1)]);
    let consumption = &mut state.places[0].pops[0].consumption;
    assert!(consumption.food_history.receive(100));
    assert!(consumption.food_out_history.receive(250));
    consumption.food_history.advance_month();
    consumption.food_out_history.advance_month();
    assert!(consumption.food_history.receive(30));
    assert!(consumption.food_out_history.receive(10));
    let expected_in = consumption.food_history.forecast_months();
    let expected_out = consumption.food_out_history.forecast_months();
    let before_in = consumption.food_history.clone();
    let before_out = consumption.food_out_history.clone();
    let loaded = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let c = &loaded.places[0].pops[0].consumption;
    assert_eq!(c.food_history, before_in);
    assert_eq!(c.food_out_history, before_out);
    assert_eq!(c.food_history.expected_kcal(), 130);
    assert_eq!(c.food_out_history.expected_kcal(), 260);
    assert_eq!(c.food_history.current_month_kcal(), 30);
    assert_eq!(c.food_history.last_completed_month_kcal(), 100);
    assert_eq!(c.food_out_history.current_month_kcal(), 10);
    assert_eq!(c.food_out_history.last_completed_month_kcal(), 250);
    assert_eq!(c.food_history.forecast_months(), expected_in);
    assert_eq!(c.food_out_history.forecast_months(), expected_out);

    // Before the first noon meal (`last_food_burn == 0`), year_projection falls back to live
    // household_burn and projects drawn-down opening stocks.
    let mut opening = crate::fixtures::place(&rules, 1);
    let oats = crate::fixtures::good(&rules, "oats");
    opening.pops[0].cells = crate::population::Population::default();
    opening.pops[0].cells.men.adults = 1;
    opening.pops[0].workers = 1;
    opening.pops[0].dependents = 0;
    let live_burn = household_burn(&rules, &opening, 0).unwrap().total;
    assert_eq!(opening.pops[0].consumption.last_food_burn, 0);
    let per_unit = rules.goods[oats].kcal.max(1);
    opening.pops[0].stock[oats] = (live_burn * 180).div_ceil(per_unit);
    let opening_proj = year_projection(
        &rules,
        &opening,
        0,
        ck_sim::Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 13,
        },
    )
    .expect("opening day-1 projection uses live household burn");
    assert_eq!(opening_proj.len(), 12);
    assert_eq!((opening_proj[0].0, opening_proj[0].1), (768, 11));
    assert!(opening_proj[0].2 > 0 && opening_proj[0].2 < 500_000);
    assert!(opening_proj[0].2 > opening_proj[1].2);
    assert_eq!(opening_proj[11].2, 0);
    place_food_context_matches_standalone_with_coowners_and_protection(&rules, oats);
}

fn place_food_context_matches_standalone_with_coowners_and_protection(
    rules: &crate::Rules,
    oats: usize,
) {
    // PlaceFoodContext equivalence against standalone held_kcal and year_projection with genuine
    // co-ownership across multiple pops and nonzero protected recipe inputs.
    let milk = crate::fixtures::good(rules, "cow_milk");
    let mut multi = crate::fixtures::place(rules, 2);
    for (idx, adults) in [(0_usize, 2_u64), (1_usize, 3_u64)] {
        multi.pops[idx].kind = "peasant".into();
        multi.pops[idx].cells = crate::population::Population::default();
        multi.pops[idx].cells.men.adults = adults;
        multi.pops[idx].workers = adults;
        multi.pops[idx].dependents = 0;
        multi.pops[idx].stock[oats] = if idx == 0 { 150 } else { 80 };
    }
    let house = crate::swap_tests::add_building(rules, &mut multi, "storehouse", 2);
    let mut accounts = crate::empty_storehouse_accounts(rules, 2);
    accounts.communal[oats] = 200;
    accounts.pops[0][oats] = 50;
    multi.buildings[house].stock[oats] = 250;
    multi.buildings[house].storehouse_accounts = Some(accounts);
    multi.buildings[house].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    let farm = crate::swap_tests::add_building(rules, &mut multi, "farm", 1);
    let cheese = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    multi.buildings[farm].method_levels[cheese] = 1;
    multi.buildings[farm]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(cheese).unwrap(),
            None,
            13,
        ));
    crate::swap_tests::own(&mut multi, farm, 0, 2);
    crate::swap_tests::own(&mut multi, farm, 1, 1);
    multi.buildings[farm].stock[milk] = 12;
    multi.buildings[farm].stock[oats] = 300;
    let date = ck_sim::Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 0,
    };
    let ctx = PlaceFoodContext::new(rules, &multi).expect("context builds");
    let mut resolved_buildings = multi.buildings.clone();
    let owners: Vec<Vec<u64>> = (0..resolved_buildings.len())
        .map(|i| crate::resolve_owner_shares_for(&multi.pops, &mut resolved_buildings, i).unwrap())
        .collect();
    let (_, protected) =
        crate::building_supply_protection(rules, &multi, &multi.prices_milli).unwrap();
    assert!(
        owners[farm][0] > 0 && owners[farm][1] > 0,
        "farm must have genuine co-ownership: {:?}",
        owners[farm]
    );
    assert!(
        owners[house][0] > 0 && owners[house][1] > 0,
        "storehouse must have genuine co-ownership: {:?}",
        owners[house]
    );
    assert!(
        protected[farm][milk] > 0,
        "cheese_making farm must have nonzero protected food inputs"
    );
    for pop_idx in 0..multi.pops.len() {
        let standalone_held = held_kcal(rules, &multi, pop_idx, &owners).unwrap();
        let ctx_held = ctx.held_kcal(rules, &multi, pop_idx).unwrap();
        assert_eq!(ctx_held, standalone_held);
        let burn = household_burn(rules, &multi, pop_idx).unwrap().total;
        let standalone_proj = year_projection(rules, &multi, pop_idx, date).unwrap();
        let ctx_proj = ctx
            .year_projection_from(rules, &multi, pop_idx, date, (burn, burn), ctx_held)
            .unwrap();
        assert_eq!(ctx_proj, standalone_proj);
    }
}

fn noon_never_eats_forecast_food() {
    let mut rules = crate::fixtures::rules();
    let food = crate::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 600;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock[food] = 1;
    let burn = household_burn(&rules, &place, 0).unwrap().total;
    let inbound = u128::from(burn) * 365 - 600;
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let meal = feed_noon(
        &rules,
        &mut place,
        0,
        &[],
        &mut allowances,
        &FoodAhead::year(inbound),
        530_000,
        1,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(meal.sustainability, Some(1_000_000));
    assert_eq!(meal.requested, burn);
    assert_eq!(meal.realised, 600);
    let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let cell = meal.cells[adult].as_ref().unwrap();
    assert_eq!(cell.intake, 600);
    assert_eq!(cell.burn, i64::try_from(burn).unwrap());
    assert_eq!(meal.cells.iter().flatten().count(), 1);
    assert_eq!(ledger.opened[food], 1);
}

fn noon_eats_only_unreserved_personal_food() {
    let mut rules = crate::fixtures::rules();
    let food = crate::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 600;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock[food] = 4;
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].stock[food] += 1;
    let key = u32::try_from(food).unwrap();
    place.pops[0].consumption.stock_spoilage.set(key, 500_000);
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let prices = place.prices_milli.clone();
    let meal = feed_noon_at_prices(
        &rules,
        &mut place,
        0,
        &[],
        &mut allowances,
        &FoodAhead::year(0),
        530_000,
        1,
        &mut ledger,
        &prices,
        None,
        &locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    assert_eq!(place.pops[0].stock[food], 4);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 400_000);
    assert_eq!(place.pops[0].consumption.pantry_spoilage.get(key), 0);
    assert_eq!(ledger.opened[food], 1);
    assert_eq!(meal.realised, 600);
}

/// One noon for the first pop of a one-adult place holding `oats` units of 600 kcal, with `children` boys.
fn childhood_noon(children: u64, oats: u64) -> (crate::PlaceState, crate::Rules) {
    let mut rules = crate::fixtures::rules();
    let food = crate::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 600;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.men.children = children;
    place.pops[0].workers = 1;
    place.pops[0].dependents = children;
    place.pops[0].stock[food] = oats;
    let book = crate::contracts::ContractBook::default();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let prices = place.prices_milli.clone();
    feed_noon_at_prices(
        &rules,
        &mut place,
        0,
        &[],
        &mut allowances,
        &FoodAhead::year(0),
        530_000,
        1,
        &mut ledger,
        &prices,
        None,
        &locks,
        &mut crate::OwnerTurn::outside(),
    )
    .unwrap();
    (place, rules)
}

fn ck459_the_childhood_record_moves_only_on_a_day_the_pop_feeds_children() {
    let default = crate::body::ChildhoodRecord::default();
    // Adults alone: the record does not move, whatever was eaten.
    let (place, _) = childhood_noon(0, 4);
    assert_eq!(place.pops[0].cell_weights.childhood, default);
    // With a boy in the household the record moves by the day's food part and protein share, which a short
    // meal pulls below the full record.
    let (place, rules) = childhood_noon(1, 1);
    let pop = &place.pops[0];
    assert!(pop.consumption.food_part_pm < 1000);
    let mut expected = default;
    assert!(expected.day(
        &rules.body,
        pop.consumption.food_part_pm,
        pop.consumption.protein_pm
    ));
    assert_ne!(expected, default);
    assert_eq!(pop.cell_weights.childhood, expected);
    // A day nothing is eaten counts with food 0 and protein 0.
    let (place, rules) = childhood_noon(1, 0);
    let pop = &place.pops[0];
    assert_eq!(
        (pop.consumption.food_part_pm, pop.consumption.protein_pm),
        (0, 0)
    );
    let mut expected = default;
    assert!(expected.day(&rules.body, 0, 0));
    assert_eq!(pop.cell_weights.childhood, expected);
}

fn food_draw_leaves_the_other_owners_reserved_building_stock() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 100;
    let key = u32::try_from(oats).unwrap();
    place.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, 1_000_000);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut allowances = vec![vec![0; rules.goods.len()]; 2];
    let prices = place.prices_milli.clone();
    draw_kcal_in_place(
        &rules,
        &mut place,
        1,
        &[vec![500, 500]],
        &mut allowances,
        u128::MAX,
        &prices,
        &locks,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[oats], 50);
    assert_eq!(place.pops[1].stock[oats], 50);
    assert_eq!(
        place.buildings[farm].recipe_state.stock_spoilage.get(key),
        500_000
    );
    assert_eq!(place.pops[1].consumption.stock_spoilage.get(key), 500_000);
}

fn ck518_food_draw_carries_age_from_the_private_storehouse_account() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].stock[oats] = 0;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 2);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(key, 600_000);
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let prices = place.prices_milli.clone();
    draw_kcal_in_place(
        &rules,
        &mut place,
        0,
        &[vec![0]],
        &mut allowances,
        u128::from(rules.goods[oats].kcal),
        &prices,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert_eq!(place.pops[0].stock[oats], 1);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 300_000);
    assert_eq!(
        place.buildings[house].recipe_state.account_spoilage[&0].get(key),
        300_000
    );
}

fn ck519_food_draw_uses_make_when_old_stock_is_locked() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 100;
    place.buildings[farm]
        .monthly_make
        .insert(u32::try_from(oats).unwrap(), 50);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut allowances = vec![vec![0; rules.goods.len()]; 2];
    let prices = place.prices_milli.clone();
    draw_kcal_in_place(
        &rules,
        &mut place,
        1,
        &[vec![500, 500]],
        &mut allowances,
        u128::MAX,
        &prices,
        &locks,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[oats], 50);
    assert!(
        !place.buildings[farm]
            .monthly_make
            .contains_key(&u32::try_from(oats).unwrap())
    );
    assert_eq!(place.pops[1].stock[oats], 50);
}

fn noon_rolls_back_private_draw_and_meal_on_late_failure() {
    let mut rules = crate::fixtures::rules();
    let food = crate::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 600;
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock[food] = 100;
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    let mut allowances = vec![vec![0; rules.goods.len()]];
    let before_place = place.clone();
    let before_ledger = ledger.clone();
    let before_allowances = allowances.clone();
    assert!(
        feed_noon(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &FoodAhead::year(0),
            530_000,
            13,
            &mut ledger
        )
        .is_none()
    );
    assert_eq!(place, before_place);
    assert_eq!(ledger, before_ledger);
    assert_eq!(allowances, before_allowances);
    assert!(
        feed_noon(
            &rules,
            &mut place,
            0,
            &[],
            &mut allowances,
            &FoodAhead::year(0),
            530_000,
            1,
            &mut ledger
        )
        .is_some()
    );
    assert_ne!(place, before_place);
}

fn feeding_two_people_or_a_build_only_cohort_preserves_balance() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let household = |people: u64, burn: u64| {
        let mut cells = vec![FeedingCell { people: 0, burn: 0 }; 10];
        cells[adult] = FeedingCell { people, burn };
        HouseholdBurn { cells, total: burn }
    };
    let before = pop.cell_weights.clone();
    apply_weight(&rules, pop, &household(2, 4000), 4000).unwrap();
    assert_eq!(pop.cell_weights, before);
    apply_weight(&rules, pop, &household(1, 2000), 2000).unwrap();
    assert_eq!(pop.cell_weights, before);
}

fn meal_records_follow_one_household_through_its_life_and_a_save() {
    use crate::MealRecord::{self, NobodyHome, NotRecorded, Opening, Recorded};
    let (rules, moments) = crate::fixtures::household_meal_life();
    let record = |state: &crate::EconomyState, pop: usize| {
        let place = &state.places[0];
        MealRecord::classify(
            state.last_supper(),
            place.pops[pop].consumption.last_food_burn,
            || household_burn(&rules, place, pop).map(|burn| burn.total),
        )
    };
    let expected = [
        ("opening", false, Opening, None),
        ("first noon", true, Opening, None),
        ("first supper", true, Recorded, None),
        ("formed", true, Recorded, Some(NotRecorded)),
        ("away", true, NobodyHome, Some(Recorded)),
        ("back", true, NotRecorded, Some(Recorded)),
        ("fed again", true, Recorded, Some(Recorded)),
    ];
    assert_eq!(moments.len(), expected.len());
    for (moment, (name, noon, household, newcomer)) in moments.iter().zip(expected) {
        assert_eq!(moment.name, name);
        let mut loaded =
            crate::EconomyState::from_bytes(&moment.state.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
        for state in [&moment.state, &loaded] {
            assert_eq!(state.first_noon_done(), noon, "{name}");
            assert_eq!(record(state, crate::fixtures::PEASANT), household, "{name}");
            assert_eq!(
                (state.places[0].pops.len() == 4).then(|| record(state, 3)),
                newcomer,
                "{name}: the newcomer"
            );
            // The projection needs somebody at home, not a recorded supper.
            assert_eq!(
                year_projection(&rules, &state.places[0], 0, moment.date).is_some(),
                household != NobodyHome,
                "{name}"
            );
        }
    }
    // A burn that cannot be worked out is not proof that nobody is home.
    assert_eq!(MealRecord::classify(Some(18), 0, || None), NotRecorded);
}

/// The food ledger (draw, eat, held, history, noon) on whole kcal, kept in one test to stay under the harness table cap.
#[test]
fn the_food_ledger_holds_in_whole_kcal() {
    ck518_household_meal_opens_and_consumes_proportional_age();
    profiled_meal_uses_unassigned_food_in_proportion();
    ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths();
    noon_credits_iodine_from_held_salt();
    history_replaces_one_expired_bucket_and_roundtrips();
    minimum_month_uses_the_cheapest_kcal_at_opening_prices();
    food_data_refuses_the_removed_hunger_and_necessities_fields();
    empty_cohort_keeps_food_and_reports_no_sustainability();
    inbound_cargo_leaves_forecast_when_it_unloads_into_store();
    a_storehouse_claim_counts_once_even_when_the_pop_owns_the_building();
    communal_food_is_exactly_shared_and_a_coowner_draw_does_not_enter_rings();
    communal_food_draw_moves_the_last_units_spoilage_age();
    estate_locks_precede_recipe_protection_in_food_held();
    negative_net_food_is_clamped_and_paid_months_change_the_projection();
    in_and_out_histories_roll_and_restore_together();
    meal_records_follow_one_household_through_its_life_and_a_save();
    noon_never_eats_forecast_food();
    noon_eats_only_unreserved_personal_food();
    ck459_the_childhood_record_moves_only_on_a_day_the_pop_feeds_children();
    food_draw_leaves_the_other_owners_reserved_building_stock();
    ck518_food_draw_carries_age_from_the_private_storehouse_account();
    ck519_food_draw_uses_make_when_old_stock_is_locked();
    noon_rolls_back_private_draw_and_meal_on_late_failure();
    feeding_two_people_or_a_build_only_cohort_preserves_balance();
}
