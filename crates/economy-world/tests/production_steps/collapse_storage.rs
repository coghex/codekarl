//! Stores that stand in a collapsed building (CK-499).

use ck_economy::contracts::ContractBook;
use ck_economy::disease::DiseaseStates;
use ck_economy::internal::storage_capacity::volume_used;
use ck_economy::{
    EconomyState, FarmlandQuality, PlaceProductionLedger, SexCounts, StorageIdentity,
    receipt_capacity_ml,
};
use ck_economy_hiring::structural_losses::settle_collapse;
use ck_economy_production::internal::stock_receipts::{receive_building, receive_storehouse};
use ck_economy_world::fixtures::{account, add_building, good, place, shipped, storehouse, world};
use ck_sim::Date;

#[test]
fn ck499_collapsed_barn_keeps_overcapacity_stock_until_withdrawal() {
    use ck_sim::Canonical;
    let rules = shipped();
    let oats = good(&rules, "oats");
    let mut place = place(&rules, 1);
    place.pops[0].disease_state = DiseaseStates::default();
    let barn = add_building(&rules, &mut place, "barn", 2);
    place.buildings[barn].storage = Some(StorageIdentity {
        owner_type: "peasant".into(),
    });
    place.buildings[barn].method_levels = vec![2];
    place.buildings[barn].condition.value = 0;
    place.buildings[barn].stock[oats] = 1500;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = ContractBook::default();
    settle_collapse(
        &rules,
        &mut place,
        barn,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
        &prices,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert_eq!(place.buildings[barn].stock[oats], 1500);
    place.buildings[barn].employment[0].workers = 1;
    place.buildings[barn].employment[0]
        .jobs
        .insert("keepers".into(), 1);
    place.buildings[barn].employment[0]
        .sex_jobs
        .insert("keepers".into(), SexCounts { men: 1, women: 0 });
    place.pops[0].employment[barn] = place.buildings[barn].employment[0].clone();
    let saved = world(vec![place]);
    let mut loaded = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let building = &mut loaded.places[0].buildings[barn];
    assert_eq!(receive_building(&rules, building, oats, 1).unwrap(), 1);
    assert_eq!(building.stock[oats], 1500);
    building.stock[oats] = 1400;
    assert_eq!(receipt_capacity_ml(&rules, building).unwrap(), 50_000_000);
    assert_eq!(
        volume_used(&rules, &building.stock, None).unwrap(),
        49_000_000
    );
    assert_eq!(receive_building(&rules, building, oats, 1).unwrap(), 0);
    assert_eq!(building.stock[oats], 1401);
}

#[test]
fn ck499_mixed_storehouse_collapse_keeps_accounts_and_group_capacity() {
    use ck_sim::Canonical;
    let rules = shipped();
    let oats = good(&rules, "oats");
    let vegetables = good(&rules, "vegetables");
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = DiseaseStates::default();
    }
    let house = storehouse(&rules, &mut place);
    place.buildings[house].levels = 3;
    place.buildings[house].method_levels = vec![2, 1, 0];
    place.buildings[house].condition.value = 0;
    account(&mut place, house, 0, oats, 800);
    account(&mut place, house, 1, oats, 600);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 100;
    place.buildings[house].stock[oats] += 100;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = ContractBook::default();
    settle_collapse(
        &rules,
        &mut place,
        house,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
        &prices,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert_eq!(place.buildings[house].method_levels, [1, 1, 0]);
    let saved = world(vec![place]);
    let mut loaded = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let building = &mut loaded.places[0].buildings[house];
    let accounts = building.storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            accounts.communal[oats]
        ),
        (800, 600, 100)
    );
    assert_eq!(building.stock[oats], 1500);
    assert_eq!(
        receive_storehouse(&rules, building, Some(0), oats, 1).unwrap(),
        1
    );
    assert_eq!(
        receive_storehouse(&rules, building, Some(0), vegetables, 1).unwrap(),
        0
    );
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().pops[0][vegetables],
        1
    );
}
