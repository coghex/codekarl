//! Structural collapses that preserve stock and keeper accounts.

use super::*;

#[test]
fn ck499_final_collapse_retains_owners_and_stock_after_releasing_workers() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let herd = def
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    place.buildings[farm].method_levels[herd] = 1;
    place.buildings[farm].units = 1;
    place.buildings[farm].condition.value = 0;
    place.buildings[farm].stock[0] = 7;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    settle_collapse(
        &rules,
        &mut place,
        farm,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].units, 0);
    assert!(place.buildings[farm].condition.ruins_only);
    assert_eq!(place.buildings[farm].stock[0], 7);
    assert!(
        place.buildings[farm]
            .employment
            .iter()
            .all(|entry| entry.workers == 0)
    );
    assert_eq!(
        crate::resolve_owner_shares(&mut place, farm).unwrap(),
        [500, 500]
    );
}

#[test]
fn a_partial_storehouse_collapse_leaves_the_storehouse_to_its_owners() {
    // With a disease census the staff are settled by sex, without one by count.
    let cases = [(false, 0), (false, 1), (true, 0), (true, 1)];
    let after = cases.map(|(census, keepers)| {
        let (rules, mut place, store) = storehouse_after_a_peasant_farm(keepers);
        for pop in &mut place.pops {
            pop.disease_state = crate::disease::DiseaseStates::default();
        }
        if census {
            place.pops[0].disease_state.diseases.insert(
                "marker".into(),
                crate::disease::DiseaseTrack {
                    introduction_ppm: 0,
                    cells: std::array::from_fn(|_| crate::disease::DiseaseCell::default()),
                },
            );
        }
        place.buildings[store].condition.value = 0;
        // The collapse first resolves the storehouse in its place, which resolves the buildings before it; settling adds nothing.
        let mut resolved = place.clone();
        crate::resolve_owner_shares(&mut resolved, store).unwrap();
        let prices = place.prices_milli.clone();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        settle_collapse(
            &rules,
            &mut place,
            store,
            Date {
                year: 768,
                month: 4,
                day: 1,
                hour: 12,
            },
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut crate::contracts::ContractBook::default(),
        )
        .unwrap();
        let building = &place.buildings[store];
        assert_eq!(building.levels, 1);
        assert_eq!(place.buildings[..store], resolved.buildings[..store]);
        let (abandoned, heir) = (building.abandoned, building.heir);
        let owners = crate::resolve_owner_shares(&mut place, store).unwrap();
        ((census, keepers), abandoned, heir, owners)
    });
    assert_eq!(
        after,
        cases.map(|case| (case, false, None, vec![1000, 0, 0]))
    );
}

#[test]
fn ck499_barn_collapse_preserves_stock_and_level_count() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].disease_state = crate::disease::DiseaseStates::default();
    let barn = crate::swap_tests::add_building(&rules, &mut place, "barn", 2);
    place.buildings[barn].method_levels = vec![2];
    place.buildings[barn].condition.value = 0;
    place.buildings[barn].stock[0] = 7;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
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
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert_eq!(place.buildings[barn].levels, 1);
    assert_eq!(place.buildings[barn].method_levels, [1]);
    assert_eq!(place.buildings[barn].stock[0], 7);
}

#[test]
fn ck499_collapsed_barn_keeps_overcapacity_stock_until_withdrawal() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::shipped();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].disease_state = crate::disease::DiseaseStates::default();
    let barn = crate::swap_tests::add_building(&rules, &mut place, "barn", 2);
    place.buildings[barn].storage = Some(crate::StorageIdentity {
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
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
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
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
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
        .insert("keepers".into(), crate::SexCounts { men: 1, women: 0 });
    place.pops[0].employment[barn] = place.buildings[barn].employment[0].clone();
    let saved = crate::fixtures::world(vec![place]);
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let building = &mut loaded.places[0].buildings[barn];
    assert_eq!(
        crate::receive_building(&rules, building, oats, 1).unwrap(),
        1
    );
    assert_eq!(building.stock[oats], 1500);
    building.stock[oats] = 1400;
    assert_eq!(
        crate::receipt_capacity_ml(&rules, building).unwrap(),
        50_000_000
    );
    assert_eq!(
        crate::volume_used(&rules, &building.stock, None).unwrap(),
        49_000_000
    );
    assert_eq!(
        crate::receive_building(&rules, building, oats, 1).unwrap(),
        0
    );
    assert_eq!(building.stock[oats], 1401);
}

#[test]
fn ck499_mixed_storehouse_collapse_keeps_accounts_and_group_capacity() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::shipped();
    let oats = crate::fixtures::good(&rules, "oats");
    let vegetables = crate::fixtures::good(&rules, "vegetables");
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    place.buildings[house].levels = 3;
    place.buildings[house].method_levels = vec![2, 1, 0];
    place.buildings[house].condition.value = 0;
    crate::swap_tests::account(&mut place, house, 0, oats, 800);
    crate::swap_tests::account(&mut place, house, 1, oats, 600);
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
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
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
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert_eq!(place.buildings[house].method_levels, [1, 1, 0]);
    let saved = crate::fixtures::world(vec![place]);
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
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
        crate::receive_storehouse(&rules, building, Some(0), oats, 1).unwrap(),
        1
    );
    assert_eq!(
        crate::receive_storehouse(&rules, building, Some(0), vegetables, 1).unwrap(),
        0
    );
    assert_eq!(
        building.storehouse_accounts.as_ref().unwrap().pops[0][vegetables],
        1
    );
}

#[test]
fn ck499_last_storehouse_collapse_keeps_backed_accounts_after_reload() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::shipped();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    place.buildings[house].method_levels = vec![1, 0, 0];
    place.buildings[house].condition.value = 0;
    crate::swap_tests::account(&mut place, house, 0, oats, 8);
    crate::swap_tests::account(&mut place, house, 1, oats, 6);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 1;
    place.buildings[house].stock[oats] += 1;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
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
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
    )
    .unwrap();
    assert!(place.buildings[house].condition.ruins_only);
    let saved = crate::fixtures::world(vec![place]);
    let loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let building = &loaded.places[0].buildings[house];
    let accounts = building.storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            accounts.communal[oats]
        ),
        (8, 6, 1)
    );
    assert_eq!(building.stock[oats], 15);
    assert!(building.condition.ruins_only);
}
