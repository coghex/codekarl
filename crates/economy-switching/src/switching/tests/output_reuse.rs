//! CK-620: exact monthly rows and mixed-maturity look references.

use super::*;

#[test]
fn ck620_mixed_capacity_look_matches_accepted_order_and_after() {
    let (mut rules, mut place, land, prices) = capacity_review_fixture();
    crate::fixtures::without_byproducts(&mut rules);
    let mut young = place.buildings[0].level_records[0].clone();
    young.number = 1;
    young.paydays = 2;
    let building = &mut place.buildings[0];
    building.level_records.push(young);
    building.levels = 2;
    building.units = 10;
    building.method_levels[0] = 2;
    let def = definition(&rules, building).unwrap();
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    test_offers(def, building);
    crate::tests::stock_fixture_upkeep(&rules, building);
    place.pops[0].workers = 10;
    let employed = &mut place.buildings[0].employment[0];
    employed.workers = 10;
    employed.jobs.insert("maker".into(), 10);
    place.pops[0].employment[0] = employed.clone();

    let orders = BTreeMap::from([("oats".into(), 100_000)]);
    let [one, eight] = [1, 8].map(|threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut context = PlaceLookContext::new(
                    &rules,
                    &place,
                    &land,
                    &orders,
                    12,
                    Some(768),
                    &prices,
                    None,
                )
                .unwrap();
                context.collect_after = true;
                look_in_year_with_context(
                    &rules,
                    &place,
                    &land,
                    0,
                    12,
                    Some(768),
                    &prices,
                    &orders,
                    0,
                    Some(&context),
                )
                .unwrap()
            })
    });
    assert!(!one.moves.is_empty());
    assert_eq!(one.after.len(), one.moves.len());
    assert_eq!(one, eight);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-776 marks every move that makes something, as all of these do, and lists the feeders of a set, of which these have none.
    // CK-778 adds `local_tools` to each building's state. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    let listed = format!("{one:?}")
        .replace(", makes_more: true", "")
        .replace(", keeps_food: true", "")
        .replace(", feeders: []", "");
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    assert_eq!(ck_sim::fnv1a(listed.as_bytes()), 0xefd1_2a28_bbfe_b8e5);
}
