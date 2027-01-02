//! Production comparison tests without fabric category labels (moved from `ck-economy` in CK-924).

use std::path::Path;

use ck_sim::days_in_month;

use super::*;

/// Steps the production fixture from 1 January 768 with and without the fabric labels, through the last of these days, and
/// compares the two at the end.
fn compare_production_without_fabric_labels(days: impl Iterator<Item = Date>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    flatten_pasture(&mut rules);
    let mut unlabelled = rules.clone();
    // Vehicles are built from the fabric category.
    unlabelled.vehicles.clear();
    for good in &mut unlabelled.goods {
        good.tags.retain(|tag| tag != "fabric");
        good.supplies.remove("fabric");
    }
    let mut left = shipped_production_fixture(&rules);
    left.places[0].price_drift_carries = vec![0; rules.goods.len()];
    left.places[0].prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut left.places[0].pops {
        pop.workers = 100;
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    prepare_test_people(&mut left.places[0]);
    let mut right = left.clone();
    let mut produced = [0_u64; 2];
    for date in days {
        for (total, rules, state) in [(0, &rules, &mut left), (1, &unlabelled, &mut right)] {
            let ledger = run_daily_economy(rules, state, date).unwrap();
            produced[total] += ledger.produced.iter().sum::<u64>();
        }
    }
    assert!(produced.iter().all(|units| *units > 0));
    assert_eq!(left, right);
}

fn days_of_768(months: std::ops::RangeInclusive<u8>) -> impl Iterator<Item = Date> {
    months.flat_map(|month| {
        (1..=days_in_month(768, month).unwrap()).map(move |day| Date {
            year: 768,
            month,
            day,
            hour: 12,
        })
    })
}

/// CK-676: January and the payday that closes it.
#[test]
fn category_labels_do_not_change_a_month_of_production() {
    compare_production_without_fabric_labels(days_of_768(1..=2).take(32));
}

#[test]
#[ignore = "year-scale: steps a fixture year twice; it runs only in the methods.year group, and only when the owner asks for it"]
fn category_labels_do_not_change_production() {
    compare_production_without_fabric_labels(days_of_768(1..=12));
}
