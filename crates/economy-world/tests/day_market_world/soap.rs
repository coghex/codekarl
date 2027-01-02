//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy::internal::consumption::ledger_ops::comfort::comfort_groups;
use ck_economy::internal::market_tests::{comfort_group_store, comfort_supply};
use ck_economy::{EconomyState, Rules};
use ck_economy_market::internal::testing::Destination;
use ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_with_ledger;
use ck_sim::Date;

fn soap_household(rules: &Rules, kind: &str, people: u64, soap_stock: u64) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    kind.clone_into(&mut pop.kind);
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    pop.stock[good_at(rules, "soap")] = soap_stock;
    pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    state
}

#[test]
fn ck820_monks_keep_order_and_burn_eleven_pounds_in_twenty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let soap = good_at(&rules, "soap");

    // 100 clergy keep ceil(100 * 50 * 240 * 15 / 130) = 138,462 thousandths of washing.
    let state = soap_household(&rules, "clergy", 100, 0);
    let groups = comfort_groups(
        &rules,
        &state.places[0].pops[0],
        None,
        &state.places[0].prices_milli,
    )
    .unwrap();
    let washing = groups
        .iter()
        .find(|group| comfort_supply(group, soap).is_some())
        .expect("clergy keep a washing group");
    assert_eq!(comfort_group_store(washing), 138_462);
    assert_eq!(washing.store_units(soap), Some(139));

    // With 0 soap and enough wealth/oats for comforts, 100 monks order what they lack (139 lb).
    let mut rich = state.clone();
    rich.places[0].pops[0].stock[good_at(&rules, "oats")] = 50_000;
    let funded = ck_economy_market::internal::testing::funded_at_opening(
        &rules,
        &rich.places[0],
        &rich.places[0].prices_milli,
    )
    .unwrap();
    let ordered: u128 = funded.as_ref().unwrap()[0]
        .iter()
        .filter(|row| row.destination == Destination::Household(soap))
        .map(|row| row.units)
        .sum();
    assert_eq!(ordered, 139);

    // Burning 20 days at 5,500 millionths/day per monk = 11 pounds total, zero remainder.
    let mut burn_state = soap_household(&rules, "clergy", 100, 200);
    let mut total_burned = 0_u64;
    for day_idx in 1..=20 {
        let ledger = run_daily_consumption_with_ledger(
            &rules,
            &mut burn_state,
            Date {
                year: 768,
                month: 1,
                day: day_idx,
                hour: 12,
            },
        )
        .unwrap()
        .1;
        total_burned += ledger.ticked[soap];
    }
    assert_eq!(total_burned, 11);
    assert_eq!(burn_state.places[0].pops[0].stock[soap], 189);
    assert_eq!(
        burn_state.places[0].pops[0].consumption.ticking_carries[soap],
        0
    );

    // Labourers and peasants keep, order, and burn no soap.
    for kind in ["labourer", "peasant"] {
        let mut other = soap_household(&rules, kind, 100, 50);
        let groups = comfort_groups(
            &rules,
            &other.places[0].pops[0],
            None,
            &other.places[0].prices_milli,
        )
        .unwrap();
        assert!(
            groups.iter().all(|g| comfort_supply(g, soap).is_none()),
            "{kind}"
        );
        let ledger = run_daily_consumption_with_ledger(
            &rules,
            &mut other,
            Date {
                year: 768,
                month: 1,
                day: 2,
                hour: 12,
            },
        )
        .unwrap()
        .1;
        assert_eq!(ledger.ticked[soap], 0, "{kind}");
        assert_eq!(other.places[0].pops[0].stock[soap], 50, "{kind}");
    }
}
