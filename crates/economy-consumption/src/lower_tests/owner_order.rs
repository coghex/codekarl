//! Goods that do not fit follow the owner's order (nobles-food r196, CK-661).

use crate::left_assets::pass_on_left_assets;
use crate::{PlaceProductionLedger, receive_goods, route_daily_raw};
use ck_economy::fixtures::owner_order::{
    account_units, full_pops, owned, owned_house, pop_room, unit_rules, wood_rules,
};
use ck_economy::fixtures::{account, good};
use ck_economy::internal::consumption::overflow_routes::route_past_account;
use ck_economy::{fixtures, food_plan, population, spoilage};
use ck_economy_production::fixtures::home_fuel::four_homes;

#[test]
fn a_camps_wood_covers_the_homes_before_its_owners_stores_and_the_stack() {
    let rules = wood_rules();
    let wood = good(&rules, "hardwood");
    let key = u32::try_from(wood).unwrap();
    // To 31 October the owner's 90 people lack 503 loads and the labourers 17. With no room anywhere the rest is stacked.
    for (owner_room, barn_room, expected) in [(510, 40, [7, 30, 0]), (503, 0, [0, 0, 37])] {
        let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        place.pops.remove(3);
        place.pops.remove(1);
        place.buildings[camp].employment.truncate(2);
        let barn = owned(&rules, &mut place, "barn", 0, barn_room);
        pop_room(&rules, &mut place, 0, owner_room);
        pop_room(&rules, &mut place, 1, if barn_room > 0 { 40 } else { 17 });
        let kept = place.buildings[camp].stock[wood];
        let mut output = vec![0; rules.goods.len()];
        output[wood] = 503 + 17 + 37;
        let mut ledger =
            PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
        route_daily_raw(
            &rules,
            &mut place,
            camp,
            &output,
            fixtures::noon(769, 12, 1),
            &mut ledger,
        )
        .unwrap();
        let [home, stored, stacked] = expected;
        assert_eq!(place.pops[0].stock[wood], 100 + 503 + home);
        assert_eq!(place.pops[1].stock[wood], 50 + 17);
        assert_eq!(place.buildings[barn].stock[wood], stored);
        assert_eq!(place.buildings[camp].stock[wood], kept + stacked);
        assert_eq!(place.buildings[camp].monthly_make.get(&key), None);
        assert_eq!(ledger.lost[wood], 0);
    }
}

#[test]
fn a_pop_with_nobody_left_puts_nothing_on_account() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    // The storehouse has room, and a pop with people would have an account there.
    let fixture = || {
        let mut place = full_pops(&rules, &["peasant", "clergy", "labourer"]);
        pop_room(&rules, &mut place, 2, 5);
        let church = owned(&rules, &mut place, "monastery", 1, 10);
        let house = owned_house(&rules, &mut place, 1, 100);
        (place, church, house)
    };
    let (mut place, church, house) = fixture();
    let farm = owned(&rules, &mut place, "farm", 0, 7);
    let mut age = spoilage::Ages::default();
    let (pops, buildings) = (&mut place.pops, &mut place.buildings);
    let left = route_past_account(
        &rules,
        &food_plan::AlmsDay::default(),
        &crate::LiveCaps,
        pops,
        buildings,
        0,
        oats,
        25,
        &mut age,
    );
    assert_eq!(left.unwrap(), 3);
    assert_eq!(place.buildings[farm].stock[oats], 7);
    assert_eq!(place.buildings[church].stock[oats], 10);
    assert_eq!(place.pops[2].stock[oats], 5);
    assert_eq!(account_units(&place, house, 0, oats), 0);

    // What it still holds, in store and on account, and the cargo of its trip.
    for cargo in [false, true] {
        let (mut place, church, house) = fixture();
        let gone = &mut place.pops[0];
        gone.stock.fill(0);
        gone.cells = population::Population::default();
        (gone.workers, gone.dependents) = (0, 0);
        let lost = if cargo {
            let mut age = spoilage::Ages::default();
            receive_goods(&rules, &mut place, 0, oats, 20, &mut age).unwrap()
        } else {
            place.pops[0].stock[oats] = 12;
            account(&mut place, house, 0, oats, 8);
            pass_on_left_assets(&rules, &mut place, 0).unwrap()[oats]
        };
        assert_eq!(lost, 5);
        assert_eq!(place.buildings[church].stock[oats], 10);
        assert_eq!(place.pops[2].stock[oats], 5);
        assert_eq!(place.pops[0].stock[oats], 0);
        assert_eq!(account_units(&place, house, 0, oats), 0);
    }
}
