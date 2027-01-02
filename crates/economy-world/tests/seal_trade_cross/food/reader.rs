//! Every reader of the food ahead sees the same plan, and nothing takes the grain that it keeps (CK-894).
//!
//! In these homes a bushel of oats is half of what the home burns in a day, and a bag of meal all of it. Five bags are ground of a bushel.

use ck_economy::internal::testing::kept_in;
use ck_economy_consumption::internal::testing::kept_at;

use crate::contracts::PlaceEstateLocks;
use crate::fixtures::food_homes::{STORE, reload, waits};
use crate::food_plan::GrainPlace;
use crate::{
    EconomyState, PlaceState, fixtures,
    fixtures::{account, storehouse},
    trade,
};
use ck_economy_consumption::fixtures::food_homes::{Case, case};

#[test]
fn ck894_work_that_is_told_again_after_a_reload_gives_the_same_plan() {
    let mut case = case(1, 9, 1);
    let house = storehouse(&case.rules, &mut case.place);
    let account_at = GrainPlace::Account(house);
    case.place.pops[0].stock[case.oats] = 30;
    account(&mut case.place, house, 0, case.oats, 30);
    // The grain is a little old, and it ages on.
    case.rules.goods[case.oats].spoil_ppm = 1_000;
    let key = u32::try_from(case.oats).unwrap();
    case.place.pops[0]
        .consumption
        .stock_spoilage
        .set(key, 900_000);
    let deliveries = [
        case.bags(4, &[(STORE, 3), (account_at, 4)]),
        case.bags(12, &[(account_at, 6)]),
    ];
    case.place = reload(&case.place);
    case.accept(&deliveries, &[]).unwrap();
    let mut loaded = Case {
        rules: case.rules.clone(),
        place: reload(&case.place),
        ..case
    };
    assert_eq!(loaded.place, case.place);
    // The place saves no work, and whoever owns it has it accepted again.
    assert_eq!(loaded.standing(), []);
    assert_eq!(loaded.accept(&deliveries, &[]), Some(case.standing()));
    assert_eq!(loaded.readers(), case.readers());
    let kept = case.kept();
    let places = [&mut case.place, &mut loaded.place].map(|place| {
        waits(&case.rules, place, case.oats, 60);
        let prices = place.prices_milli.clone();
        trade::take_waiting(&case.rules, place, &prices).unwrap();
        (place.clone(), place.trade.jobs[0].stock[case.oats])
    });
    assert_eq!(places[0], places[1]);
    // It gets all that is free beside the seventeen days without bags and the three bushels that the mill has begun.
    assert_eq!(places[0].1, 60 - kept);
    assert!((20..=21).contains(&kept), "{kept}");
}

#[test]
fn ck894_two_waiting_jobs_leave_the_home_its_last_resort() {
    let mut case = case(1, 9, 1);
    case.place.pops[0].stock[case.oats] = 100;
    for _ in 0..2 {
        waits(&case.rules, &mut case.place, case.oats, 60);
    }
    let (rules, oats) = (case.rules.clone(), case.oats);
    let take = |place: &mut PlaceState| {
        let prices = place.prices_milli.clone();
        trade::take_waiting(&rules, place, &prices).unwrap();
        let jobs = [0, 1].map(|job| place.trade.jobs[job].stock[oats]);
        (jobs, place.pops[0].stock[oats])
    };
    case.place = reload(&case.place);
    let mut loaded = reload(&case.place);
    assert_eq!(take(&mut case.place), ([60, 10], 30));
    assert_eq!(take(&mut loaded), ([60, 10], 30));
    assert_eq!(loaded, case.place);
    assert_eq!(take(&mut case.place), ([60, 10], 30));
    // Ten days of other food set ten bushels free, and no more.
    case.feed(0, 10);
    assert_eq!(take(&mut case.place), ([60, 20], 20));
    // When that food is gone the job has what it has, and gets nothing more.
    case.feed(0, 0);
    assert_eq!(take(&mut case.place), ([60, 20], 20));
}

#[test]
fn ck894_a_new_job_takes_what_its_preview_says() {
    let mut case = case(1, 9, 1);
    let house = storehouse(&case.rules, &mut case.place);
    let locks = PlaceEstateLocks::default();
    // The three bags of meal are ready food. The job takes them, and then the home needs a bushel for each of its thirty days.
    for (store, held, taken, left) in [(0, 1, 0, [0, 1]), (40, 10, 20, [30, 0])] {
        let mut place = case.place.clone();
        place.pops[0].stock[case.oats] = store;
        place.pops[0].stock[case.meal] = 3;
        account(&mut place, house, 0, case.oats, held);
        let mut goods = vec![0; case.rules.goods.len()];
        (goods[case.oats], goods[case.meal]) = (30, 3);
        let animals = vec![0; case.rules.herd_species.len()];
        let prices = place.prices_milli.clone();
        let homes = ck_economy_consumption::internal::testing::PlaceFood::now(
            &case.rules,
            &place,
            &prices,
            None,
        )
        .unwrap();
        let (told, ages) = trade::try_take(
            &case.rules,
            &place,
            &prices,
            0,
            &goods,
            &animals,
            &locks,
            false,
            &homes,
            None,
        )
        .unwrap();
        let mut lots = ck_economy_consumption::internal::food_lots::FoodStore::plain(
            &case.rules,
            &place,
            &locks,
            &prices,
        )
        .unwrap();
        let mut age = crate::spoilage::Ages::default();
        let none = vec![0; goods.len()];
        let got = trade::take(
            &case.rules,
            &mut place,
            &prices,
            0,
            &goods,
            &animals,
            &locks,
            &none,
            &mut age,
            false,
            &mut lots,
        )
        .unwrap();
        assert_eq!((&told.goods, &ages), (&got.goods, &age));
        assert_eq!((got.goods[case.oats], got.goods[case.meal]), (taken, 3));
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            [place.pops[0].stock[case.oats], accounts.pops[0][case.oats]],
            left
        );
    }
}

#[test]
fn ck894_a_wage_comes_out_of_the_lot_that_is_free() {
    // Six days, and six bushels in each of two places. Those in the home's own store lose more and are eaten first.
    let mut case = case(1, 9, 25);
    case.rules.goods[case.oats].spoil_ppm = 1_000;
    let house = storehouse(&case.rules, &mut case.place);
    case.place.pops[0].stock[case.oats] = 6;
    account(&mut case.place, house, 0, case.oats, 6);
    let locks = PlaceEstateLocks::default();
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    let at = [STORE, GrainPlace::Account(house)].map(|at| kept_in(&kept, at, case.oats));
    assert_eq!(at, [6, 0]);
    let mut pay = |units| {
        trade::pay_from_with_locks(&case.rules, &mut case.place, 0, case.oats, units, &locks)
            .is_ok()
    };
    assert!(!pay(7));
    assert!(pay(6));
    assert!(!pay(1));
    let accounts = case.place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert_eq!(accounts.pops[0][case.oats], 0);
    assert_eq!(case.place.pops[0].stock[case.oats], 6);
}

#[test]
fn ck894_the_age_that_a_load_leaves_behind_does_not_take_the_last_bushel() {
    // Two days to the harvest's end, and ready food for today.
    let mut case = case(1, 9, 29);
    case.feed(0, 1);
    case.rules.goods[case.oats].spoil_ppm = 600_000;
    case.place.pops[0].stock[case.oats] = 2;
    let key = u32::try_from(case.oats).unwrap();
    let ages = &mut case.place.pops[0].consumption.stock_spoilage;
    ages.set(key, 799_999);
    for place in [case.place.clone(), reload(&case.place)] {
        let mut place = place;
        waits(&case.rules, &mut place, case.oats, 1);
        let prices = place.prices_milli.clone();
        trade::take_waiting(&case.rules, &mut place, &prices).unwrap();
        assert_eq!(place.trade.jobs[0].stock[case.oats], 0);
        // The next noon leaves one.
        let mut state = fixtures::world(vec![place]);
        let EconomyState {
            places, contracts, ..
        } = &mut state;
        ck_economy_production::internal::spoilage::spoil_place(
            &case.rules,
            &mut places[0],
            contracts,
        )
        .unwrap();
        assert_eq!(places[0].pops[0].stock[case.oats], 1);
    }
}

/// Two lossless bushels at noon three days before the harvest's end, and meal that loses six tenths a day.
fn quick_meal() -> Case {
    let mut case = case(1, 9, 28);
    case.rules.goods[case.meal].spoil_ppm = 600_000;
    case.place.pops[0].stock[case.oats] = 2;
    case
}

#[test]
fn ck894_bags_of_one_good_count_as_one_store() {
    // Four bags today feed two days, and the other bushel is for the third: in one delivery, in two, and with two bags already there.
    let whole = |case: &Case| case.bags(0, &[(STORE, 4)]);
    let half = |case: &Case| case.bags(0, &[(STORE, 2)]);
    for (rows, held) in [(1, 0), (2, 0), (1, 2)] {
        let mut case = quick_meal();
        case.place.pops[0].stock[case.meal] = held;
        let rows = match (rows, held) {
            (1, 0) => vec![whole(&case)],
            (1, _) => vec![half(&case)],
            _ => vec![half(&case); 2],
        };
        let bags: u64 = rows.iter().map(|row| row.bags).sum();
        let taken = case.accept(&rows, &[]).unwrap();
        assert_eq!(taken.iter().map(|row| row.bags).sum::<u64>(), bags);
        assert_eq!(case.kept(), 2, "{bags} and {held}");
        // A load leaves it there, as its preview says.
        let prices = case.place.prices_milli.clone();
        let homes = ck_economy_consumption::internal::testing::PlaceFood::now(
            &case.rules,
            &case.place,
            &prices,
            None,
        )
        .unwrap();
        let mut goods = vec![0; case.rules.goods.len()];
        goods[case.oats] = 1;
        let animals = vec![0; case.rules.herd_species.len()];
        let locks = PlaceEstateLocks::default();
        let (told, _) = trade::try_take(
            &case.rules,
            &case.place,
            &prices,
            0,
            &goods,
            &animals,
            &locks,
            false,
            &homes,
            None,
        )
        .unwrap();
        assert_eq!(told.goods[case.oats], 0);
        waits(&case.rules, &mut case.place, case.oats, 1);
        trade::take_waiting(&case.rules, &mut case.place, &prices).unwrap();
        assert_eq!(case.place.trade.jobs[0].stock[case.oats], 0);
    }
}
