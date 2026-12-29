//! The paths on which food comes into a building or leaves it without its workers' part (CK-796).

use super::*;
use crate::{
    OwnerTurn, PlaceProductionLedger, contracts, contracts::PlaceAssetStage,
    liquidation_payday::liquidate_insolvent_with_locks,
};

/// A farm whose hands are owed forty. It has made a hundred units of a food: forty are the hands', and sixty are the owners'.
fn made(id: &str) -> Farm {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 40);
    farm.makes(id, 100);
    assert_eq!((farm.store(id), farm.part(id)), (100, 40));
    farm
}

#[test]
fn what_comes_from_another_building_makes_no_part_there() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    let (oats, slot) = (farm.good("oats"), u32::try_from(HANDS).unwrap());
    let other = swap_tests::add_building(&farm.rules, &mut farm.place, "farm", 1);
    swap_tests::own(&mut farm.place, other, OWNERS, 1);
    let raising = method(&farm.rules, "mixed_farming");
    let levels = &mut farm.place.buildings[other].method_levels;
    levels.fill(0);
    levels[raising] = 1;
    support::sync_levels(&farm.rules, &mut farm.place.buildings[other]);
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

#[test]
fn owners_pay_a_contract_only_past_the_part() {
    for owners_side in [60, 0] {
        let mut farm = made("oats");
        let (oats, key) = (farm.good("oats"), farm.key("oats"));
        farm.sells("oats", 60 - owners_side).unwrap();
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        // This is also what an owner has for the lords' winter meal.
        let stage = PlaceAssetStage::snapshot(&farm.place).unwrap();
        let assets = stage.available_good_assets(&farm.place, OWNERS, oats, &locks);
        assert_eq!(assets, Some(owners_side));

        let resource = Resource::Good(key);
        let parties = [OWNERS, MORE_HANDS].map(|pop| farm.place.pops[pop].id);
        for party in parties {
            let credit = contracts::Credit::new(500).unwrap();
            farm.book.credit.insert(party, credit);
        }
        let term = contracts::TermItem {
            base_millionths: 90_000_000,
            arrears: 0,
            carry: contracts::TermCarry::default(),
        };
        let direction = contracts::Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: contracts::OrderedBundle::default(),
            final_payment: contracts::OrderedBundle::default(),
            principal: contracts::OrderedBundle::default(),
            term: BTreeMap::from([(resource, term)]).into(),
            rate_pm: 1000,
            term_due_once: false,
        };
        // It begins on 7 May, and the first payment is due 31 days later.
        let (begins, due) = (at(5, 7, 0), at(6, 7, 0));
        let days = contracts::Period::Days(31);
        let loan = contracts::Contract {
            kind: "loan".into(),
            parties,
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(begins, days, Some(2)).unwrap(),
            directions: vec![direction],
        };
        let (rules, book) = (farm.rules.clone(), farm.book.clone());
        let mut world = fixtures::world(vec![farm.place]);
        world.contracts = book;
        world.contracts.insert(loan).unwrap();
        contracts::run_due_and_close_stage(&rules, &mut world, due, &BTreeMap::new()).unwrap();
        let building = &world.places[0].buildings[0];
        assert_eq!(building.stock[oats], 40);
        assert_eq!(building.workers_part.counts(key), 40);
        let owed = &world.contracts.records[&1].directions[0].term[&resource];
        assert_eq!(owed.arrears, 90 - owners_side);
    }
}

#[test]
fn a_dead_owners_half_is_settled_out_of_what_lies_past_the_part() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    // Two homes own the farm, and the hands are owed forty.
    farm.place.pops[MORE_HANDS].workers = 10;
    farm.place.buildings[0].heir = None;
    swap_tests::own(&mut farm.place, 0, MORE_HANDS, 1);
    support::prepare_test_people(&mut farm.place);
    farm.owes(HANDS, 40);
    farm.makes("oats", 100);
    assert_eq!((farm.store("oats"), farm.part("oats")), (100, 40));
    let (oats, key) = (farm.good("oats"), farm.key("oats"));
    farm.book.capture_estate(&farm.place, OWNERS).unwrap();
    let resource = Resource::Good(key);
    let parties = [OWNERS, HANDS].map(|pop| farm.place.pops[pop].id);
    assert_eq!(farm.book.estates[&parties[0]].buildings[&0][&resource], 30);

    // The estate owes ninety, and has half of the sixty.
    farm.book
        .credit
        .insert(parties[1], contracts::Credit::new(500).unwrap());
    let direction = contracts::Direction {
        given_value: 0,
        value_ahead: 0,
        payer: 0,
        initial: contracts::OrderedBundle::default(),
        final_payment: BTreeMap::from([(resource, 90)]).into(),
        principal: contracts::OrderedBundle::default(),
        term: contracts::OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    let monthly = contracts::Period::Monthly;
    let loan = contracts::Contract {
        kind: "loan".into(),
        parties,
        start: 0,
        number: 0,
        schedule: contracts::Schedule::new(at(1, 1, 0), monthly, Some(12)).unwrap(),
        directions: vec![direction],
    };
    farm.book.insert(loan).unwrap();
    farm.place.pops[OWNERS].workers = 0;
    let before = farm.home(HANDS, "oats");
    let mut world = fixtures::world(vec![farm.place]);
    world.contracts = farm.book;
    contracts::run_noon_stage(&farm.rules, &mut world, at(6, 7, 0), &BTreeMap::new(), 0).unwrap();
    let place = &world.places[0];
    assert_eq!(place.pops[HANDS].stock[oats] - before, 30);
    assert_eq!(place.buildings[0].stock[oats], 70);
    assert_eq!(place.buildings[0].workers_part.counts(key), 40);
    assert!(world.contracts.estates.is_empty());
}

#[test]
fn a_trader_loads_only_what_lies_past_the_part() {
    let load = |owed: u64| {
        // The owners' diet has no oats, so their home counts on none of the farm's.
        let mut farm = Farm::new(&[("barley", 1000)], &["mixed_farming"], &[]);
        farm.owes(HANDS, owed);
        farm.makes("oats", 100);
        assert_eq!(farm.part("oats"), owed);
        let oats = farm.good("oats");
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        let empty = vec![0; farm.rules.goods.len()];
        let mut wanted = empty.clone();
        wanted[oats] = 100;
        let prices = farm.place.prices_milli.clone();
        let (rules, place) = (&farm.rules, &farm.place);
        let mut store = crate::food_lots::FoodStore::plain(rules, place, &locks, &prices).unwrap();
        let taken = crate::trade::take(
            &farm.rules,
            &mut farm.place,
            &prices,
            OWNERS,
            &wanted,
            &vec![0; farm.rules.herd_species.len()],
            &locks,
            &empty,
            &mut spoilage::Ages::default(),
            false,
            &mut store,
        )
        .unwrap();
        assert_eq!(farm.store("oats"), 100 - taken.goods[oats]);
        assert_eq!(farm.part("oats"), owed);
        taken.goods[oats]
    };
    // The farm keeps some seed back whoever it owes.
    assert!(load(40) > 0);
    assert_eq!(load(40) + 40, load(0));
}

#[test]
fn what_supplies_the_owners_home_lies_past_the_part() {
    let farm = made("ale");
    let ale = farm.good("ale");
    let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
    let view = locks.supply_view(&farm.place, &farm.rules).unwrap();
    assert_eq!(view.buildings[0].stock[ale], 60);
}

#[test]
fn an_emergency_slaughter_makes_no_part() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 1_000_000);
    let rules = &farm.rules;
    let mut herds = rules.herd_species.iter();
    let cattle = herds.position(|species| species.animal == "cattle");
    let cattle = cattle.unwrap();
    let meat = rules.herd_species[cattle].yields.iter().find(|item| {
        let good = &rules.goods[fixtures::good(rules, &item.good)];
        good.kcal > 0 && item.units > 0
    });
    let meat = fixtures::good(rules, &meat.unwrap().good);
    // The owners' home is full, so what they kill is sent on to their farm.
    let straw = farm.good("straw");
    farm.rules.goods[straw].stacked_outside = false;
    farm.place.pops[OWNERS].stock[straw] = 1_000_000;
    let people = farm.place.pops[OWNERS].workers;
    let home = &farm.place.pops[OWNERS].stock;
    let room = stock_receipts::pop_store_accepts(&farm.rules, people, home, meat, 1);
    assert_eq!(room.unwrap(), 0);
    farm.place.buildings[0].herds = vec![0; farm.rules.herd_species.len()];
    farm.place.buildings[0].herds[cattle] = 1;
    farm.place.pops[OWNERS].consumption.food_part_pm = 0;
    let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
    let mut ledger = DailyConsumptionLedger::place_totals(&farm.rules);
    crate::butcher_emergency_with_locks(
        &farm.rules,
        &mut farm.place,
        OWNERS,
        1,
        &mut ledger,
        &locks,
        &mut OwnerTurn::outside(),
    )
    .unwrap();
    let building = &farm.place.buildings[0];
    assert_eq!(building.herds[cattle], 0);
    assert!(building.stock[meat] > 0);
    assert_eq!(building.workers_part, WorkersPart::default());
}

#[test]
fn a_farm_wound_up_has_neither_part_nor_worth_drawn() {
    let mut farm = made("oats");
    let (oats, slot) = (farm.good("oats"), u32::try_from(HANDS).unwrap());
    let building = &mut farm.place.buildings[0];
    building.workers_part.drawn.insert(slot, 5);
    building.workers_part.month_days = 30;
    building.wage_arrears.insert(slot, u64::MAX / 4);
    let locks = PlaceEstateLocks::before_parts(&farm.place, &farm.book).unwrap();
    let mut ledger = PlaceProductionLedger::new(
        &farm.place.id,
        farm.rules.goods.len(),
        farm.rules.herd_species.len(),
    );
    liquidate_insolvent_with_locks(
        &farm.rules,
        &mut farm.place,
        0,
        &crate::FarmlandQuality::uniform(farm.rules.fertility_reference_pm),
        &mut ledger,
        at(7, 1, 12),
        &locks,
    )
    .unwrap();
    let building = &farm.place.buildings[0];
    assert!(building.abandoned && building.wage_current.is_empty());
    assert_eq!(building.stock[oats], 0);
    assert_eq!(building.workers_part, WorkersPart::default());
    assert_eq!(farm.home(HANDS, "oats"), 100);
}
