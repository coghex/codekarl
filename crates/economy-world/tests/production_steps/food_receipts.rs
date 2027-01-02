//! Food and wages in the record of what homes receive.

use ck_economy::PlaceProductionLedger;
use ck_economy::food_plan::AlmsDay;
use ck_economy::internal::consumption::settle_overflow_credited;
use ck_economy_consumption::food_energy::food_target;
use ck_economy_production::internal::consumption::LiveCaps;
use ck_economy_production::internal::consumption_tests::payday_credits::settle_claim_class;
use ck_economy_production::internal::testing::pay_committed_wages;
use ck_economy_world::fixtures::daily_accounting_fixture;

#[test]
fn ck458_payday_records_owner_food_and_stock_wages_in_the_receivers_ring() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let good = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[good].kcal = 1000;
    rules.goods[good].pop_limit_milli = 1_000_000;
    let place = &mut state.places[0];
    let n = rules.goods.len();
    let mut ledger = PlaceProductionLedger::new("daily_fixture", n, place.buildings.len());
    let mut output = vec![0; n];
    output[good] = 100;
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        definition,
        1,
        &output,
        &[],
        30,
        &[0, 1000],
    )
    .unwrap();
    for (building, good, contributions) in overflow {
        settle_overflow_credited(
            &rules,
            &AlmsDay::default(),
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            building,
            good,
            &contributions,
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    }
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        100_000
    );
    for _ in 0..11 {
        place.pops[1].consumption.food_history.advance_month();
    }
    let expected = i128::try_from(place.pops[1].consumption.food_history.expected_kcal()).unwrap();
    assert_eq!(
        food_target(&rules.food_energy, 200, 200 * 365 - expected),
        Some(12_000)
    );
    let mut current_output = vec![0; n];
    let mut claims = vec![10_000, 0];
    let mut deferred = Vec::new();
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut current_output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        10_000
    );
}
