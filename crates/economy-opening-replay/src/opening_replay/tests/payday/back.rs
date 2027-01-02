//! Pay that a household has no room for may go back to the building that paid it (CK-709).

use super::food::{january, write_pay};
use super::routes::{building_room, one_person_pops, route_rules, storage_building};
use super::*;

const HOME: u64 = 720_000;

/// Household 0 works for others and has room for two oats at home, household 1 owns every building and has no room, and
/// household 2 may be given alms and has room for ten. The storehouse is full.
struct Town {
    rules: Rules,
    place: PlaceState,
    payday: Payday,
    /// The food of the last payday's pay.
    food: Option<FoodPay>,
    oats: usize,
    filler: usize,
}

impl Town {
    fn new(payer: &str) -> Self {
        let mut rules = route_rules();
        for kind in ["farm", "monastery", "demesne", "storehouse"] {
            def_mut(&mut rules, kind).labour_share_pm = 1000;
        }
        let (oats, filler) = (good(&rules, "oats"), good(&rules, "barley"));
        rules.goods[oats].pop_limit_milli = 1_000_000_000;
        let mut place = fixture(&rules, payer, 0, 3);
        one_person_pops(&mut place);
        for (pop, (kind, room)) in
            place
                .pops
                .iter_mut()
                .zip([("labourer", 2), ("noble", 0), ("labourer", 10)])
        {
            pop.kind = kind.into();
            pop.stock[filler] = HOME - room;
        }
        place.buildings[0].heir = Some(1);
        staffed(&mut place, 0, 0, hired(payer), 1);
        let house = storehouse(&rules, &mut place);
        let building = &mut place.buildings[house];
        building.storehouse_accounts.as_mut().unwrap().communal[filler] = 36_000_000;
        building.stock[filler] = 36_000_000;
        Self {
            payday: Payday::new(&rules, &place),
            food: None,
            rules,
            place,
            oats,
            filler,
        }
    }

    fn building(&mut self, kind: &str) -> usize {
        let index = working_building(&self.rules, &mut self.place, kind, 0, 1);
        self.place.buildings[index].heir = Some(1);
        self.payday = Payday::new(&self.rules, &self.place);
        index
    }

    fn home_room(&mut self, pop: usize, room: u64) {
        self.place.pops[pop].stock[self.filler] = HOME - room;
    }

    fn pay(&mut self, units: u64) -> PlaceLedger {
        let mut make = made_and_kept(&self.rules, &self.place, &[(0, self.oats, units)]);
        self.place.buildings[0].stock[self.oats] += units;
        let ledger = pay(&self.rules, &mut self.place, &mut self.payday, &mut make);
        self.food = Some(make.part.pay);
        ledger
    }

    fn homes(&self) -> Vec<u64> {
        self.place.pops.iter().map(|p| p.stock[self.oats]).collect()
    }

    fn stores(&self) -> Vec<u64> {
        self.place
            .buildings
            .iter()
            .map(|b| b.stock[self.oats])
            .collect()
    }

    fn write_pay(&mut self) {
        write_pay(&self.rules, &mut self.place, self.food.as_ref().unwrap());
    }
}

fn hired(kind: &str) -> &'static str {
    match kind {
        "farm" => "peasant_labour",
        "storehouse" => "keepers",
        _ => "field_hands",
    }
}

#[test]
fn pay_without_room_goes_back_to_the_building_that_paid_it() {
    let mut town = Town::new("monastery");
    let key = u32::try_from(town.oats).unwrap();
    town.place.buildings[0]
        .recipe_state
        .stock_spoilage
        .set(key, 1_000_000);
    let before = town.place.clone();
    let ledger = town.pay(100);
    assert_eq!(town.homes(), [2, 0, 0]);
    assert_eq!(town.stores(), [98, 0]);
    assert_eq!(ledger.overflow_loss[town.oats], 0);
    let age = |ages: &Ages| ages.get(key);
    assert_eq!(age(&town.place.pops[0].consumption.stock_spoilage), 20_000);
    assert_eq!(
        age(&town.place.buildings[0].recipe_state.stock_spoilage),
        980_000
    );
    holding_only_changes(&before, &town.place);

    // The worker earned a hundred and the owners gave them; the ninety-eight that came back are nobody's income (CK-717).
    let kcal = town.rules.goods[town.oats].kcal;
    town.write_pay();
    // The payday is January's, and so is all of it.
    for (pop, earned, paid) in [(0, 100, 0), (1, 0, 100), (2, 0, 0)] {
        let food = &town.place.pops[pop].consumption;
        assert_eq!(food.food_history, january(earned * kcal));
        assert_eq!(food.food_out_history, january(paid * kcal));
    }
}

#[test]
fn the_payer_takes_part_by_its_workers_like_the_other_workplaces() {
    let mut town = Town::new("demesne");
    let monastery = town.building("monastery");
    staffed(&mut town.place, 0, 0, "field_hands", 3);
    staffed(&mut town.place, monastery, 0, "field_hands", 1);
    town.pay(82);
    assert_eq!(town.homes(), [2, 0, 0]);
    assert_eq!(town.stores(), [60, 0, 20]);
}

#[test]
fn an_owners_share_goes_back_to_the_farm_before_the_barn() {
    let mut town = Town::new("farm");
    town.place.pops[0].kind = "peasant".into();
    let barn = storage_building(&town.rules, &mut town.place, "barn");
    for building in [0, barn] {
        town.place.buildings[building].heir = Some(0);
    }
    town.payday = Payday::new(&town.rules, &town.place);
    town.pay(100);
    assert_eq!(town.homes(), [2, 0, 0]);
    assert_eq!(town.stores(), [98, 0, 0]);
}

#[test]
fn a_church_that_pays_an_owner_of_other_buildings_takes_its_turn_as_a_church() {
    let mut town = Town::new("monastery");
    let farm = town.building("farm");
    town.place.buildings[farm].heir = Some(0);
    building_room(&town.rules, &mut town.place, farm, 3);
    town.pay(100);
    assert_eq!(town.homes(), [2, 0, 0]);
    assert_eq!(town.stores(), [95, 0, 3]);
}

/// A monastery that keeps all it makes, with a labour share of 40% and room at its owners'.
fn sharing_town() -> Town {
    let mut town = Town::new("monastery");
    def_mut(&mut town.rules, "monastery").labour_share_pm = 400;
    town.home_room(1, 1000);
    town
}

#[test]
fn what_comes_back_is_not_shared_out_a_second_time() {
    let mut town = sharing_town();
    town.pay(100);
    assert_eq!(town.homes(), [2, 60, 0]);
    assert_eq!(town.stores(), [38, 0]);

    // Ten made: they are shared out, and nothing of what came back.
    town.home_room(0, 100);
    town.pay(10);
    assert_eq!(town.homes(), [6, 66, 0]);
    assert_eq!(town.stores(), [38, 0]);

    // Nothing made: nobody is paid, whatever came back.
    town.pay(0);
    assert_eq!(town.homes(), [6, 66, 0]);
    assert_eq!(town.stores(), [38, 0]);
}

#[test]
fn the_second_household_is_paid_its_own_share_and_no_more() {
    let mut town = sharing_town();
    staffed(&mut town.place, 0, 2, "field_hands", 1);
    town.home_room(2, 100);
    town.pay(100);
    // Twenty each: eighteen of the first come back before the second is paid.
    assert_eq!(town.homes(), [2, 60, 20]);
    assert_eq!(town.stores(), [18, 0]);
}

#[test]
fn the_payer_takes_back_what_it_has_room_for_at_that_moment() {
    // How far over its store the payer is, the households it pays, and what the payer holds afterwards.
    for (over, households, back) in [(100, 1, 0), (130, 1, 0), (70, 1, 30), (60, 2, 40)] {
        let mut town = Town::new("monastery");
        let church = town.building("monastery");
        building_room(&town.rules, &mut town.place, church, 5);
        if households == 2 {
            let second = town.place.pops[0].clone();
            town.place.pops.push(second);
            for building in &mut town.place.buildings {
                building.employment.push(Employment::default());
                if let Some(accounts) = &mut building.storehouse_accounts {
                    accounts.pops.push(vec![0; town.rules.goods.len()]);
                }
            }
            staffed(&mut town.place, 0, 3, "field_hands", 1);
        }
        town.payday = Payday::new(&town.rules, &town.place);
        // The oats fill the last hundred of the store.
        building_room(&town.rules, &mut town.place, 0, 100);
        town.place.buildings[0].stock[town.filler] += over;
        let ledger = town.pay(100);
        let homes = 2 * households;
        assert_eq!(town.stores(), [back, 0, 5], "over by {over}");
        assert_eq!(town.homes()[..3], [2, 0, 10], "over by {over}");
        assert_eq!(
            ledger.overflow_loss[town.oats],
            100 - homes - back - 5 - 10,
            "over by {over}"
        );
    }
}

#[test]
fn a_storehouse_that_pays_may_keep_the_pay_in_the_households_account() {
    let mut town = Town::new("monastery");
    let house = 1;
    let building = &mut town.place.buildings[house];
    building.heir = Some(1);
    building.storehouse_accounts.as_mut().unwrap().communal = vec![0; town.rules.goods.len()];
    building.storehouse_accounts.as_mut().unwrap().communal[town.oats] = 100;
    building.stock.fill(0);
    building.stock[town.oats] = 100;
    staffed(&mut town.place, 0, 0, "field_hands", 0);
    staffed(&mut town.place, house, 0, "keepers", 1);
    town.payday = Payday::new(&town.rules, &town.place);
    let mut make = made_and_kept(&town.rules, &town.place, &[(house, town.oats, 100)]);
    pay(&town.rules, &mut town.place, &mut town.payday, &mut make);
    assert_eq!(town.homes(), [2, 0, 0]);
    let accounts = town.place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert_eq!(accounts.pops[0][town.oats], 98);
    assert_eq!(accounts.communal[town.oats], 0);
}

#[test]
fn an_owners_pay_fills_its_buildings_before_its_account_and_the_next_lot_finds_them_so() {
    let mut town = Town::new("farm");
    def_mut(&mut town.rules, "farm").labour_share_pm = 500;
    town.place.pops[0].kind = "peasant".into();
    staffed(&mut town.place, 0, 2, "peasant_labour", 1);
    let farm = town.building("farm");
    for building in [0, farm] {
        town.place.buildings[building].heir = Some(0);
    }
    building_room(&town.rules, &mut town.place, farm, 10);
    // The storehouse has room for 45, and the farm that pays is eighty over its store.
    let house = &mut town.place.buildings[1];
    house.storehouse_accounts.as_mut().unwrap().communal[town.filler] -= 45;
    house.stock[town.filler] -= 45;
    building_room(&town.rules, &mut town.place, 0, 100);
    town.place.buildings[0].stock[town.filler] += 80;
    let key = u32::try_from(town.oats).unwrap();
    let state = &mut town.place.buildings[0].recipe_state;
    state.stock_spoilage.set(key, 1_000_000);
    town.payday = Payday::new(&town.rules, &town.place);
    let ledger = town.pay(100);
    // The labourer is paid 50 first: 10 stay home and 40 go on account. The farm has no room yet. Then the owner is paid 50: 2 stay
    // home, 20 go back to the farm that paid, 10 to the other farm and 5 on account, and 13 find no room.
    assert_eq!(town.homes(), [2, 0, 10]);
    assert_eq!(town.stores(), [20, 45, 10]);
    assert_eq!(ledger.overflow_loss[town.oats], 13);
    let accounts = town.place.buildings[1].storehouse_accounts.as_ref();
    let held = accounts.unwrap().pops.iter().map(|pop| pop[town.oats]);
    assert_eq!(held.collect::<Vec<_>>(), [5, 0, 40]);
    // Every unit still has its own hundredth of the age.
    let age = |building: usize| {
        let state = &town.place.buildings[building].recipe_state;
        state.stock_spoilage.get(key)
    };
    assert_eq!([age(0), age(farm)], [200_000, 100_000]);
    // Where it landed changes nothing in what was earned and given.
    let kcal = u128::from(town.rules.goods[town.oats].kcal);
    town.write_pay();
    for (pop, earned, given) in [(0, 0, 50), (1, 0, 0), (2, 50, 0)] {
        let food = &town.place.pops[pop].consumption;
        assert_eq!(food.food_history.expected_kcal(), earned * kcal);
        assert_eq!(food.food_out_history.expected_kcal(), given * kcal);
    }
}
