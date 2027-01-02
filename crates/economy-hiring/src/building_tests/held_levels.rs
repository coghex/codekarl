//! The places of levels that a boat holds, and a collapse among them.

use super::*;
use crate::fixtures::held_camp::{BARGE, HELD, PLAIN, camp, employ, places};

const SLOWER: (u16, u16) = (474, 370);

#[test]
fn a_level_held_by_its_boat_has_the_places_its_boat_can_use() {
    for (level, expected) in [
        (PLAIN, 10),
        (HELD, 9),
        (SLOWER, 8),
        (BARGE, 10),
        ((568, 527), 10),
    ] {
        let (rules, place, index) = camp(&[level]);
        assert_eq!(
            places(&rules, &place.buildings[index]),
            expected,
            "{level:?}"
        );
        let store = store_capacity_ml(&rules, &place.buildings[index]).unwrap();
        let (_, plain, _) = camp(&[PLAIN]);
        assert_eq!(
            store,
            store_capacity_ml(&rules, &plain.buildings[index]).unwrap()
        );
    }

    let (rules, mut place, index) = camp(&[HELD, SLOWER]);
    let mut both = place.buildings[index].clone();
    let def = definition(&rules, &both).unwrap();
    let pools = building_job_pools(def, &both).unwrap();
    assert_eq!(pools[0].places, 17);
    let staffed = daily_production::level_staffed_micro(def, &both, &pools, &[17_000_000]);
    assert_eq!(staffed.unwrap(), [9_000_000, 8_000_000]);
    both.level_records[0].paused = true;
    assert_eq!(places(&rules, &both), 8);

    // Paused, the first level releases nine of the seventeen.
    employ(&mut place, index, 17);
    test_offers(def, &mut place.buildings[index]);
    place.buildings[index].level_records[0].paused = true;
    trim_and_rank_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        def,
        index,
        10,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert_eq!(place.buildings[index].employment[0].workers, 8);
}

#[test]
fn a_collapse_leaves_a_held_level_its_boat_weight_and_factor_and_the_camp_its_fuel_hands() {
    let (rules, mut place, index) = camp(&[HELD, HELD]);
    let def = definition(&rules, &place.buildings[index]).unwrap().clone();
    test_offers(&def, &mut place.buildings[index]);
    let hands = BTreeMap::from([("fellers".to_owned(), 14)]);
    place.buildings[index].fuel_hands = hands.clone();
    place.pops[0].cells.men.adults = 50;
    employ(&mut place, index, 18);
    place.buildings[index].condition.value = 0;
    let prices = place.prices_milli.clone();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    settle_collapse(
        &rules,
        &mut place,
        index,
        date,
        &prices,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut contracts::ContractBook::default(),
    )
    .unwrap();
    let camp = &place.buildings[index];
    let left = &camp.level_records[..];
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].weight_pm, left[0].ore_factor_pm), HELD);
    assert_eq!(left[0].boat, Some(0));
    assert_eq!(places(&rules, camp), 9);
    assert_eq!(camp.employment[0].jobs["fellers"], 9);
    assert_eq!(camp.fuel_hands, hands);
}
