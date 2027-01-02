//! Tests for recipe credit.

use crate::fixtures::sync_levels;
use crate::live_caps::{LiveCaps, building_good_cap};
use crate::payday_credits::settle_claim_class_with_locks;
use crate::{
    EconomyState, PlaceProductionLedger, PlaceState, RecipeInput, fixtures, fixtures as swap_tests,
    level_job_pools, receipt_capacity_ml, recipe, rehydrate_market_prices,
};
use ck_economy::internal::production_tests::food_credit;
use ck_economy::internal::production_tests::overflow_settlement::{
    settle_overflow_credited, settle_overflow_tracked,
};
use ck_economy::internal::production_tests::stock_receipts::pop_store_accepts;
use ck_sim::{Canonical, Reader};

#[test]
fn ck517_mead_credit_follows_fresh_wages_and_retained_output() {
    let rules = fixtures::rules();
    let mead = fixtures::good(&rules, "mead");
    let mut place = fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = ck_economy::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = ck_economy::food_energy::FoodHistory::default();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    swap_tests::own(&mut place, farm, 0, 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mut output = vec![0; rules.goods.len()];
    output[mead] = 1;
    let recipe_output = output.clone();
    let rates = food_credit::building_recipe_rates(&rules, definition).unwrap();
    let mut output_lots =
        food_credit::output_lots(&rules, Some(&rates), &output, Some(&recipe_output)).unwrap();
    let mut prices = place.prices_milli.clone();
    prices[mead] = 1000;
    let mut claims = vec![0, 1000];
    let mut pending = Vec::new();
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        false,
        farm,
        &mut pending,
        &ck_economy::contracts::PlaceEstateLocks::default(),
        &[1000, 0],
        &mut output_lots,
    )
    .unwrap();
    assert!(pending.is_empty());
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 1360);
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        0
    );

    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let lot =
        ck_economy::internal::production_tests::state_records::CreditLot::new(1, 1360).unwrap();
    settle_overflow_credited(
        &rules,
        &ck_economy::food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        farm,
        mead,
        &[(None, lot)],
        &mut place.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[mead], 1);
    assert_eq!(place.pops[0].consumption.food_history.expected_kcal(), 1360);
}

#[test]
fn ck517_mixed_raw_and_recipe_mead_pays_the_recipe_lot_first() {
    let rules = fixtures::rules();
    let mead = fixtures::good(&rules, "mead");
    let mut place = fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = ck_economy::food_energy::FoodHistory::default();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let rates = food_credit::building_recipe_rates(&rules, definition).unwrap();
    let mut output = vec![0; rules.goods.len()];
    output[mead] = 2;
    let mut recipe_output = vec![0; rules.goods.len()];
    recipe_output[mead] = 1;
    let mut lots =
        food_credit::output_lots(&rules, Some(&rates), &output, Some(&recipe_output)).unwrap();
    let mut prices = place.prices_milli.clone();
    prices[mead] = 1000;
    let mut claims = vec![0, 1000];
    let mut pending = Vec::new();
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        false,
        farm,
        &mut pending,
        &ck_economy::contracts::PlaceEstateLocks::default(),
        &[1000, 0],
        &mut lots,
    )
    .unwrap();
    assert_eq!(place.pops[1].stock[mead], 1);
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 1360);
    assert_eq!(output[mead], 1);
    assert_eq!(
        ck_economy::internal::production_tests::lot_kcal(
            &food_credit::take_lots(&mut lots[mead], 1).unwrap()[0]
        ),
        Some(5500)
    );
}

#[test]
fn ck517_mead_credit_follows_overflow_into_the_owners_account_or_is_lost() {
    let rules = fixtures::rules();
    let mead = fixtures::good(&rules, "mead");
    let mut place = fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = ck_economy::food_energy::FoodHistory::default();
        let people = pop.workers;
        pop.stock[mead] = pop_store_accepts(&rules, people, &pop.stock, mead, u64::MAX).unwrap();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    swap_tests::own(&mut place, farm, 0, 1);
    let cap = building_good_cap(&rules, &place.buildings[farm], mead).unwrap();
    let volume_cap = receipt_capacity_ml(&rules, &place.buildings[farm]).unwrap()
        / u128::from(rules.goods[mead].volume_ml);
    place.buildings[farm].stock[mead] = cap.min(u64::try_from(volume_cap).unwrap());
    let house = swap_tests::storehouse(&rules, &mut place);
    let before = place.clone();
    let lot =
        ck_economy::internal::production_tests::state_records::CreditLot::new(1, 1360).unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    settle_overflow_credited(
        &rules,
        &ck_economy::food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        farm,
        mead,
        &[(None, lot.clone())],
        &mut place.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][mead],
        1
    );
    assert_eq!(place.pops[0].consumption.food_history.expected_kcal(), 1360);
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);

    let mut full = before;
    let house_units = 36_000_000 / rules.goods[mead].volume_ml;
    full.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[mead] = house_units;
    full.buildings[house].stock[mead] = house_units;
    let mut ledger =
        PlaceProductionLedger::new(&full.id, rules.goods.len(), rules.herd_species.len());
    settle_overflow_credited(
        &rules,
        &ck_economy::food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut full.pops,
        &mut full.buildings,
        farm,
        mead,
        &[(None, lot)],
        &mut full.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(full.counters.current.lost[mead], 1);
    assert_eq!(full.pops[0].consumption.food_history.expected_kcal(), 0);
    assert_eq!(full.pops[1].consumption.food_history.expected_kcal(), 0);
}

#[test]
fn ck517_recipe_rate_survives_a_method_switch_and_output_carry_reload() {
    let mut rules = fixtures::rules();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let honey_method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "mead_making")
        .unwrap();
    let mut grain = rules.buildings[farm_kind].methods[honey_method].clone();
    grain.id = "grain_mead_fixture".into();
    grain.recipes[0].input = RecipeInput::Good("barley".into());
    grain.recipes[0].input_units = 1;
    rules.buildings[farm_kind].methods.push(grain);
    let grain_method = rules.buildings[farm_kind].methods.len() - 1;
    let mead = fixtures::good(&rules, "mead");
    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[grain_method] = 1;
    let mut first = vec![0; rules.goods.len()];
    recipe::credit_output(&rules, &mut place.buildings[farm], &mut first, "mead", 500).unwrap();
    assert_eq!(first[mead], 0);
    place.buildings[farm].method_levels[grain_method] = 0;
    place.buildings[farm].method_levels[honey_method] = 1;
    let state = fixtures::world(vec![place]);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    let mut second = vec![0; rules.goods.len()];
    recipe::credit_output(
        &rules,
        &mut loaded.places[0].buildings[farm],
        &mut second,
        "mead",
        500,
    )
    .unwrap();
    assert_eq!(second[mead], 1);
    let rates = food_credit::building_recipe_rates(&rules, &rules.buildings[farm_kind]).unwrap();
    let mut lots = food_credit::output_lots(&rules, Some(&rates), &second, Some(&second)).unwrap();
    assert_eq!(
        ck_economy::internal::production_tests::lot_kcal(
            &food_credit::take_lots(&mut lots[mead], 1).unwrap()[0]
        ),
        Some(0)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both recipe orders use the same real settlement and credit routing."
)]
fn ck517_cheese_and_mead_credit_is_independent_of_recipe_order() {
    let mut rules = fixtures::rules();
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "demesne")
        .unwrap();
    let cheese_method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    let mead_method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "mead_making")
        .unwrap();
    let method = &mut rules.buildings[kind].methods[cheese_method];
    method
        .recipes
        .retain(|recipe| matches!(&recipe.input, RecipeInput::Good(id) if id == "cow_milk"));
    method.recipes[0].extra_inputs.clear();
    method.containers_per_output.clear();
    rules.buildings[kind].methods[mead_method]
        .containers_per_output
        .clear();
    let milk = fixtures::good(&rules, "cow_milk");
    let honey = fixtures::good(&rules, "honey");
    let cheese = fixtures::good(&rules, "cow_cheese");
    let mead = fixtures::good(&rules, "mead");
    for order in [[cheese_method, mead_method], [mead_method, cheese_method]] {
        let mut place = fixtures::place(&rules, 1);
        place.pops[0].kind = "noble".into();
        place.pops[0].stock.fill(0);
        place.pops[0].consumption.food_history = ck_economy::food_energy::FoodHistory::default();
        place.pops[0].consumption.food_out_history =
            ck_economy::food_energy::FoodHistory::default();
        let building = swap_tests::add_building(&rules, &mut place, "demesne", 1);
        swap_tests::own(&mut place, building, 0, 1);
        place.buildings[building].stock[milk] = 3;
        place.buildings[building].stock[honey] = 3;
        let rates = food_credit::building_recipe_rates(&rules, &rules.buildings[kind]).unwrap();
        for method in order {
            place.buildings[building].method_levels.fill(0);
            place.buildings[building].method_levels[method] = 1;
            sync_levels(&rules, &mut place.buildings[building]);
            let definition = &rules.buildings[kind];
            let pools =
                level_job_pools(definition, &place.buildings[building].method_levels).unwrap();
            let staffed = vec![1; pools.len()];
            let mut output = vec![0; rules.goods.len()];
            recipe::settle_goods(
                &rules,
                definition,
                &mut place.buildings[building],
                &pools,
                &staffed,
                1,
                1,
                1000,
                8,
                &place.prices_milli,
                &mut output,
            )
            .unwrap();
            let expected = if method == cheese_method {
                (cheese, 3, 0)
            } else {
                (mead, 1, 1360)
            };
            assert_eq!(output[expected.0], expected.1);
            let before = place.pops[0].consumption.food_history.expected_kcal();
            let mut lots =
                food_credit::output_lots(&rules, Some(&rates), &output, Some(&output)).unwrap();
            let portions = food_credit::take_lots(&mut lots[expected.0], expected.1).unwrap();
            let rows = portions
                .into_iter()
                .map(|lot| (None, lot))
                .collect::<Vec<_>>();
            let mut ledger =
                PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
            settle_overflow_credited(
                &rules,
                &ck_economy::food_plan::AlmsDay::default(),
                &LiveCaps,
                &mut place.pops,
                &mut place.buildings,
                building,
                expected.0,
                &rows,
                &mut place.counters,
                &mut ledger,
                true,
            )
            .unwrap();
            assert_eq!(
                place.pops[0].consumption.food_history.expected_kcal() - before,
                expected.2
            );
        }
        assert_eq!(place.pops[0].consumption.food_history.expected_kcal(), 1360);
        assert_eq!(
            place.pops[0].consumption.food_out_history.expected_kcal(),
            0
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares both half-run timelines and a reload."
)]
fn ck517_half_cheese_runs_keep_milk_credit_across_month_and_reload() {
    let mut rules = fixtures::rules();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    let cheese_method = &mut rules.buildings[farm_kind].methods[method];
    cheese_method
        .recipes
        .retain(|recipe| matches!(&recipe.input, RecipeInput::Good(id) if id == "cow_milk"));
    cheese_method.recipes[0].extra_inputs.clear();
    cheese_method.recipes[0].work_milli = 1000;
    cheese_method.containers_per_output.clear();
    let milk = fixtures::good(&rules, "cow_milk");
    let cheese = fixtures::good(&rules, "cow_cheese");
    let mut place = fixtures::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.food_history = ck_economy::food_energy::FoodHistory::default();
    place.pops[0].consumption.food_out_history = ck_economy::food_energy::FoodHistory::default();
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    swap_tests::own(&mut place, farm, 0, 1);
    sync_levels(&rules, &mut place.buildings[farm]);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    settle_overflow_tracked(
        &rules,
        &ck_economy::food_plan::AlmsDay::default(),
        &LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        farm,
        milk,
        &[(None, 1)],
        &mut place.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        3_000
    );
    let process = |place: &mut PlaceState| {
        let definition = &rules.buildings[farm_kind];
        let pools = level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
        let staffed = vec![1; pools.len()];
        let mut output = vec![0; rules.goods.len()];
        recipe::settle_goods(
            &rules,
            definition,
            &mut place.buildings[farm],
            &pools,
            &staffed,
            2,
            1,
            1000,
            8,
            &place.prices_milli,
            &mut output,
        )
        .unwrap();
        let rates = food_credit::building_recipe_rates(&rules, definition).unwrap();
        let mut lots =
            food_credit::output_lots(&rules, Some(&rates), &output, Some(&output)).unwrap();
        let emitted = output[cheese];
        if emitted > 0 {
            let portions = food_credit::take_lots(&mut lots[cheese], emitted).unwrap();
            let rows = portions
                .into_iter()
                .map(|lot| (None, lot))
                .collect::<Vec<_>>();
            let mut ledger =
                PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
            settle_overflow_credited(
                &rules,
                &ck_economy::food_plan::AlmsDay::default(),
                &LiveCaps,
                &mut place.pops,
                &mut place.buildings,
                farm,
                cheese,
                &rows,
                &mut place.counters,
                &mut ledger,
                true,
            )
            .unwrap();
        }
        emitted
    };
    let mut same_month = place.clone();
    assert_eq!(process(&mut same_month), 0);
    assert_eq!(process(&mut same_month), 1);
    assert_eq!(
        same_month.pops[0].consumption.food_history.expected_kcal(),
        3_000
    );
    assert_eq!(process(&mut place), 0);
    assert_eq!(
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("cow_milk"),
        Some(&500)
    );
    let mut world = fixtures::world(vec![place]);
    world = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut world).unwrap();
    let place = &mut world.places[0];
    place.pops[0].consumption.food_history.advance_month();
    place.pops[0].consumption.food_out_history.advance_month();
    assert_eq!(process(place), 1);
    assert_eq!(
        place.pops[0].consumption.food_history.forecast_months()[11],
        3_000
    );
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        3_000
    );
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        0
    );
}
