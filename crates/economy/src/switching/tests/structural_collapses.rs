//! Structural collapses.

use super::*;

#[test]
fn ck499_condition_change_retargets_saved_repair_materials() {
    use ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 5;
    place.buildings[farm].condition.value = 100_000;
    place.buildings[farm].condition.repair_intent = Some(crate::building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: None,
    });
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let zero = R::ZERO;
    assert!(
        !settle_structural_upkeep(
            &rules,
            &mut place,
            farm,
            date,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
            &R::from_signed(1, 2),
            &zero,
            &zero
        )
        .unwrap()
    );
    assert_eq!(place.buildings[farm].condition.value, 98_800);
    assert_eq!(
        place.buildings[farm]
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .remaining_materials["straw"]
            .0,
        R::from_signed(3763, 75)
    );
}

#[test]
fn ck499_place_upkeep_settles_in_order_and_rolls_back_errors() {
    use ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let first = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let second = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[first].condition.value = 80_000;
    place.buildings[second].condition.value = 80_000;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let zero = R::ZERO;
    let mut outcomes = vec![None; place.buildings.len()];
    outcomes[first] = Some(StructuralUpkeepOutcome {
        unmet: R::from_signed(1, 2),
        iron: zero.clone(),
        makeshift: zero.clone(),
    });
    outcomes[second] = Some(StructuralUpkeepOutcome {
        unmet: R::from(2),
        iron: zero.clone(),
        makeshift: zero.clone(),
    });
    let before_place = place.clone();
    let before_ledger = ledger.clone();
    let before_book = book.clone();
    assert!(
        settle_place_structural_upkeep(
            &rules,
            &mut place,
            date,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
            &outcomes
        )
        .is_err()
    );
    assert_eq!(place, before_place);
    assert_eq!(ledger, before_ledger);
    assert_eq!(book, before_book);
    outcomes[second].as_mut().unwrap().unmet = zero;
    let collapsed = settle_place_structural_upkeep(
        &rules,
        &mut place,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
        &outcomes,
    )
    .unwrap();
    assert!(!collapsed[first] && !collapsed[second]);
    assert_eq!(place.buildings[first].condition.value, 78_800);
    assert_eq!(place.buildings[second].condition.value, 80_000);
}

#[test]
fn ck499_place_upkeep_rolls_back_a_collapse_if_a_later_outcome_fails() {
    use ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].disease_state = crate::disease::DiseaseStates::default();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let later = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm].units = 5;
    place.buildings[farm].condition.value = 0;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let zero = R::ZERO;
    let mut outcomes = vec![None; place.buildings.len()];
    outcomes[farm] = Some(StructuralUpkeepOutcome {
        unmet: R::from_signed(1, 2),
        iron: zero.clone(),
        makeshift: zero.clone(),
    });
    outcomes[later] = Some(StructuralUpkeepOutcome {
        unmet: R::from(2),
        iron: zero.clone(),
        makeshift: zero.clone(),
    });
    let original_place = place.clone();
    let original_ledger = ledger.clone();
    let original_book = book.clone();
    assert!(
        settle_place_structural_upkeep(
            &rules,
            &mut place,
            date,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
            &outcomes
        )
        .is_err()
    );
    assert_eq!(place, original_place);
    assert_eq!(ledger, original_ledger);
    assert_eq!(book, original_book);
    outcomes[later].as_mut().unwrap().unmet = zero;
    let collapsed = settle_place_structural_upkeep(
        &rules,
        &mut place,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
        &outcomes,
    )
    .unwrap();
    assert!(collapsed[farm]);
    assert!(place.buildings[farm].condition.ruins_only);
}

#[test]
fn ck499_structural_upkeep_delays_collapse_until_a_later_month() {
    use ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].disease_state = crate::disease::DiseaseStates::default();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm].units = 5;
    place.buildings[farm].condition.value = 1;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    let missing = R::from_signed(1, 1000);
    let zero = R::ZERO;
    let date = Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    assert!(
        !settle_structural_upkeep(
            &rules,
            &mut place,
            farm,
            date,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
            &missing,
            &zero,
            &zero
        )
        .unwrap()
    );
    assert_eq!(place.buildings[farm].condition.value, 0);
    assert_eq!(place.buildings[farm].units, 5);
    let next = Date { month: 4, ..date };
    assert!(
        settle_structural_upkeep(
            &rules,
            &mut place,
            farm,
            next,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
            &missing,
            &zero,
            &zero
        )
        .unwrap()
    );
    assert_eq!(place.buildings[farm].units, 0);
    assert!(place.buildings[farm].condition.ruins_only);
}

#[test]
fn ck499_collapse_reconciles_shared_estate_herd_locks() {
    use crate::contracts::Resource;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 99;
    place.pops[1].id = 42;
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "cattle_herding")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    place.buildings[farm].method_levels[method] = 2;
    place.buildings[farm].units = 10;
    place.buildings[farm].condition.value = 0;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cattle] = 1000;
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    book.capture_estate(&place, 1).unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    // An inconsistent estate order is detected after staging the geometry;
    // none of the three caller-owned values may be committed on error.
    let mut bad_book = book.clone();
    bad_book.estates.remove(&42);
    let before_bad_book = bad_book.clone();
    let before_place = place.clone();
    let before_ledger = ledger.clone();
    assert!(
        settle_collapse(
            &rules,
            &mut place,
            farm,
            Date {
                year: 768,
                month: 4,
                day: 1,
                hour: 12
            },
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut bad_book
        )
        .is_err()
    );
    assert!(place == before_place);
    assert_eq!(ledger, before_ledger);
    assert_eq!(bad_book, before_bad_book);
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
    let survivors = place.buildings[farm].herds[cattle];
    assert!(survivors > 0 && survivors < 1000);
    assert_eq!(ledger.herd_deaths[cattle], 1000 - survivors);
    let resource = Resource::Herd(u32::try_from(cattle).unwrap());
    let a = book.estates[&99].buildings[&(u32::try_from(farm).unwrap())][&resource];
    let b = book.estates[&42].buildings[&(u32::try_from(farm).unwrap())][&resource];
    assert_eq!(a + b, survivors);
    assert_eq!(a, survivors.div_ceil(2));
}

#[test]
fn ck499_parallel_place_collapses_match_sequential_estate_results() {
    use rayon::prelude::*;
    let rules = crate::fixtures::shipped();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "cattle_herding")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let mut places = Vec::new();
    let mut original = crate::contracts::ContractBook::default();
    for (id, owner) in [("a", 42), ("b", 99)] {
        let mut place = crate::fixtures::place(&rules, 1);
        place.id = id.into();
        place.pops[0].id = owner;
        place.pops[0].disease_state = crate::disease::DiseaseStates::default();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
        place.buildings[farm].method_levels[method] = 2;
        place.buildings[farm].units = 10;
        place.buildings[farm].condition.value = 0;
        place.buildings[farm]
            .wage_offers
            .insert("peasant_labour".into(), 1000);
        crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[cattle] = 1000;
        crate::swap_tests::own(&mut place, farm, 0, 1);
        original.capture_estate(&place, 0).unwrap();
        places.push(place);
    }
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let apply = |mut place: PlaceState, mut book: crate::contracts::ContractBook| {
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        settle_collapse(
            &rules,
            &mut place,
            0,
            date,
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut book,
        )
        .unwrap();
        (place, book, ledger)
    };
    let mut sequential_book = original.clone();
    let mut sequential = Vec::new();
    for place in &places {
        let (place, next, ledger) = apply(place.clone(), sequential_book);
        sequential_book = next;
        sequential.push((place, ledger));
    }
    let parallel = places
        .par_iter()
        .map(|place| apply(place.clone(), original.clone()))
        .collect::<Vec<_>>();
    let mut merged = original.clone();
    for (index, (place, changed, ledger)) in parallel.into_iter().enumerate() {
        merged
            .merge_place_estate_changes(&original, &changed, &place.id)
            .unwrap();
        assert!(place == sequential[index].0);
        assert_eq!(ledger, sequential[index].1);
    }
    assert_eq!(merged, sequential_book);
}

#[test]
fn ck499_collapse_settles_workers_after_removing_newest_records() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].disease_state = crate::disease::DiseaseStates::default();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 4);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let field = def
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let herd = def
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    place.buildings[farm].method_levels[field] = 1;
    place.buildings[farm].method_levels[herd] = 3;
    place.buildings[farm].units = 10;
    place.buildings[farm].condition.value = 0;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 16);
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
    assert_eq!(place.buildings[farm].units, 5);
    assert_eq!(place.buildings[farm].level_records.len(), 1);
    assert_eq!(place.buildings[farm].employment[0].workers, 10);
    assert_eq!(
        place.pops[0].employment[farm],
        place.buildings[farm].employment[0]
    );
    assert_eq!(place.buildings[farm].condition.ruins.len(), 1);
}
