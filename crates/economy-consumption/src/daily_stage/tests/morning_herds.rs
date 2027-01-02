//! Morning herd products, slaughter, births, and post-payday herd counts.

use crate::daily_stage::morning_planning::plan_place_morning;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_morning_stage_commits_and_records_slaughter() {
    let mut rules = ck_economy::fixtures::shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = ck_economy::fixtures::good(&rules, "cattle");
    let beef = ck_economy::fixtures::good(&rules, "beef");
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 1;
    building.recipe_state.culture = Some("connachta".into());
    let pools = ck_economy::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[cattle_good] = 1;
    prices[beef] = 1000;
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    assert_eq!(
        morning[farm]
            .herd_preview
            .as_ref()
            .unwrap()
            .recipe_state
            .culture
            .as_deref(),
        Some("connachta")
    );
    assert_eq!(morning[farm].slaughtered[cattle], 1);
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000],
            &[ck_economy::fractions::Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.herds_before[cattle], 1);
    assert_eq!(ledger.herd_slaughter[cattle], 1);
    assert_eq!(ledger.herds_after[cattle], 0);
    assert_eq!(ledger.produced[beef], 220);
    assert_eq!(place.buildings[farm].herds[cattle], 0);
    place.buildings[farm].recipe_state.work_in_hand.insert(
        "butchering".into(),
        ck_economy::WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..Default::default()
        },
    );
    place.buildings[farm].level_records[0].paused = true;
    let mut paused = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    let ledger = paused[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000],
            &[ck_economy::fractions::Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(
        place.buildings[farm].recipe_state.spoiled_milli["beef"],
        110_000
    );
    assert!(
        !place.buildings[farm]
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
}
