//! The boats of levels that are given up or fall.

use super::*;
use crate::fixtures::level_farms::{staffed_farm as farm, test_offers};
use ck_economy::{internal::ore_claims::OreHolders, ore_claims::SavedOreClaim};
use ck_economy_hiring::internal::structural_losses::settle_lost_units;

fn method_at(rules: &Rules, kind: &str, id: &str) -> usize {
    rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == id)
        .unwrap()
}

fn claim(own: u64, cells: &[u32]) -> SavedOreClaim {
    SavedOreClaim {
        local_pm: own,
        cells: cells.to_vec(),
    }
}

fn date(month: u8) -> Date {
    Date {
        year: 768,
        month,
        day: 1,
        hour: 12,
    }
}

#[test]
fn the_boats_of_lost_levels_go_to_the_owners_kind_of_pop() {
    let (rules, mut place) = farm(5);
    let camp = crate::tests::add_building(&rules, &mut place, "lumber_camp", 2);
    place.buildings[camp].owner_type = Some("peasant".into());
    let boat = rules
        .vehicles
        .iter()
        .position(|kind| kind.water.as_deref() == Some("barge"))
        .map(|kind| u32::try_from(kind).unwrap());
    let felling = method_at(&rules, "lumber_camp", "woodcutting");
    place.buildings[camp].method_levels = vec![0; felling + 1];
    place.buildings[camp].method_levels[felling] = 2;
    let size = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "lumber_camp")
        .unwrap()
        .methods[felling]
        .size_units;
    place.buildings[camp].units = 2 * size;
    let def = definition(&rules, &place.buildings[camp]).unwrap().clone();
    test_offers(&def, &mut place.buildings[camp]);
    crate::tests::sync_levels(&rules, &mut place.buildings[camp]);
    assert_eq!(place.buildings[camp].level_records.len(), 2);
    for (record, cell) in place.buildings[camp].level_records.iter_mut().zip([10, 20]) {
        record.ore_claim = Some(claim(0, &[cell, cell + 1, cell + 2, cell + 3]));
        record.ore_factor_pm = 686;
        record.boat = boat;
        // Each owes a wear many times over (CK-741).
        ck_economy::internal::testing::set_boat_wear_days(
            record,
            ExactRatio::from_unsigned(9_000 + u128::from(cell), 1),
        );
    }
    let mut counters = crate::TradeCounters {
        vehicles: 7,
        ..Default::default()
    };
    let before = place.trade.vehicles.len();
    // The first is given up as a downsize does, by its number, and the last falls with the building.
    let mut lose = |place: &mut PlaceState, order: Option<&[u32]>| {
        place.buildings[camp].condition.value = 0;
        let prices = place.prices_milli.clone();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        settle_lost_units(
            &rules,
            place,
            camp,
            date(4),
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut crate::contracts::ContractBook::default(),
            order,
        )
        .unwrap();
        assert!(ledger.boat_wear.iter().all(|&units| units == 0));
        ck_economy_trade::internal::trade::give_freed_boats(
            &rules,
            std::slice::from_mut(place),
            &mut counters,
        )
        .unwrap();
    };
    // What it holds pays nothing when a level is lost.
    let wood = good_at(&rules, "hardwood");
    place.buildings[camp].stock[wood] = 7;
    lose(&mut place, Some(&[0]));
    let left = &place.buildings[camp].level_records;
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].number, left[0].boat), (0, boat));
    assert_eq!(
        ck_economy::internal::testing::boat_wear_days(&left[0]),
        ExactRatio::from_unsigned(9_020, 1)
    );
    assert!(place.buildings[camp].stock[wood] >= 7);
    let given = place.trade.vehicles[before..].to_vec();
    assert_eq!(given.len(), 1);
    assert!(given[0].free);
    assert_eq!(Some(given[0].kind), boat);
    assert_eq!(place.pops[given[0].pop as usize].kind, "peasant");
    lose(&mut place, None);
    assert!(place.buildings[camp].level_records.is_empty());
    let numbers: Vec<_> = place.trade.vehicles[before..]
        .iter()
        .map(|vehicle| vehicle.number)
        .collect();
    assert_eq!(numbers, [8, 9]);
    let mut holders = OreHolders::default();
    assert!(holders.refresh_place(0, &place) && holders.cells.is_empty());
}
