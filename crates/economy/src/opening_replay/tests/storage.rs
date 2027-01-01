use super::*;
use crate::{
    StorageIdentity, building_target_cap, daily_capacity, receipt_capacity_ml, storehouse_good_cap,
};

#[test]
fn daily_receipts_follow_all_five_hops_and_only_own_make_is_retained() {
    let mut rules = shipped();
    let g = good(&rules, "barley");
    rules.goods[g].pop_limit_milli = 10_000;
    rules.goods[g].volume_ml = 1;
    let mut place = place(&rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    place.pops[0].cells = crate::population::Population::default();
    place
        .buildings
        .push(farm(&rules, &[("mixed_farming", 1)], "pasture"));
    place
        .buildings
        .push(farm(&rules, &[("brewing", 1)], "pasture"));
    let house = storehouse(&rules, &mut place);
    let source_cap = daily_capacity::good_cap(&rules, &place.buildings[0], g).unwrap();
    let downstream_cap = building_target_cap(&rules, &place.buildings[1], g).unwrap();
    let house_cap = storehouse_good_cap(&rules, &place.buildings[house], g).unwrap();
    place.buildings[0].stock[g] = source_cap - 10;
    place.buildings[1].stock[g] = downstream_cap - 5;
    place.buildings[house].stock[g] = house_cap - 30;
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[g] = house_cap - 30;
    let before = place.clone();
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, 0, g, 100).unwrap(), 35);
    assert_eq!(receipts.today_own_make[0][g], 10);
    assert_eq!(place, before);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    assert_eq!(place.buildings[0].stock[g], source_cap);
    assert_eq!(place.buildings[1].stock[g], downstream_cap);
    assert_eq!(place.pops[0].stock[g], 20);
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[g],
        house_cap - 30
    );
    // The farm's owner takes the storehouse's last room in its own account (CK-661).
    assert_eq!(
        crate::tests::owner_order::account_units(&place, house, 0, g),
        30
    );
    assert_eq!(place.buildings[house].stock[g], house_cap);
    assert_eq!(
        make.kept.iter().map(|m| m[g]).collect::<Vec<_>>(),
        vec![10, 0, 0]
    );
    // All 100 were made there, the 35 lost included.
    assert_eq!(
        make.made.iter().map(|m| m[g]).collect::<Vec<_>>(),
        vec![100, 0, 0]
    );
}

#[test]
fn storage_and_abandoned_buildings_are_excluded_from_downstream() {
    let rules = shipped();
    let g = good(&rules, "hardwood");
    let mut place = place(&rules, 1);
    let source = add_building(&rules, &mut place, "farm", 1);
    for kind in ["barn", "granary"] {
        let index = add_building(&rules, &mut place, kind, 4);
        place.buildings[index].storage = Some(StorageIdentity {
            owner_type: "peasant".into(),
        });
        assert!(building_target_cap(&rules, &place.buildings[index], g).unwrap() > 0);
        assert_eq!(
            receipts::downstream_target(&rules, source, index, &place.buildings[index], g).unwrap(),
            0
        );
    }
    let house = storehouse(&rules, &mut place);
    assert!(building_target_cap(&rules, &place.buildings[house], g).unwrap() > 0);
    assert_eq!(
        receipts::downstream_target(&rules, source, house, &place.buildings[house], g).unwrap(),
        0
    );
    let abandoned = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let index = place.buildings.len();
    place.buildings.push(abandoned);
    assert!(building_target_cap(&rules, &place.buildings[index], g).unwrap() > 0);
    place.buildings[index].abandoned = true;
    assert_eq!(
        receipts::downstream_target(&rules, source, index, &place.buildings[index], g).unwrap(),
        0
    );
}

#[test]
fn historical_alms_order_includes_accounts_and_receipts_and_uses_historical_burn() {
    let mut rules = shipped();
    let g = good(&rules, "oats");
    rules.goods[g].kcal = 100;
    rules.goods[g].pop_limit_milli = 2_000_000;
    rules.goods[g].volume_ml = 1;
    let mut place = place(&rules, 1);
    let prototype = place.pops[0].clone();
    place.pops.resize(7, prototype);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.cells = crate::population::Population::default();
        pop.workers = 1;
        pop.dependents = 0;
    }
    place.pops[0].kind = "labourer".into();
    place.pops[1].stock[g] = 50 * 24;
    place.pops[2].stock[g] = 40 * 24;
    place.pops[2].consumption.pantry_kcal[g] = 30 * 2400;
    place.pops[3].workers = 0;
    place.pops[3].dependents = 3;
    place.pops[3].cells.men.infants = 3;
    place.pops[3].stock[g] = 50 * 2800 / 100;
    place.pops[3].consumption.last_food_burn = 1400;
    place.pops[4].stock[g] = 55 * 24;
    place.pops[5].stock[g] = 40 * 24;
    place.pops[6].workers = 0;
    let house = storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 1, g, 20 * 24);
    let mut receipts = Receipts::new(&rules, &place);
    receipts.pop_other[4][g] = 10 * 24;
    assert_eq!(
        receipts.historical_alms_order(&rules, &place).unwrap(),
        vec![0, 2, 5, 3]
    );
}

/// Nobody lives here, so nobody owns the buildings or takes alms.
fn empty_pops(place: &mut PlaceState) {
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
    }
}

#[test]
fn same_day_receipts_share_indoor_volume() {
    let mut rules = shipped();
    let first = good(&rules, "hemp");
    let second = good(&rules, "linen");
    let building = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let volume = u64::try_from(receipt_capacity_ml(&rules, &building).unwrap()).unwrap();
    for g in [first, second] {
        rules.goods[g].pop_limit_milli = 100_000_000;
        rules.goods[g].volume_ml = volume / 10;
        rules.goods[g].stacked_outside = false;
    }
    let mut place = empty_fixture(&rules, building);
    empty_pops(&mut place);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, 0, first, 7).unwrap(), 0);
    assert_eq!(receipts.route(&rules, &place, 0, second, 7).unwrap(), 4);
    assert_eq!(receipts.today_own_make[0][first], 7);
    assert_eq!(receipts.today_own_make[0][second], 3);
}

#[test]
fn keeper_shortage_outside_stacking_and_communal_target_exception() {
    let mut rules = shipped();
    let g = good(&rules, "oats");
    rules.goods[g].volume_ml = 1_000_000;
    let mut place = place(&rules, 1);
    let barn = add_building(&rules, &mut place, "barn", 2);
    place.buildings[barn].method_levels = vec![2];
    place.buildings[barn].employment[0]
        .jobs
        .insert("keepers".into(), 1);
    empty_pops(&mut place);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, barn, g, 80).unwrap(), 30);
    assert_eq!(receipts.today_own_make[barn][g], 50);
    let straw = good(&rules, "straw");
    rules.goods[straw].stacked_outside = true;
    rules.goods[straw].volume_ml = u64::MAX;
    let farm = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let mut place = empty_fixture(&rules, farm);
    empty_pops(&mut place);
    let cap = daily_capacity::good_cap(&rules, &place.buildings[0], straw).unwrap();
    assert!(cap > 0);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(
        receipts.route(&rules, &place, 0, straw, cap + 1).unwrap(),
        1
    );
    assert_eq!(receipts.today_own_make[0][straw], cap);

    let wood = good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    empty_pops(&mut place);
    let source = add_building(&rules, &mut place, "farm", 0);
    let house = storehouse(&rules, &mut place);
    assert!(crate::storehouse_group(&rules.goods[wood].id).is_none());
    assert!(building_target_cap(&rules, &place.buildings[house], wood).unwrap() > 0);
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, source, wood, 1).unwrap(), 0);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[wood],
        1
    );
}

#[test]
fn ck887_open_feed_takes_the_same_room_from_receipts_of_the_day_as_from_deliveries() {
    let mut rules = shipped();
    let [hemp, husks] = ["hemp", "husks"].map(|id| good(&rules, id));
    (
        rules.goods[hemp].volume_ml,
        rules.goods[hemp].pop_limit_milli,
    ) = (1000, 10_000_000);
    rules.goods[hemp].stacked_outside = false;
    let mut place = empty_fixture(&rules, farm(&rules, &[], "pasture"));
    place.buildings.clear();
    let pop = &mut place.pops[0];
    (pop.workers, pop.dependents) = (1, 0);
    crate::fixtures::clear_fixture_pop_stock(pop);
    pop.stock[hemp] = 700;
    let mut receipts = Receipts::new(&rules, &place);
    receipts.pop_other[0][hemp] = 19;
    let fits = |place: &PlaceState| {
        let mut home = place.pops[0].clone();
        home.stock[hemp] += 19;
        let left = crate::receive_pop(&rules, &mut home, hemp, 1).unwrap();
        let takes = receipts.home_takes(&rules, place, 0, hemp).unwrap();
        assert_eq!(takes, left == 0);
        takes
    };
    assert!(fits(&place));
    place.pops[0].consumption.open_feed = stored_feed::tests::lying(&rules, husks, 875, 0);
    assert!(!fits(&place));
}
