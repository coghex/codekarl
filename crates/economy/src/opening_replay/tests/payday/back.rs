//! Pay that a household has no room for may go back to the building that paid it (CK-709).

use super::routes::{building_room, one_person_pops, route_rules, storage_building};
use super::*;
use crate::food_energy::FoodHistory;

const HOME: u64 = 720_000;

/// Household 0 works for others and has room for two oats at home, household 1 owns every building and has no room, and
/// household 2 may be given alms and has room for ten. The storehouse is full.
struct Town {
    rules: Rules,
    place: PlaceState,
    payday: Payday,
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

    fn pay(&mut self, made: u64) -> PlaceLedger {
        make_and_pay(
            &self.rules,
            &mut self.place,
            &mut self.payday,
            self.oats,
            made,
        )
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

    fn owed(&self) -> ExactRatio {
        self.payday.carry[0][self.oats].clone()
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

    // The owners gave a hundred and got ninety-eight back.
    let kcal = town.rules.goods[town.oats].kcal;
    town.payday.food.write(&mut town.place).unwrap();
    for (pop, received, paid) in [(0, 2, 0), (1, 98, 100), (2, 0, 0)] {
        let month = |food: &FoodHistory| food.current_month_kcal();
        let food = &town.place.pops[pop].consumption;
        assert_eq!(
            month(&food.food_history),
            received * kcal,
            "household {pop}"
        );
        assert_eq!(
            month(&food.food_out_history),
            paid * kcal,
            "household {pop}"
        );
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
    assert_eq!(town.owed(), ExactRatio::ZERO);

    // Ten made and a claim of thirty: ten are paid out of all it holds, and the owners get nothing.
    town.home_room(0, 100);
    town.payday.carry[0][town.oats] = ExactRatio::from(30);
    town.pay(10);
    assert_eq!(town.homes(), [12, 60, 0]);
    assert_eq!(town.stores(), [38, 0]);
    assert_eq!(town.owed(), ExactRatio::from(24));

    // Nothing made: the claim waits, whatever came back.
    town.pay(0);
    assert_eq!(town.homes(), [12, 60, 0]);
    assert_eq!(town.stores(), [38, 0]);
    assert_eq!(town.owed(), ExactRatio::from(24));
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
    assert_eq!(town.owed(), ExactRatio::ZERO);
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
