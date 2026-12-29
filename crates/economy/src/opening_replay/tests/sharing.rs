use super::*;
use crate::{StorageIdentity, building_target_cap, daily_capacity, receipt_capacity_ml};

fn sharing_rules() -> Rules {
    let mut rules = shipped();
    let x = good(&rules, "barley");
    rules.goods[x].pop_limit_milli = 10_000;
    rules.goods[x].volume_ml = 1;
    rules.goods[x].stacked_outside = false;
    rules
}

fn sharing_place(rules: &Rules, rooms: [u64; 3], middle: &[(&str, u32)]) -> PlaceState {
    let x = good(rules, "barley");
    let mut place = place(rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    place.pops[0].cells = crate::population::Population::default();
    place.buildings.push(farm(
        rules,
        &[("mixed_farming", 1), ("beekeeping", 1)],
        "pasture",
    ));
    place.buildings[0].stock[x] = daily_capacity::good_cap(rules, &place.buildings[0], x).unwrap();
    for (methods, room) in [&[("brewing", 1)][..], middle, &[("brewing", 1)][..]]
        .into_iter()
        .zip(rooms)
    {
        let mut building = farm(rules, methods, "pasture");
        let target = building_target_cap(rules, &building, x).unwrap();
        assert!(target >= 5);
        assert!(receipt_capacity_ml(rules, &building).unwrap() > u128::from(target));
        building.stock[x] = target - room;
        place.buildings.push(building);
    }
    place
}

fn commit(rules: &Rules, receipts: Receipts, place: &mut PlaceState) {
    let mut make = MonthMake::new(rules, place).unwrap();
    receipts.commit(rules, place, &mut make).unwrap();
    assert!(make.kept.iter().flatten().all(|&units| units == 0));
}

#[test]
fn daily_surplus_is_shared_with_caps_and_ordered_odd_units() {
    let rules = sharing_rules();
    let x = good(&rules, "barley");
    for (rooms, offered, expected) in [
        ([5, 5, 5], 20, [5, 5, 5]),
        ([5, 5, 5], 6, [2, 2, 2]),
        ([5, 5, 5], 7, [3, 2, 2]),
        ([5, 5, 5], 2, [1, 1, 0]),
        ([1, 5, 5], 9, [1, 4, 4]),
        ([1, 5, 5], 6, [1, 3, 2]),
        ([0, 5, 5], 5, [0, 3, 2]),
    ] {
        let mut place = sharing_place(&rules, rooms, &[("brewing", 1)]);
        let before = place.clone();
        let mut receipts = Receipts::new(&rules, &place);
        let total = rooms.iter().sum::<u64>();
        assert_eq!(
            receipts.operational_room(&rules, &place, 0, x).unwrap(),
            u128::from(total),
            "rooms {rooms:?}"
        );
        // Unallocated units proceed to alms through the normal five-hop route.
        assert_eq!(receipts.route(&rules, &place, 0, x, offered).unwrap(), 0);
        assert_eq!(place, before);
        commit(&rules, receipts, &mut place);
        let booked: [u64; 3] = std::array::from_fn(|i| {
            place.buildings[i + 1].stock[x] - before.buildings[i + 1].stock[x]
        });
        assert_eq!(booked, expected, "rooms {rooms:?}, offer {offered}");
        assert_eq!(booked.iter().sum::<u64>(), offered.min(total));
        assert_eq!(place.pops[0].stock[x], offered.saturating_sub(total));
        assert_eq!(place.buildings[0].stock[x], before.buildings[0].stock[x]);
    }
}

#[test]
fn earlier_downstream_receipt_limits_the_middle_buildings_share() {
    let mut rules = sharing_rules();
    let (x, y) = (good(&rules, "barley"), good(&rules, "honey"));
    rules.goods[y].pop_limit_milli = 1;
    rules.goods[y].stacked_outside = false;
    let mut place = sharing_place(&rules, [5; 3], &[("brewing", 1), ("mead_making", 1)]);
    let capacity = receipt_capacity_ml(&rules, &place.buildings[2]).unwrap();
    rules.goods[y].volume_ml =
        u64::try_from(capacity - u128::from(place.buildings[2].stock[x]) - 1).unwrap();
    assert_eq!(
        daily_capacity::good_cap(&rules, &place.buildings[0], y).unwrap(),
        0
    );
    assert_eq!(
        building_target_cap(&rules, &place.buildings[1], y).unwrap(),
        0
    );
    assert_eq!(
        building_target_cap(&rules, &place.buildings[3], y).unwrap(),
        0
    );
    assert!(building_target_cap(&rules, &place.buildings[2], y).unwrap() > 0);
    let before = place.clone();
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.operational_room(&rules, &place, 0, x).unwrap(), 15);
    assert_eq!(
        receipts
            .route_operational(
                &rules,
                &place,
                &mut WorkersPart::new(&rules, &place).unwrap(),
                0,
                Origin::Raw,
                (y, 1)
            )
            .unwrap(),
        0
    );
    assert_eq!(receipts.operational_room(&rules, &place, 0, x).unwrap(), 11);
    assert_eq!(receipts.route(&rules, &place, 0, x, 9).unwrap(), 0);
    assert_eq!(place, before);
    commit(&rules, receipts, &mut place);
    let booked: [u64; 3] =
        std::array::from_fn(|i| place.buildings[i + 1].stock[x] - before.buildings[i + 1].stock[x]);
    assert_eq!(booked, [4, 1, 4]);
    assert_eq!(place.buildings[2].stock[y], 1);
    for index in [0, 1, 3] {
        assert_eq!(place.buildings[index].stock[y], 0);
    }
    assert_eq!(place.pops[0].stock[x], 0);
    let occupied = place.buildings[2]
        .stock
        .iter()
        .zip(&rules.goods)
        .filter(|(_, good)| !good.stacked_outside)
        .map(|(&units, good)| u128::from(units) * u128::from(good.volume_ml))
        .sum::<u128>();
    assert_eq!(occupied, capacity);
}

#[test]
fn ineligible_buildings_take_no_share_of_the_second_hop() {
    let rules = sharing_rules();
    let x = good(&rules, "barley");
    let mut place = sharing_place(&rules, [5; 3], &[("brewing", 1)]);
    let mut abandoned = farm(&rules, &[("brewing", 1)], "pasture");
    assert!(building_target_cap(&rules, &abandoned, x).unwrap() >= 5);
    abandoned.abandoned = true;
    place.buildings.push(abandoned);
    let house = storehouse(&rules, &mut place);
    let barn = add_building(&rules, &mut place, "barn", 4);
    place.buildings[barn].storage = Some(StorageIdentity {
        owner_type: "peasant".into(),
    });
    place.buildings[barn].employment[0]
        .jobs
        .insert("keepers".into(), 4);
    let no_target = farm(&rules, &[("mixed_farming", 1)], "pasture");
    assert_eq!(building_target_cap(&rules, &no_target, x).unwrap(), 0);
    place.buildings.push(no_target);
    let before = place.clone();
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.operational_room(&rules, &place, 0, x).unwrap(), 15);
    assert_eq!(
        receipts
            .route_operational(
                &rules,
                &place,
                &mut WorkersPart::new(&rules, &place).unwrap(),
                0,
                Origin::Raw,
                (x, 6)
            )
            .unwrap(),
        0
    );
    commit(&rules, receipts, &mut place);
    let booked = place
        .buildings
        .iter()
        .zip(&before.buildings)
        .map(|(after, before)| after.stock[x] - before.stock[x])
        .collect::<Vec<_>>();
    assert_eq!(booked, vec![0, 2, 2, 2, 0, 0, 0, 0]);
    assert_eq!(
        place.buildings[house].storehouse_accounts,
        before.buildings[house].storehouse_accounts
    );
    assert_eq!(place.pops, before.pops);
}
