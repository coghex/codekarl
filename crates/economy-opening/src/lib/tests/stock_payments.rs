//! Payments and receipts from personal and shared stock.

use super::*;

#[test]
fn ck517_shared_barn_deposit_and_contract_receipt_follow_held_shares() {
    let rules = rules();
    let oats = good(&rules, "oats");
    let mut place = place(&rules, 2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.kind = "peasant".into();
        pop.workers = if index == 0 { 75 } else { 25 };
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.pantry_kcal.fill(0);
        pop.consumption.food_history = food_energy::FoodHistory::default();
        pop.consumption.food_out_history = food_energy::FoodHistory::default();
    }
    place.pops[0].stock[oats] = 4;
    let start = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, &place.pops, &start, "test", 0).unwrap();
    assert!(barn.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    barn.stock[oats] = 4;
    place.buildings.push(barn);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let shares = vec![vec![750, 250]];
    let held =
        |place: &PlaceState, pop| food_energy::held_kcal(&rules, place, pop, &shares).unwrap();
    assert_eq!(held(&place, 0), 284_200);
    assert_eq!(held(&place, 1), 40_600);
    place.pops[0].stock[oats] -= 4;
    assert_eq!(
        route_pop_surplus(
            &rules,
            &ck_economy::internal::food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            0,
            oats,
            4
        )
        .unwrap(),
        0
    );
    assert_eq!(held(&place, 0), 243_600);
    assert_eq!(held(&place, 1), 81_200);
    assert!(
        place
            .pops
            .iter()
            .all(|pop| pop.consumption.food_history.expected_kcal() == 0
                && pop.consumption.food_out_history.expected_kcal() == 0)
    );
    place.pops[0].stock[oats] =
        pop_store_accepts(&rules, 75, &place.pops[0].stock, oats, u64::MAX).unwrap();
    let stage = PlaceAssetStage::snapshot(&place).unwrap();
    let receipt = contracts::receive_good(&stage, &rules, &mut place, 0, oats, 2, false).unwrap();
    assert_eq!((receipt.held, receipt.unplaced), (2, 0));
    assert_eq!(place.buildings[0].stock[oats], 10);
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        60_900
    );
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        20_300
    );
}
