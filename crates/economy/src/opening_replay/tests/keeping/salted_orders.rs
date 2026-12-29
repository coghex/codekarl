//! In the year before the start salters stop at what the place wants, as in play (CK-835).

use super::*;
use crate::daily_recipe::keeping::is_fresh;

const SALTED: &str = "salted_meat";

/// A place that wants 1,428 pounds of salted meat and has 1,000, with two farms that have a salter and fresh pork for 300 pounds.
fn two_salters(rules: &mut Rules) -> PlaceState {
    let salted = good(rules, SALTED);
    rules.goods[salted].stacked_outside = true;
    let maker = || farm(rules, &[("meat_salting", 1)], "pasture");
    let mut place = empty_fixture(rules, maker());
    place.buildings.push(maker());
    place.pops[0].employment.push(Employment::default());
    for b in 0..2 {
        place.buildings[b].units = 100;
        let held = [("pork", 400), ("sea_salt", 100), ("hardwood", 500)];
        stock(rules, &mut place, b, &held);
    }
    place.pops[0].stock[salted] = 1000;
    place.salted_meat_orders = 1428;
    place
}

/// An evening in which each farm has work for so many pounds, with so much on its way to the first and with these calories open at home and on
/// plates. It returns what each made.
fn evening(
    rules: &Rules,
    case: &mut Case,
    pounds: [u64; 2],
    coming: u64,
    (open, on_plates): (u64, u64),
) -> [u64; 2] {
    let (salted, salting) = (good(rules, SALTED), method(rules, "meat_salting"));
    for (b, pounds) in pounds.into_iter().enumerate() {
        case.production.work[b][salting] = Ratio::from_unsigned(u128::from(pounds) * 20, 1000);
    }
    let mut homes = Households::new(rules, &case.place).unwrap();
    homes.pops[0].food[salted].kcal = open;
    let mut receipts = Receipts::new(rules, &case.place);
    if coming > 0 {
        case.ledger.gross_raw[salted] += coming;
        case.ledger.gross_produced[salted] += coming;
        let lot = (salted, coming);
        receipts
            .route_alone(rules, &case.place, 0, Origin::Raw, lot)
            .unwrap();
    }
    let before = [0, 1].map(|b| case.make.made[b][salted]);
    let mut food_made = FoodMade::new(rules, &case.place, date(770, 12, 31, 0)).unwrap();
    keep_in_the_evening(
        rules,
        &mut case.place,
        (day(), 0),
        &homes,
        &mut case.production,
        &mut case.pantries,
        receipts,
        &mut case.credit,
        &mut case.make,
        &mut case.ledger,
        &mut food_made,
        on_plates.into(),
    )
    .unwrap();
    [0, 1].map(|b| case.make.made[b][salted] - before[b])
}

#[test]
fn the_salters_of_the_year_before_share_what_the_place_wants() {
    let mut rules = shipped();
    let place = two_salters(&mut rules);
    for (pounds, coming, made) in [
        ([300, 300], 0, [300, 128]),
        ([100, 300], 0, [100, 300]),
        ([0, 300], 0, [0, 300]),
        ([300, 300], 28, [328, 100]),
    ] {
        let mut case = Case::new(&rules, place.clone());
        let all = evening(&rules, &mut case, pounds, coming, (0, 0));
        assert_eq!(all, made, "{pounds:?} {coming}");
        // On the next evening there is work again, but only for what is wanted still.
        let left = 1428 - 1000 - all[0] - all[1];
        let more = evening(&rules, &mut case, [0, 50], 0, (0, 0));
        assert_eq!(more, [0, left.min(50)]);
        case.finish(&rules);
    }
}

#[test]
fn nothing_is_taken_for_salting_that_nobody_wants() {
    let mut rules = shipped();
    let mut place = two_salters(&mut rules);
    place.salted_meat_orders = 1000;
    let mut case = Case::new(&rules, place.clone());
    assert_eq!(evening(&rules, &mut case, [300, 300], 0, (0, 0)), [0, 0]);
    assert_eq!(case.place, place);
    assert!(case.ledger.recipe_opened.iter().all(|&units| units == 0));
}

#[test]
fn a_plate_leaves_room_for_part_of_a_batch() {
    let mut rules = shipped();
    let mut place = two_salters(&mut rules);
    let salted = good(&rules, SALTED);
    let pound = rules.goods[salted].kcal;
    place.salted_meat_orders = 1001;
    let mut case = Case::new(&rules, place);
    // Half of the open pound is on a plate.
    let half = (pound, pound / 2);
    assert_eq!(evening(&rules, &mut case, [300, 300], 0, half), [0, 0]);
    let salting = method(&rules, "meat_salting");
    let carry = |case: &Case| [0, 1].map(|b| case.production.carry[b][salting][salted].clone());
    assert_eq!(
        carry(&case),
        [Ratio::from_unsigned(1, 2), Ratio::from_unsigned(0, 1)]
    );
    // The half pound that is made counts, so nothing more is wanted.
    let place = case.place.clone();
    let after = (pound / 2, 0);
    assert_eq!(evening(&rules, &mut case, [300, 300], 0, after), [0, 0]);
    assert_eq!(
        (carry(&case), case.place),
        (
            [Ratio::from_unsigned(1, 2), Ratio::from_unsigned(0, 1)],
            place
        )
    );
}

#[test]
fn both_years_before_the_start_go_by_the_same_orders() {
    let mut rules = shipped();
    let salted = good(&rules, SALTED);
    // Pork comes in all year, and the people live on oats and eat no meat.
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("oats".into(), 1000)]);
    }
    crate::fixtures::enrich(&mut rules, "oats");
    for good in rules.goods.iter_mut().filter(|good| is_fresh(good)) {
        good.stacked_outside = true;
    }
    rules.goods[salted].stacked_outside = true;
    let fishing = method_mut(&mut rules, "sea_fishing");
    only_output(fishing, "pork", 7300);
    fishing.resource = "none".into();
    let year = |orders: u128| {
        let levels = [("sea_fishing", 1), ("meat_salting", 1)];
        let mut place = empty_fixture(&rules, farm(&rules, &levels, "pasture"));
        (place.pops[0].workers, place.pops[0].dependents) = (100, 0);
        place.pops[0].stock[good(&rules, "oats")] = 5000;
        let store = [("sea_salt", 1000), ("hardwood", 2000)];
        stock(&rules, &mut place, 0, &store);
        place.salted_meat_orders = orders;
        let end = date(770, 1, 1, 0);
        let ledger = replay_place(&rules, &mut place, &land(1000), 530_000, end).unwrap();
        assert_eq!(place.salted_meat_orders, orders);
        ledger.gross_recipe[salted]
    };
    assert_eq!(year(0), 0);
    let made = year(100);
    assert!((100..1000).contains(&made), "{made}");
    let all = year(1_000_000);
    assert!(all > 1000, "{all}");
}
