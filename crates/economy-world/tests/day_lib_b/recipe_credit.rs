//! Tests for recipe credit.

use super::*;

#[test]
fn ck517_cheese_from_made_bought_or_granted_milk_credits_only_the_milk() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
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
    rules.buildings[farm_kind].methods[method]
        .containers_per_output
        .clear();
    let milk = good_at(&rules, "cow_milk");
    // Milk that keeps is made into cheese at noon, before the homes eat (CK-792).
    rules.goods[milk].spoil_ppm = 0;
    let cheese = good_at(&rules, "cow_cheese");
    let salt = good_at(&rules, "sea_salt");
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].employment.truncate(1);
    place.pops[0].consumption.food_history = food_energy::FoodHistory::default();
    place.pops[0].consumption.food_out_history = food_energy::FoodHistory::default();
    let farm = &mut place.buildings[0];
    farm.employment.truncate(1);
    farm.employment[0].workers = 1;
    farm.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
    farm.method_levels.fill(0);
    farm.method_levels[method] = 1;
    farm.levels = 1;
    farm.units = 1;
    farm.stock.fill(0);
    farm.stock[salt] = 10;
    farm.wage_offers.clear();
    sync_levels(&rules, farm);
    place.pops[0].employment[0] = farm.employment[0].clone();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    for source in ["made", "bought", "granted"] {
        let mut trial = state.clone();
        let place = &mut trial.places[0];
        if source == "made" {
            let mut ledger =
                PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
            settle_overflow_tracked(
                &rules,
                &ck_economy::internal::food_plan::AlmsDay::default(),
                &ck_economy_production::internal::stores::LiveCaps,
                &mut place.pops,
                &mut place.buildings,
                0,
                milk,
                &[(None, 3)],
                &mut place.counters,
                &mut ledger,
                true,
            )
            .unwrap();
            assert_eq!(
                place.pops[0].consumption.food_history.expected_kcal(),
                9_000
            );
        } else {
            place.buildings[0].stock[milk] = 3;
        }
        let ledger = run_daily_economy(
            &rules,
            &mut trial,
            Date {
                year: 768,
                month: 9,
                day: 2,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(ledger.produced[cheese], 3, "{source}");
        let pop = &trial.places[0].pops[0];
        assert_eq!(
            pop.consumption.food_history.expected_kcal(),
            if source == "made" { 9_000 } else { 0 },
            "{source}"
        );
        assert_eq!(
            pop.consumption.food_out_history.expected_kcal(),
            0,
            "{source}"
        );
    }
}
