//! Herd capacity.

use super::*;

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
    building.level_records = vec![crate::tests::level(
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

#[test]
fn room_cut_reconciles_held_herd_immediately() {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.herds.get_mut("cattle").unwrap().maximum = 4;
    let cattle_method = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records = vec![
        crate::tests::level(
            0,
            u32::try_from(cattle_method).unwrap(),
            Some("pasture"),
            13,
        ),
        crate::tests::level(
            1,
            u32::try_from(cattle_method).unwrap(),
            Some("pasture"),
            13,
        ),
    ]
    .into();
    building.method_levels.fill(0);
    building.method_levels[cattle_method] = 2;
    building.levels = 2;
    building.units = def.methods[0].size_units + def.methods[cattle_method].size_units;
    building.herds.fill(0);
    building.herds[cattle] = 10;
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: vec![crate::PlannedSource {
            number: 1,
            method: u32::try_from(cattle_method).unwrap(),
            ground: Some("pasture".into()),
        }],
        target: 0,
        grounds: vec![Some("pasture".into())],
        feeders: Vec::new(),
        downsize: None,
    });
    test_offers(def, building);
    crate::swap_tests::own(&mut place, 0, 0, 1);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let mut land = LandCounts::default();
    land.land_cells.insert("pasture".into(), 100);
    land.fertile_cells = 100;
    land.fertile_cells_by_terrain.insert("pasture".into(), 100);
    land.fertility_pm.insert("pasture".into(), 100_000);
    let prices = place.prices_milli.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches_with_estates(
        &rules,
        &mut place,
        &land,
        Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        },
        &prices,
        &mut ledger,
        0,
        Some(&mut book),
        None,
    )
    .unwrap();
    assert_eq!(place.buildings[0].herds[cattle], 8);
    assert_eq!(
        book.estates[&1].buildings[&0]
            [&crate::contracts::Resource::Herd(u32::try_from(cattle).unwrap())],
        8
    );
}

#[test]
fn herd_transition_enforces_the_hard_cap_and_adds_only_new_founders() {
    let (mut rules, mut place) = fixture(1, "oats");
    let farm_definition = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm_definition.herds.get_mut("cattle").unwrap().maximum = 12;
    let method = farm_definition
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let def = farm_definition.clone();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let farm = &mut place.buildings[0];
    farm.method_levels = vec![0; def.methods.len()];
    farm.method_levels[method] = 1;
    farm.level_records = vec![crate::tests::level(
        0,
        u32::try_from(method).unwrap(),
        Some("pasture"),
        13,
    )]
    .into();
    farm.herds.fill(0);
    farm.herds[cattle] = 30;
    let (heads, slaughter, founders, deaths) =
        switching_heads_for(&rules, farm, &def, &farm.method_levels, true, None).unwrap();
    assert_eq!(
        (
            heads[cattle],
            slaughter[cattle],
            founders[cattle],
            deaths[cattle]
        ),
        (24, 0, 0, 6)
    );
    farm.level_records.clear();
    farm.method_levels.fill(0);
    let (heads, slaughter, _, deaths) =
        switching_heads_for(&rules, farm, &def, &farm.method_levels, false, None).unwrap();
    assert_eq!(
        (heads[cattle], slaughter[cattle], deaths[cattle]),
        (30, 0, 0)
    );
    farm.herds[cattle] = 0;
    farm.level_records = vec![crate::tests::level(
        0,
        u32::try_from(method).unwrap(),
        Some("pasture"),
        13,
    )]
    .into();
    farm.method_levels[method] = 1;
    let (heads, _, founders, _) = switching_heads_for(
        &rules,
        farm,
        &def,
        &farm.method_levels,
        true,
        Some(("cattle", 1)),
    )
    .unwrap();
    assert_eq!((heads[cattle], founders[cattle]), (2, 2));
    let mut prices = vec![1; rules.goods.len()];
    prices[crate::tests::good_at(&rules, "cattle")] = 240;
    assert_eq!(
        herd_loss(
            &rules,
            &farm.recipe_state.conditions,
            &vec![0; rules.herd_species.len()],
            &founders,
            &prices
        )
        .unwrap(),
        Fraction::integer(480)
    );
}

#[test]
fn common_herd_does_not_raise_the_margin_and_gain_is_marginal() {
    let stay = Fraction::integer(100);
    let switch = Fraction::integer(150);
    let common = Fraction::integer(500);
    let lost = Fraction::integer(20);
    let staying = stay.add(&common.saturating_sub(&common));
    let switching = switch.add(&common.saturating_sub(&common));
    let threshold = staying
        .add(&staying.mul(&Fraction::ratio(200, 1000)))
        .add(&lost);
    assert_eq!(
        SignedFraction::difference(&switching, &threshold).magnitude,
        Fraction::integer(10)
    );
    assert!(SignedFraction::difference(&switching, &threshold).positive());
}
