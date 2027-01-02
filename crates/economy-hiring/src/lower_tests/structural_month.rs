//! The month of decay: unmet upkeep, and ruins that are cleared away.

use crate::structural_month::{remove_expired_ruins, structural_month};

#[test]
fn ck499_structural_month_applies_unmet_upkeep_and_reconciles() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].condition.value = 100_000;
    let prices = place.prices_milli.clone();
    let mut book = crate::contracts::ContractBook::default();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 0,
    };
    let month = structural_month(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].condition.value, 97_600);
    assert!(month.segment.reconciles());
    assert_eq!(month.ledger.stock_before, month.ledger.stock_after);
    assert!(place.buildings[farm].condition.repair_intent.is_none());
}

#[test]
fn ck499_structural_month_removes_expired_empty_ruin_and_records_fractional_loss() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 0;
    place.buildings[farm].condition.ruins_only = true;
    place.buildings[farm]
        .condition
        .ruins
        .push(ck_economy::building_condition::Ruin {
            form: crate::BuildingForm::WattleClay,
            units: 1,
            year: 768,
            month: 4,
        });
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let prices = place.prices_milli.clone();
    let mut book = crate::contracts::ContractBook::default();
    let date = ck_sim::Date {
        year: 773,
        month: 4,
        day: 1,
        hour: 0,
    };
    let month = structural_month(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert!(place.buildings.is_empty());
    assert_eq!(place.counters.current.ruin_removed_milli["hardwood"], 300);
    assert!(month.segment.reconciles());
    assert_eq!(month.ledger.stock_before, month.ledger.stock_after);
}

#[test]
fn ck518_removed_storehouse_writes_off_unpaid_fees() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let slot = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let building = &mut place.buildings[slot];
    building.units = 0;
    building.levels = 0;
    building.condition.ruins_only = true;
    building.storehouse_accounts =
        Some(ck_economy::internal::hiring_tests::empty_storehouse_accounts(&rules, 1));
    building.fee_pending[salt] = 3;
    ck_economy::internal::testing::set_fee_spoilage(
        building,
        u32::try_from(salt).unwrap(),
        200_000,
    );
    let mut book = crate::contracts::ContractBook::default();
    let prices = place.prices_milli.clone();
    let date = ck_sim::Date {
        year: 773,
        month: 4,
        day: 1,
        hour: 0,
    };
    remove_expired_ruins(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert!(
        place
            .buildings
            .iter()
            .all(|building| building.kind != "storehouse")
    );
    assert_eq!(place.counters.current.ruin_removed_milli["sea_salt"], 3_000);
    let mut bytes = Vec::new();
    ck_economy::internal::hiring_tests::encode_place_counters(&place.counters, &mut bytes).unwrap();
    let loaded =
        ck_economy::internal::hiring_tests::decode_place_counters(&mut ck_sim::Reader::new(&bytes))
            .unwrap();
    assert_eq!(loaded.current.ruin_removed_milli["sea_salt"], 3_000);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness retains the away hand, estate and saved-slot transition together."
)]
fn ck499_expired_ruin_waits_for_away_hands_then_reindexes_and_records_pantry() {
    use crate::{Hands, Job, JobKind};
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    let ruin = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let survivor = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, survivor, 0, 1);
    let oats = crate::fixtures::good(&rules, "oats");
    place.buildings[survivor].stock[oats] = 1;
    place.buildings[ruin].units = 0;
    place.buildings[ruin].condition.ruins_only = true;
    place.buildings[ruin]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let hands = |building| Hands {
        pop: 0,
        count: 1,
        by_building: vec![(building, 1)],
        rows: Vec::new(),
        started: 0,
        done: 24,
        paid: Vec::new(),
    };
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: Vec::new(),
        need_animals: Vec::new(),
        stock: Vec::new(),
        animals: Vec::new(),
        fleece: std::collections::BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: Some(hands(0)),
        given_up: None,
    });
    let mut book = crate::contracts::ContractBook::default();
    book.estates.insert(
        42,
        crate::contracts::EstateHold {
            pop: 42,
            place: place.id.clone(),
            owner_shares: std::collections::BTreeMap::from([(0, 500), (1, 500)]),
            buildings: std::collections::BTreeMap::from([(
                1,
                std::collections::BTreeMap::from([(
                    crate::contracts::Resource::Good(u32::try_from(oats).unwrap()),
                    1,
                )]),
            )]),
            ..Default::default()
        },
    );
    let date = ck_sim::Date {
        year: 773,
        month: 4,
        day: 1,
        hour: 0,
    };
    let prices = place.prices_milli.clone();
    remove_expired_ruins(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert_eq!(place.buildings.len(), 2);
    assert!(place.counters.current.ruin_removed_milli.is_empty());
    place.trade.jobs[0].hands = Some(hands(1));
    remove_expired_ruins(
        &rules,
        &mut place,
        &mut book,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        1,
    )
    .unwrap();
    assert_eq!(place.buildings.len(), 1);
    assert_eq!(place.pops[0].employment.len(), 1);
    assert_eq!(
        place.trade.jobs[0].hands.as_ref().unwrap().by_building,
        [(0, 1)]
    );
    assert_eq!(place.counters.current.ruin_removed_milli["hardwood"], 300);
    let mut bytes = Vec::new();
    ck_economy::internal::hiring_tests::encode_place_counters(&place.counters, &mut bytes).unwrap();
    let loaded =
        ck_economy::internal::hiring_tests::decode_place_counters(&mut ck_sim::Reader::new(&bytes))
            .unwrap();
    assert_eq!(loaded.current.ruin_removed_milli["hardwood"], 300);
    assert_eq!(
        book.estates[&42].owner_shares,
        std::collections::BTreeMap::from([(0, 500)])
    );
    assert_eq!(
        book.estates[&42].buildings[&0]
            [&crate::contracts::Resource::Good(u32::try_from(oats).unwrap())],
        1
    );
}
