use super::*;

pub(super) struct RouteFixture {
    pub(super) rules: Rules,
    pub(super) place: PlaceState,
    pub(super) good: usize,
    house: usize,
    owned: usize,
    granary: usize,
    church: usize,
}

pub(super) fn route_rules() -> Rules {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 1000;
    for id in ["oats", "barley"] {
        let g = good(&rules, id);
        rules.goods[g].volume_ml = 1;
        rules.goods[g].stacked_outside = false;
    }
    let oats = good(&rules, "oats");
    rules.goods[oats].pop_limit_milli = 10_000;
    rules
}

pub(super) fn storage_building(rules: &Rules, place: &mut PlaceState, kind: &str) -> usize {
    let index = add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.storage = Some(StorageIdentity {
        owner_type: "peasant".into(),
    });
    staffed(place, index, 0, "keepers", 1);
    index
}

pub(super) fn building_room(rules: &Rules, place: &mut PlaceState, b: usize, room: u64) {
    let filler = good(rules, "barley");
    let capacity = u64::try_from(receipt_capacity_ml(rules, &place.buildings[b]).unwrap()).unwrap();
    place.buildings[b].stock[filler] = capacity - room;
}

pub(super) fn one_person_pops(place: &mut PlaceState) {
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
    }
}

pub(super) fn six_hops(room: [u64; 6]) -> RouteFixture {
    let rules = route_rules();
    let g = good(&rules, "oats");
    let filler = good(&rules, "barley");
    let mut place = fixture(&rules, "farm", 0, 3);
    place.buildings[0].heir = Some(1);
    one_person_pops(&mut place);
    let owned = working_building(&rules, &mut place, "farm", 0, 1);
    place.buildings[owned].heir = Some(0);
    let granary = storage_building(&rules, &mut place, "granary");
    let church = working_building(&rules, &mut place, "monastery", 0, 1);
    place.buildings[church].heir = Some(1);
    let house = storehouse(&rules, &mut place);
    place.pops[0].stock[filler] = 720_000 - room[0];
    place.pops[1].stock[filler] = 720_000;
    place.pops[2].stock[filler] = 720_000 - room[5];
    building_room(&rules, &mut place, owned, room[2]);
    building_room(&rules, &mut place, granary, room[3]);
    building_room(&rules, &mut place, church, room[4]);
    let building = &mut place.buildings[house];
    let accounts = building.storehouse_accounts.as_mut().unwrap();
    accounts.pops[0][g] = 1;
    accounts.communal[filler] = 36_000_000 - 1 - room[1];
    building.stock[g] = 1;
    building.stock[filler] = accounts.communal[filler];
    RouteFixture {
        rules,
        place,
        good: g,
        house,
        owned,
        granary,
        church,
    }
}

#[test]
fn aged_pay_moves_through_all_six_hops() {
    let RouteFixture {
        rules,
        mut place,
        good: g,
        house,
        owned,
        granary,
        church,
    } = six_hops([2, 2, 3, 2, 1, 1]);
    let key = u32::try_from(g).unwrap();
    place.buildings[0].stock[g] = 12;
    place.buildings[0]
        .recipe_state
        .stock_spoilage
        .set(key, 600_000);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(key, 30_000);
    let before = place.clone();
    let mut make = made_and_kept(&rules, &place, &[(0, g, 12)]);
    let mut payday = Payday::new(&rules, &place);
    let ledger = pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(place.pops[0].stock[g], 2);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 100_000);
    let house = &place.buildings[house];
    assert_eq!(house.stock[g], 3);
    assert_eq!(house.storehouse_accounts.as_ref().unwrap().pops[0][g], 3);
    assert_eq!(house.recipe_state.account_spoilage[&0].get(key), 130_000);
    assert_eq!(house.recipe_state.stock_spoilage, Ages::default());
    for (b, units, age) in [
        (owned, 3, 150_000),
        (granary, 2, 100_000),
        (church, 1, 50_000),
    ] {
        assert_eq!(place.buildings[b].stock[g], units);
        assert_eq!(place.buildings[b].recipe_state.stock_spoilage.get(key), age);
    }
    assert_eq!(place.pops[2].stock[g], 1);
    assert_eq!(place.pops[2].consumption.stock_spoilage.get(key), 50_000);
    assert_eq!(place.buildings[0].stock[g], 0);
    assert_eq!(place.buildings[0].recipe_state.stock_spoilage.get(key), 0);
    assert_eq!(ledger.overflow_loss[g], 1);
    holding_only_changes(&before, &place);
}

#[test]
fn every_hop_full_drops_all_surplus() {
    let RouteFixture {
        rules,
        mut place,
        good: g,
        ..
    } = six_hops([0; 6]);
    let mut payday = Payday::new(&rules, &place);
    let ledger = make_and_pay(&rules, &mut place, &mut payday, g, 12);
    assert_eq!(ledger.overflow_loss[g], 12);
    assert_eq!(place.buildings[0].stock[g], 0);
    assert!(place.pops.iter().all(|p| p.stock[g] == 0));
}

#[test]
fn workers_without_ownership_route_to_employers_before_alms() {
    let rules = route_rules();
    let g = good(&rules, "oats");
    let filler = good(&rules, "barley");
    let mut place = fixture(&rules, "farm", 0, 2);
    place.pops[0].kind = "labourer".into();
    one_person_pops(&mut place);
    place.pops[0].stock[filler] = 720_000;
    let employer = working_building(&rules, &mut place, "farm", 0, 1);
    place.buildings[employer].heir = Some(1);
    staffed(&mut place, employer, 0, "peasant_labour", 1);
    building_room(&rules, &mut place, employer, 2);
    // The farm that pays is an employer too, with room for one once the four are out of it (CK-709).
    building_room(&rules, &mut place, 0, 1);
    assert!(
        (0..place.buildings.len())
            .all(|b| crate::owner_shares_readonly(&place, b).unwrap().0[0] == 0)
    );
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 4);
    assert_eq!(place.buildings[employer].stock[g], 2);
    assert_eq!(place.buildings[0].stock[g], 1);
    assert_eq!(place.pops[1].stock[g], 1);
}

#[test]
fn owned_church_is_tried_at_hop_two_and_other_churches_share_by_levels() {
    let rules = route_rules();
    let g = good(&rules, "oats");
    let filler = good(&rules, "barley");
    let mut place = fixture(&rules, "farm", 0, 2);
    one_person_pops(&mut place);
    place.pops[0].stock[filler] = 720_000;
    let owned = working_building(&rules, &mut place, "monastery", 0, 1);
    let first = working_building(&rules, &mut place, "monastery", 0, 1);
    let second = working_building(&rules, &mut place, "monastery", 0, 2);
    place.buildings[owned].heir = Some(0);
    place.buildings[first].heir = Some(1);
    place.buildings[second].heir = Some(1);
    building_room(&rules, &mut place, owned, 1);
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 7);
    assert_eq!(place.buildings[owned].stock[g], 1);
    assert_eq!(place.buildings[first].stock[g], 2);
    assert_eq!(place.buildings[second].stock[g], 4);
    assert_eq!(place.pops[1].stock[g], 0);
}

#[test]
fn granaries_precede_barns_in_descending_owner_share_then_index_order() {
    let rules = route_rules();
    let g = good(&rules, "oats");
    let filler = good(&rules, "barley");
    let mut place = fixture(&rules, "farm", 0, 3);
    place.pops[2].kind = "peasant".into();
    place.buildings[0].heir = Some(1);
    one_person_pops(&mut place);
    place.pops[0].stock[filler] = 720_000;
    let barn = storage_building(&rules, &mut place, "barn");
    let smaller_share = storage_building(&rules, &mut place, "granary");
    let first = storage_building(&rules, &mut place, "granary");
    let second = storage_building(&rules, &mut place, "granary");
    for b in [barn, first, second] {
        place.buildings[b].heir = Some(0);
    }
    for b in [barn, smaller_share, first, second] {
        building_room(&rules, &mut place, b, 1);
    }
    assert_eq!(
        crate::owner_shares_readonly(&place, smaller_share)
            .unwrap()
            .0[0],
        500
    );
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 1);
    assert_eq!(place.buildings[first].stock[g], 1);
    assert_eq!(place.buildings[second].stock[g], 0);
    assert_eq!(place.buildings[smaller_share].stock[g], 0);
    assert_eq!(place.buildings[barn].stock[g], 0);
    make_and_pay(&rules, &mut place, &mut payday, g, 1);
    assert_eq!(place.buildings[second].stock[g], 1);
    assert_eq!(place.buildings[smaller_share].stock[g], 0);
    assert_eq!(place.buildings[barn].stock[g], 0);
    make_and_pay(&rules, &mut place, &mut payday, g, 2);
    assert_eq!(place.buildings[smaller_share].stock[g], 1);
    assert_eq!(place.buildings[barn].stock[g], 1);
}

#[test]
fn payday_alms_use_the_historical_burn_and_pantry() {
    let rules = route_rules();
    let g = good(&rules, "oats");
    let filler = good(&rules, "barley");
    let mut place = fixture(&rules, "farm", 0, 3);
    place.buildings[0].heir = Some(1);
    one_person_pops(&mut place);
    place.pops[0].stock[filler] = 720_000;
    building_room(&rules, &mut place, 0, 0);
    place.pops[1].kind = "peasant".into();
    place.pops[2].kind = "peasant".into();
    place.pops[1].consumption.pantry_kcal[g] = 1_000_000;
    place.pops[1].consumption.last_food_burn = 1;
    place.pops[2].stock[g] = 1;
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 1);
    assert_eq!(place.pops[1].stock[g], 1);
    assert_eq!(place.pops[2].stock[g], 1);
    assert_eq!(place.pops[1].consumption.pantry_kcal[g], 1_000_000);
    assert_eq!(place.pops[1].consumption.last_food_burn, 1);
}
