//! The herd of a farm whose level of herding is new or too small.

use super::*;

#[test]
fn a_new_herding_record_gets_founders_only_when_the_herd_is_empty() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = Some("pasture".into());
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.herds.fill(0);
    let (heads, gone, founders, dead) = switching_heads_for(
        &rules,
        building,
        def,
        &building.method_levels,
        true,
        Some(("cattle", 1)),
    )
    .unwrap();
    assert_eq!(
        (heads[cattle], gone[cattle], founders[cattle], dead[cattle]),
        (2, 0, 2, 0)
    );
    building.herds = heads;
    let (_, _, founders, _) = switching_heads_for(
        &rules,
        building,
        def,
        &building.method_levels,
        true,
        Some(("cattle", 1)),
    )
    .unwrap();
    assert_eq!(founders[cattle], 0);
}

#[test]
fn switch_hard_cap_kills_overflow_without_slaughter_yield() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records = vec![tests::level(
        0,
        u32::try_from(method).unwrap(),
        Some("pasture"),
        13,
    )]
    .into();
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 60;
    let (heads, slaughter, founders, deaths) =
        switching_heads_for(&rules, building, def, &building.method_levels, true, None).unwrap();
    assert_eq!(
        (
            heads[cattle],
            slaughter[cattle],
            founders[cattle],
            deaths[cattle]
        ),
        (50, 0, 0, 10)
    );
}
