//! What an estate holds of a home's food does not leave with a load.

use ck_economy_consumption::internal::testing::kept_at;

use crate::contracts::PlaceEstateLocks;
use crate::fixtures::food_homes::STORE;
use crate::food_plan::GrainPlace;
use crate::{fixtures::storehouse, trade};
use ck_economy_consumption::fixtures::food_homes::{both, case, estate, lay};

#[test]
fn ck894_a_load_from_an_account_of_another_age_is_what_its_preview_said() {
    for held in [0, 4] {
        let mut case = case(1, 9, 1);
        case.rules.goods[case.oats].spoil_ppm = 3_000;
        let house = storehouse(&case.rules, &mut case.place);
        let oats = case.oats;
        lay(&mut case, STORE, oats, 40, 100_000);
        lay(&mut case, GrainPlace::Account(house), oats, 20, 15_000_000);
        let book = estate(&case, GrainPlace::Account(house), oats, held);
        let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
        let [mut place, _] = both(&case, &book);
        let mut goods = vec![0; case.rules.goods.len()];
        goods[oats] = 60;
        let animals = vec![0; case.rules.herd_species.len()];
        let prices = place.prices_milli.clone();
        let view = locks.supply_view(&place, &case.rules).unwrap();
        let homes = ck_economy_consumption::internal::testing::PlaceFood::now(
            &case.rules,
            &view,
            &prices,
            None,
        )
        .unwrap();
        let before = place.clone();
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
        assert_eq!(place, before);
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
        assert!(got.goods[oats] > 0);
        // What stays still is what the home keeps now, and nothing that is held has left.
        let kept = kept_at(&case.rules, &place, 0, &locks)
            .unwrap()
            .of(oats, false);
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert!(accounts.pops[0][oats] >= held);
        let stays = place.pops[0].stock[oats] + accounts.pops[0][oats] - held;
        assert!(stays >= kept, "{stays} {kept}");
        assert_eq!(stays + got.goods[oats], 60 - held);
    }
}
