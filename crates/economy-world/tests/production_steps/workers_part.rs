//! The workers' part of the food through sales, estates and spoilage (CK-796).

use ck_economy::contracts::{EstateHold, PlaceEstateLocks, Resource};
use ck_economy_consumption::fixtures::workers_farm::{Farm, two_receipts};
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_world::fixtures::workers_farm::{HANDS, MORE_HANDS, OATS, OWNERS};
use std::collections::BTreeMap;

#[test]
fn what_is_bought_after_a_sale_makes_no_part() {
    let mut farm = two_receipts();
    farm.sells("oats", 8).unwrap();
    assert_eq!(farm.part("oats"), 2);
    let oats = farm.good("oats");
    farm.place.buildings[0].stock[oats] += 8;
    farm.owes(HANDS, 1_000);
    farm.reckon();
    assert_eq!((farm.part("oats"), farm.part("white_fish")), (2, 40));
}

#[test]
fn an_estate_holds_what_stands_past_the_part() {
    for older in [0, 70] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        farm.owes(HANDS, 1_000);
        farm.makes("oats", 100);
        let oats = farm.key("oats");
        if older > 0 {
            let heir = farm.place.pops[MORE_HANDS].id;
            let hold = EstateHold {
                pop: heir,
                place: farm.place.id.clone(),
                buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(oats), older)]))]),
                building_made: BTreeMap::from([(0, BTreeMap::from([(oats, older)]))]),
                ..EstateHold::default()
            };
            farm.book.estates.insert(heir, hold);
            farm.reckon();
            assert_eq!(farm.part("oats"), 30);
        }
        farm.book.capture_estate(&farm.place, OWNERS).unwrap();
        let estate = &farm.book.estates[&farm.place.pops[OWNERS].id];
        let held = estate
            .buildings
            .get(&0)
            .and_then(|row| row.get(&Resource::Good(oats)));
        let expected = if older > 0 { None } else { Some(60) };
        assert_eq!(held.copied().filter(|&units| units > 0), expected);
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        assert_eq!(locks.part(0, oats), farm.part("oats"));
        let free = locks.building_available(0, Resource::Good(oats), 100);
        assert_eq!(free, Some(0));
    }
}

#[test]
fn the_part_spoils_with_the_store_and_the_wage_stays_owed() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 1_000);
    let milk = farm.good("cow_milk");
    farm.rules.goods[milk].spoil_ppm = 500_000;
    let kind = farm
        .rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm");
    kind.unwrap().spoil_pm.goods.insert("cow_milk".into(), 1000);
    farm.makes("cow_milk", 30);
    assert_eq!((farm.store("cow_milk"), farm.part("cow_milk")), (30, 12));
    spoil_place(&farm.rules, &mut farm.place, &mut farm.book).unwrap();
    let left = farm.store("cow_milk");
    assert!(left < 30);
    assert_eq!(farm.part("cow_milk"), 12 - 12 * (30 - left) / 30);
    assert_eq!((farm.balance(HANDS), farm.drawn(HANDS)), (1_000, 0));
}
