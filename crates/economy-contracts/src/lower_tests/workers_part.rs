//! Contracts are paid past the workers' part of a building's food (CK-796).

use super::*;
use crate::contract_data::{Resource, locks::PlaceEstateLocks, stage::PlaceAssetStage};
use crate::fixtures::workers_farm::{HANDS, MORE_HANDS, OATS, OWNERS, at};
use ck_economy_consumption::fixtures::workers_farm::made;

#[test]
fn owners_pay_a_contract_only_past_the_part() {
    for owners_side in [60, 0] {
        let mut farm = made("oats");
        let (oats, key) = (farm.good("oats"), farm.key("oats"));
        farm.sells("oats", 60 - owners_side).unwrap();
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        // This is also what an owner has for the lords' winter meal.
        let stage = PlaceAssetStage::snapshot(&farm.place).unwrap();
        let assets = ck_economy_consumption::internal::contract_tests::available_good_assets(
            &stage,
            &farm.place,
            OWNERS,
            oats,
            &locks,
        );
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
    let mut farm =
        ck_economy_consumption::fixtures::workers_farm::Farm::new(OATS, &["mixed_farming"], &[]);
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
