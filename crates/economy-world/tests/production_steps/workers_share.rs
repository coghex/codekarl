//! The workers' part of a farm's food, from the make to the store and the homes (CK-796).

use ck_economy::WorkersPart;
use ck_economy::internal::consumption::movement_assets::transfer_wage_claims;
use ck_economy::staged_assets::{Snapshot, transfer};
use ck_economy_consumption::fixtures::workers_farm::Farm;
use ck_economy_world::fixtures::workers_farm::{HANDS, MORE_HANDS, OATS, OWNERS, method};
use ck_economy_world::fixtures::{add_building, own, sync_levels, world};

#[test]
fn the_part_is_cut_to_the_wages_before_anything_goes_home() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.room("oats", 30);
    farm.owes(HANDS, 25);
    assert_eq!(farm.makes("oats", 100), 100);
    assert_eq!((farm.store("oats"), farm.part("oats")), (30, 25));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (0, 0));
    assert_eq!(farm.home(OWNERS, "oats"), 70);
    // The owners may take the five that are past the part, and no more.
    assert!(farm.sells("oats", 6).is_none());
    farm.sells("oats", 5).unwrap();
    assert!(farm.sells("oats", 1).is_none());
    assert_eq!(farm.part("oats"), 25);
}

#[test]
fn what_the_store_cannot_hold_of_the_part_goes_home_or_stays_owed() {
    for has_room in [true, false] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        farm.room("oats", 30);
        farm.owes(HANDS, 40);
        if !has_room {
            farm.place.pops[HANDS].workers = 0;
            farm.place.pops[HANDS].dependents = 0;
        }
        let home = if has_room { 10 } else { 0 };
        assert_eq!(farm.makes("oats", 100), 100 - home);
        assert_eq!((farm.store("oats"), farm.part("oats")), (30, 30));
        assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (home, home));
        assert_eq!(farm.balance(HANDS), 40 - home);
        assert_eq!(farm.home(OWNERS, "oats"), 70 - home);
        assert!(farm.sells("oats", 1).is_none());
    }
}

#[test]
fn the_worth_drawn_goes_with_its_part_of_the_whole_claim() {
    for staged in [false, true] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        let slot = u32::try_from(HANDS).unwrap();
        // Twenty are saved, and 240 days of the thirty of June at 10 a month have earned eighty.
        farm.owes(HANDS, 20);
        let worked = &mut farm.place.trade.worked_days_millionths;
        worked.insert((0, slot, "peasant_labour".into()), 240_000_000);
        let building = &mut farm.place.buildings[0];
        building.wage_offers.insert("peasant_labour".into(), 10);
        building.workers_part.drawn.insert(slot, 30);
        building.workers_part.month_days = 30;
        assert_eq!(farm.balance(HANDS), 70);

        // Half of the home takes ten of the hundred with it, and three of the thirty.
        let rules = farm.rules.clone();
        let half = |farm: &mut Farm| {
            if staged {
                let mut world = world(vec![farm.place.clone()]);
                let mut snapshot = Snapshot::capture(&farm.place, HANDS).unwrap();
                let (from, to) = ((0, HANDS), (0, MORE_HANDS));
                transfer(&rules, &mut world, from, to, &mut snapshot, 5).unwrap();
                farm.place = world.places.remove(0);
            } else {
                transfer_wage_claims(&mut farm.place, HANDS, Some(MORE_HANDS), 5, 10).unwrap();
            }
        };
        half(&mut farm);
        assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (27, 3));
        assert_eq!((farm.balance(HANDS), farm.balance(MORE_HANDS)), (63, 7));
        // Five of ninety are one and a half of the twenty-seven, and the home that stays keeps the odd one.
        half(&mut farm);
        assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (26, 4));
    }
}

#[test]
fn what_comes_from_another_building_makes_no_part_there() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    let (oats, slot) = (farm.good("oats"), u32::try_from(HANDS).unwrap());
    let other = add_building(&farm.rules, &mut farm.place, "farm", 1);
    own(&mut farm.place, other, OWNERS, 1);
    let raising = method(&farm.rules, "mixed_farming");
    let levels = &mut farm.place.buildings[other].method_levels;
    levels.fill(0);
    levels[raising] = 1;
    sync_levels(&farm.rules, &mut farm.place.buildings[other]);
    farm.place.buildings[other].wage_current.insert(slot, 1_000);
    farm.room("oats", 10);
    farm.owes(HANDS, 4);
    // The homes are full, so what the farm cannot store goes to its owners' other farm.
    for pop in &mut farm.place.pops {
        pop.stock[oats] = 10_000_000;
    }
    farm.makes("oats", 100);
    assert_eq!((farm.store("oats"), farm.part("oats")), (10, 4));
    let other = &farm.place.buildings[other];
    assert!(other.stock[oats] > 0);
    assert_eq!(other.workers_part, WorkersPart::default());
}
