//! The paths on which food comes into a building or leaves it without its workers' part (CK-796).

use crate::fixtures::workers_farm::{Farm, made};
use crate::liquidation_payday::liquidate_insolvent_with_locks;
use crate::{DailyConsumptionLedger, OwnerTurn, PlaceProductionLedger, WorkersPart};
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures;
use ck_economy::fixtures::workers_farm::{HANDS, OATS, OWNERS, at};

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
    let room = crate::pop_store_accepts(&farm.rules, people, home, meat, 1);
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
