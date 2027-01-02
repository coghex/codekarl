//! A month of material from the homes, and what they get for it (CK-816). Home 0 works at the farm, the last home owns it.

use super::super::{
    credit::{Credit, Payer},
    material::fetch,
};
use super::payday::{fixture, routes, staffed, working_building};
use super::*;
use crate::building_condition::{RepairAmount, RepairIntent};
use crate::supply::reserve::boats_and_repairs_lack;

struct Round {
    rules: Rules,
    place: PlaceState,
    land: LandCounts,
    payday: Payday,
}

fn craft(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    farm.methods
        .iter()
        .position(|method| method.id == id)
        .unwrap()
}

impl Round {
    /// A farm with this many weavers, all of home 0, and three more homes.
    fn weavers(count: u32) -> Self {
        let rules = shipped();
        let weaving = craft(&rules, "weaving");
        let mut place = fixture(&rules, "farm", weaving, 4);
        place.buildings[0].method_levels[weaving] = count;
        place.buildings[0].levels = count;
        sync_levels(&rules, &mut place.buildings[0]);
        staffed(&mut place, 0, 0, "weavers", count.into());
        Self {
            payday: Payday::new(&rules, &place),
            land: LandCounts::default(),
            rules,
            place,
        }
    }

    fn give(&mut self, pop: usize, id: &str, units: u64) {
        self.place.pops[pop].stock[good(&self.rules, id)] = units;
    }

    fn fetch(&mut self) {
        let households = Households::new(&self.rules, &self.place).unwrap();
        let receipts = Receipts::new(&self.rules, &self.place);
        let before = physical_stock(&self.rules, &self.place).unwrap();
        fetch(
            &self.rules,
            &mut self.place,
            &self.land,
            (date(769, 1, 1, 0), 0),
            (&households, &Pantries::default(), &receipts),
            &mut self.payday.credit,
        )
        .unwrap();
        // The goods change hands and nothing else.
        assert_eq!(physical_stock(&self.rules, &self.place).unwrap(), before);
    }

    /// The units of a good in the homes, and in the first building.
    fn held(&self, id: &str) -> (Vec<u64>, u64) {
        let good = good(&self.rules, id);
        let homes = self.place.pops.iter().map(|pop| pop.stock[good]);
        (homes.collect(), self.place.buildings[0].stock[good])
    }

    fn owed(&self) -> Vec<(usize, u64)> {
        self.payday.credit.owed_by(0)
    }

    fn pay(&mut self, month: u8, goods: &[(&str, u64)]) {
        let units: Vec<_> = goods
            .iter()
            .map(|&(id, units)| (0, good(&self.rules, id), units))
            .collect();
        let mut make = made_and_kept(&self.rules, &self.place, &units);
        for &(_, good, units) in &units {
            self.place.buildings[0].stock[good] += units;
        }
        let mut ledger = PlaceLedger::new(&self.rules, &self.place).unwrap();
        let receipts = Receipts::new(&self.rules, &self.place);
        let day = date(769, month, 1, 0);
        make.part.begin_day(day);
        self.payday
            .pay(
                &self.rules,
                &mut self.place,
                day,
                &mut make,
                &mut ledger,
                &receipts,
            )
            .unwrap();
        ledger.finish(&self.rules, &self.place).unwrap();
    }

    /// Close the first building's book over its whole store. Returns what lapses.
    fn close(&mut self, wages: &[&str]) -> u64 {
        let receipts = Receipts::new(&self.rules, &self.place);
        let mut make = MonthMake::new(&self.rules, &self.place).unwrap();
        let wages: Vec<_> = wages.iter().map(|id| good(&self.rules, id)).collect();
        let mut payer = Payer {
            rules: &self.rules,
            place: &mut self.place,
            make: &mut make,
            receipts: &receipts,
            building: 0,
            kept: vec![0; self.rules.goods.len()],
        };
        self.payday.credit.close(&mut payer, &wages).unwrap()
    }
}

#[test]
fn a_craft_fetches_its_month_of_the_owners_before_the_workers_and_the_others() {
    // A weaver works up 1.48 lb of flax in thirty days, or 3.1 of wool.
    let mut round = Round::weavers(1);
    round.give(3, "flax", 5);
    round.give(0, "wool", 5);
    round.fetch();
    assert_eq!(round.held("flax"), (vec![0, 0, 0, 3], 2));
    assert_eq!(round.held("wool").1, 0);
    assert_eq!(round.owed(), []);
    // What lies there counts for the next month.
    round.fetch();
    assert_eq!(round.held("flax").1, 2);

    // Two weavers take a worker's six pounds, and of the others the last one evenly. The debts are of all but the owner.
    let mut round = Round::weavers(2);
    round.give(0, "wool", 4);
    round.give(1, "wool", 9);
    round.give(2, "wool", 9);
    round.fetch();
    assert_eq!(round.held("wool"), (vec![0, 7, 8, 0], 7));
    assert_eq!(round.owed(), [(0, 160), (1, 80), (2, 40)]);

    // Homes without material and a full barn: nothing moves.
    let mut round = Round::weavers(1);
    round.fetch();
    round.give(1, "wool", 9);
    routes::building_room(&round.rules, &mut round.place, 0, 0);
    round.fetch();
    assert_eq!(round.held("wool"), (vec![0, 9, 0, 0], 0));

    // Nobody weaves.
    let mut round = Round::weavers(1);
    round.give(1, "wool", 9);
    staffed(&mut round.place, 0, 0, "weavers", 0);
    round.fetch();
    assert_eq!(round.held("wool").1, 0);
}

#[test]
fn a_half_staffed_craft_fetches_for_its_hands_and_two_never_the_same_lot() {
    let mut round = Round::weavers(2);
    staffed(&mut round.place, 0, 0, "weavers", 1);
    // Three of the 3.1 lb that one weaver needs are there. The second craft of the place finds the rest of the lot.
    let wool = good(&round.rules, "wool");
    round.place.buildings[0].stock[wool] = 3;
    round.give(1, "wool", 3);
    let weaving = craft(&round.rules, "weaving");
    let second = working_building(&round.rules, &mut round.place, "farm", weaving, 1);
    staffed(&mut round.place, second, 0, "weavers", 1);
    round.payday = Payday::new(&round.rules, &round.place);
    round.fetch();
    assert_eq!(round.held("wool"), (vec![0; 4], 4));
    assert_eq!(round.place.buildings[second].stock[wool], 2);
    assert_eq!(round.owed(), [(1, 40)]);
    assert_eq!(round.payday.credit.owed_by(second), [(1, 80)]);
}

#[test]
fn a_cloth_pays_as_it_is_made_and_the_rest_in_wage_goods_at_the_second_payday() {
    let mut round = Round::weavers(2);
    round.give(0, "wool", 6);
    round.fetch();
    assert_eq!(round.owed(), [(0, 240)]);
    let cloth = good(&round.rules, "woollen_cloth");
    let mut receipts = Receipts::new(&round.rules, &round.place);
    let left = round
        .payday
        .credit
        .pay_new(&round.rules, &round.place, &mut receipts, (0, cloth), 2)
        .unwrap();
    // The second cloth is worth more than what is still due.
    assert_eq!((left, round.owed()), (1, vec![(0, 30)]));
    assert_eq!(receipts.today_made[0][cloth], 1);
    let mut make = MonthMake::new(&round.rules, &round.place).unwrap();
    receipts
        .commit(&round.rules, &mut round.place, &mut make)
        .unwrap();
    assert_eq!(round.held("woollen_cloth"), (vec![1, 0, 0, 0], 0));
    assert_eq!((make.kept[0][cloth], make.made[0][cloth]), (0, 1));

    round.pay(2, &[("cured_fish", 5)]);
    assert_eq!(round.held("cured_fish").0, [2, 0, 0, 3]);
    assert_eq!(round.owed(), [(0, 30)]);
    // Now one of the owner's three goes to the worker, and five lapse.
    round.pay(3, &[("cured_fish", 5)]);
    assert_eq!(round.held("cured_fish").0, [5, 0, 0, 5]);
    assert_eq!(round.owed(), []);
}

#[test]
fn material_comes_back_where_it_is_still_free_and_only_against_its_own_debt() {
    let mut round = Round::weavers(2);
    round.give(1, "wool", 6);
    round.fetch();
    assert_eq!(round.owed(), [(1, 240)]);
    let [wool, flax] = ["wool", "flax"].map(|id| good(&round.rules, id));
    round.payday.credit.begin_payday();
    round.payday.credit.owe(0, 1, flax, 100);
    round.place.buildings[0].stock[wool] = 9;
    round.place.buildings[0].stock[flax] = 1;
    // Six pounds of wool are their price, and one of flax leaves 70 of the hundred. The workers were paid in nothing.
    assert_eq!(round.close(&[]), 70);
    assert_eq!(round.held("wool"), (vec![0, 6, 0, 0], 3));
    assert_eq!(round.held("flax"), (vec![0, 1, 0, 0], 0));
    assert_eq!(round.owed(), []);
    // What came back stays at home on the same day.
    round.place.buildings[0].stock[wool] = 0;
    round.fetch();
    assert_eq!(round.held("wool"), (vec![0, 6, 0, 0], 0));
    round.payday.credit.begin_payday();
    round.fetch();
    assert_eq!(round.held("wool"), (vec![0, 0, 0, 0], 6));
}

/// CK-836's wood for the salt pans lies in the same store and is no spare wood, at a payday as at the end of the year.
#[test]
fn the_firewood_of_a_pan_settles_no_debt() {
    let paid = |firewood: u64, closing: bool| {
        let mut round = Round::weavers(1);
        let wood = good(&round.rules, "hardwood");
        let price = round.rules.goods[wood].base_price;
        round.payday.credit.owe(0, 1, wood, 1000 * price);
        round.place.buildings[0].stock[wood] = 30 + firewood;
        let mut make = MonthMake::new(&round.rules, &round.place).unwrap();
        make.firewood.put(0, firewood).unwrap();
        let mut ledger = PlaceLedger::new(&round.rules, &round.place).unwrap();
        let receipts = Receipts::new(&round.rules, &round.place);
        let day = date(769, 3, 1, 0);
        make.part.begin_day(day);
        let (rules, place) = (&round.rules, &mut round.place);
        let (make, ledger) = (&mut make, &mut ledger);
        if closing {
            let done = round
                .payday
                .close(rules, place, day, make, ledger, &receipts);
            done.unwrap();
        } else {
            round.payday.credit.begin_payday();
            let done = round.payday.pay(rules, place, day, make, ledger, &receipts);
            done.unwrap();
        }
        assert_eq!(make.firewood.of(0, wood), firewood);
        round.held("hardwood")
    };
    for closing in [false, true] {
        let (homes, left) = paid(0, closing);
        assert!(homes[1] > 0, "{homes:?}");
        assert_eq!(paid(20, closing), (homes, left + 20));
    }
}

#[test]
fn the_largest_debt_is_paid_first_and_a_full_home_waits() {
    let mut round = Round::weavers(1);
    let [flax, leather] = ["flax", "leather"].map(|id| good(&round.rules, id));
    let credit: &mut Credit = &mut round.payday.credit;
    for (pop, value) in [(0, 60), (1, 80), (2, 80)] {
        credit.owe(0, pop, flax, value);
    }
    let bulky = good(&round.rules, "barley");
    round.place.pops[1].stock[bulky] = 1_000_000;
    round.place.buildings[0].stock[leather] = 4;
    // At 25 each home 2 comes down to 55 and home 0 is next, then home 2 again and home 0, now both under the debt of home 1.
    let mut make = MonthMake::new(&round.rules, &round.place).unwrap();
    let receipts = Receipts::new(&round.rules, &round.place);
    let mut protection = Protection {
        free: stock_rows(&round.place).unwrap(),
        ..Protection::default()
    };
    round
        .payday
        .credit
        .offer_clothes(
            &round.rules,
            &mut round.place,
            &mut make,
            &receipts,
            &mut protection,
        )
        .unwrap();
    assert_eq!(round.held("leather"), (vec![2, 0, 2, 0], 0));
    assert_eq!(protection.free[&Holding::Building(0)][leather], 0);
    assert_eq!(round.owed(), [(0, 10), (1, 80), (2, 30)]);

    // What a storehouse keeps for a home goes into the full home's account there. Leather it does not keep.
    let fish = good(&round.rules, "salmon");
    let house = storehouse(&round.rules, &mut round.place);
    round.place.buildings[0].stock[leather] = 1;
    round.place.buildings[0].stock[fish] = 9;
    assert_eq!(round.close(&["salmon"]), 10 + 2 + 5);
    let accounts = round.place.buildings[house].storehouse_accounts.as_ref();
    assert_eq!(accounts.unwrap().pops[1][fish], 2);
    assert_eq!(round.held("leather"), (vec![2, 0, 3, 0], 0));
    assert_eq!(round.held("salmon"), (vec![0; 4], 7));
}

#[test]
fn a_year_with_a_weaver_balances_and_pays_the_homes_that_brought_the_wool() {
    let mut round = Round::weavers(1);
    round.give(1, "wool", 12);
    let day = date(770, 1, 1, 0);
    let ledger = replay_place(&round.rules, &mut round.place, &round.land, 530_000, day).unwrap();
    let [wool, cloth] = ["wool", "woollen_cloth"].map(|id| good(&round.rules, id));
    assert_eq!(ledger.recipe_opened[wool], 12);
    // Seven of the twelve pounds are 280 by the second month and bring one cloth. No later debt comes to the price of another. The store
    // of a farm with one place keeps no cloth, so the rest is its owner's.
    assert_eq!(ledger.gross_recipe[cloth], 8);
    assert_eq!(ledger.household_opened[cloth], 0);
    assert_eq!(round.held("woollen_cloth"), (vec![0, 1, 0, 7], 0));
}

#[test]
fn hides_for_the_boats_of_the_month_stay_in_the_homes() {
    let camp = ck_economy_consumption::fixtures::boat_camp::Camp::new("currach", 1, false);
    let rules = camp.rules.clone();
    let land = camp.land().clone();
    let hides = good(&rules, "hides");
    let tanning = craft(&rules, "tanning");
    // What the farm of a place with two camps fetches of so many hides in two homes.
    let fetched = |held: [u64; 2], in_camp: u64| {
        let mut place = camp.state.places[0].clone();
        let mut second = place.buildings[0].clone();
        second.heir = None;
        place.buildings.push(second);
        for pop in &mut place.pops {
            let same = pop.employment[0].clone();
            pop.employment.push(same);
            pop.cells = crate::population::Population::default();
            pop.stock.fill(0);
        }
        for camp in &mut place.buildings {
            camp.stock.fill(0);
            camp.stock[hides] = in_camp;
            // As in the year before the start: no way is worked out.
            for level in &mut camp.level_records {
                ck_economy::internal::replay_testing::boat_wear::forget_way(&mut level.boat_wear);
            }
        }
        let farm = working_building(&rules, &mut place, "farm", tanning, 1);
        staffed(&mut place, farm, 0, "tanners", 1);
        for (pop, units) in place.pops.iter_mut().zip(held) {
            pop.stock[hides] = units;
        }
        let mut round = Round {
            payday: Payday::new(&rules, &place),
            rules: rules.clone(),
            land: land.clone(),
            place,
        };
        round.fetch();
        round.place.buildings[farm].stock[hides]
    };
    assert_eq!(fetched([1, 0], 0), 0);
    assert_eq!(fetched([1, 1], 0), 1);
    // The camps have their own.
    assert_eq!(fetched([1, 0], 1), 1);
}

#[test]
fn a_repair_lacks_its_part_of_the_month() {
    let rules = shipped();
    let straw = good(&rules, "straw");
    let mut place = fixture(&rules, "farm", 0, 1);
    place.buildings[0].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([("straw".into(), RepairAmount(730.into()))]),
        plan: None,
    });
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let lack = |stock: u64| {
        let mut building = place.buildings[0].clone();
        building.stock[straw] = stock;
        let goods = [straw].into();
        let lacks = boats_and_repairs_lack(&rules, &building, 769, &prices, &goods).unwrap();
        lacks.get(&straw).cloned().unwrap_or_default()
    };
    // Thirty of 365 days, beside the part of a bundle that the building's own upkeep takes. What it holds counts.
    assert!(lack(0) > Ratio::from(60));
    assert_eq!(lack(1), Ratio::from(60));
    assert_eq!(lack(41), Ratio::from(20));
    assert_eq!(lack(61), Ratio::ZERO);
}
