//! Tests for production staffing.

use crate::fixtures::{daily_accounting_fixture, install_fixture_herds, tiny_rules};
use crate::start_formulas::starting_method_output;
use crate::wage_payments::pay_committed_wages;
use crate::{FarmlandQuality, ProductionJob};
use std::collections::BTreeMap;

#[test]
fn ordinary_output_estimates_use_crop_suitability_without_herd_credit() {
    let mut rules = tiny_rules();
    install_fixture_herds(&mut rules);
    let method = &rules.buildings[0].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "beef",
            1100,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        ),
        Ok(1100)
    );
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        ),
        Ok(300)
    );
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(275)
        ),
        Ok(150)
    );
    assert!(
        starting_method_output(
            &rules,
            &rules.buildings[0],
            method,
            "food",
            300,
            Some("pasture"),
            &FarmlandQuality::uniform(275)
        )
        .unwrap()
            < starting_method_output(
                &rules,
                &rules.buildings[0],
                method,
                "food",
                300,
                Some("pasture"),
                &FarmlandQuality::uniform(550)
            )
            .unwrap()
    );
}

#[test]
fn weighted_wages_use_staffed_job_days() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.goods[0].pop_limit_milli = 2_000_000;
    let definition = &mut rules.buildings[0];
    definition.methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "steward".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "field_hands".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        },
    ];
    let definition = definition.clone();
    let place = &mut state.places[0];
    place.pops[0].stock.fill(0);
    place.pops[1].stock.fill(0);
    let building = &mut place.buildings[1];

    building.fee_pending = vec![0; rules.goods.len()];
    building.employment[0].jobs.insert("steward".into(), 1);
    building.employment[1].jobs.insert("field_hands".into(), 1);
    building.wage_offers = BTreeMap::from([("steward".into(), 900), ("field_hands".into(), 600)]);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 1300;
    let overflow = pay_committed_wages(
        &rules,
        &vec![1; rules.goods.len()],
        &mut place.pops,
        building,
        &definition,
        1,
        &output,
        &[0, 10],
        30,
        &[0, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!((place.pops[0].stock[0], place.pops[1].stock[0]), (900, 400));
}
