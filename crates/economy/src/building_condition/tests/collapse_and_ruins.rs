//! Collapse geometry, ruin expiry, and retained owners and stock.

use super::*;
use crate::structural_month::remove_expired_ruins;

#[test]
fn ck499_ruins_only_farm_keeps_snapshotted_owners_after_workers_leave() {
    use ck_sim::{Canonical, Reader};
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm].units = 1;
    place.buildings[farm].condition.value = 0;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let owners = crate::resolve_owner_shares(&mut place, farm).unwrap();
    assert_eq!(owners, [500, 500]);
    let mut staged = prepare_collapse_geometry(&rules, &place.buildings[farm], 768, 4)
        .unwrap()
        .unwrap()
        .building;
    staged.condition.snapshot_ruin_owners(&owners).unwrap();
    let mut bytes = Vec::new();
    staged.condition.encode(&mut bytes).unwrap();
    staged.condition = StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap();
    staged.employment = vec![crate::Employment::default(); 2];
    place.buildings[farm] = staged;
    for pop in &mut place.pops {
        pop.employment[farm] = crate::Employment::default();
    }
    assert_eq!(
        crate::resolve_owner_shares(&mut place, farm).unwrap(),
        [500, 500]
    );
    assert!(place.buildings[farm].condition.ruins_only);
}

#[test]
fn ck499_staged_collapse_removes_free_units_then_newest_records() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 4);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let field = definition
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let herd = definition
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels[field] = 1;
    building.method_levels[herd] = 3;
    building.units = 10;
    building.condition.value = 0;
    crate::tests::sync_levels(&rules, building);
    let old = building.clone();
    let staged = prepare_collapse_geometry(&rules, building, 768, 4)
        .unwrap()
        .unwrap();
    assert_eq!(staged.plan.removed_records, vec![3, 2, 1]);
    assert_eq!((staged.plan.lost_units, staged.building.units), (5, 5));
    assert_eq!(staged.building.level_records.len(), 1);
    assert_eq!(staged.building.level_records[0].method as usize, field);
    assert_eq!(staged.building.condition.ruins[0].units, 5);
    assert_eq!(staged.building.stock, old.stock);
    assert_eq!(*building, old);
}

#[test]
fn ck499_partial_collapse_keeps_one_unit_and_its_upkeep_across_reload() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let field = definition
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let herd = definition
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    place.buildings[farm].units = 6;
    place.buildings[farm].method_levels[field] = 1;
    place.buildings[farm].method_levels[herd] = 1;
    place.buildings[farm].condition.value = 0;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let transition = prepare_collapse_geometry(&rules, &place.buildings[farm], 768, 4)
        .unwrap()
        .unwrap();
    assert_eq!(transition.building.units, 1);
    assert!(transition.building.level_records.is_empty());
    assert!(!transition.building.condition.ruins_only);
    place.buildings[farm] = transition.building;
    let state = crate::fixtures::world(vec![place]);
    let loaded = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let building = &loaded.places[0].buildings[farm];
    assert_eq!(standing_units(definition, building).unwrap(), 1);
    let cost = rules.building_cost(&building.kind, building.form).unwrap();
    let full = cost.monthly_upkeep(building.form.key(), 5).unwrap();
    let partial = cost.monthly_upkeep(building.form.key(), 1).unwrap();
    for (class, amount) in full {
        assert_eq!(partial[&class], amount / ExactRatio::from(5));
    }
}

#[test]
fn ck499_staged_storehouse_collapse_uses_group_tie_order_and_keeps_stock() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let store = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 2);
    let oats = crate::fixtures::good(&rules, "oats");
    place.buildings[store].method_levels = vec![1, 1, 0];
    place.buildings[store].stock[oats] = 17;
    place.buildings[store].condition.value = 0;
    let staged = prepare_collapse_geometry(&rules, &place.buildings[store], 768, 4)
        .unwrap()
        .unwrap();
    assert_eq!(staged.building.method_levels, vec![0, 1, 0]);
    assert_eq!(staged.building.levels, 1);
    assert_eq!(staged.building.stock[oats], 17);
    assert_eq!(place.buildings[store].method_levels, vec![1, 1, 0]);
}

#[test]
fn ck499_staged_barn_collapse_updates_its_single_level_count() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let barn = crate::swap_tests::add_building(&rules, &mut place, "barn", 2);
    // No-method buildings use the saved one-element level count.
    place.buildings[barn].method_levels = vec![2];
    place.buildings[barn].condition.value = 0;
    let staged = prepare_collapse_geometry(&rules, &place.buildings[barn], 768, 4)
        .unwrap()
        .unwrap();
    assert_eq!(staged.building.levels, 1);
    assert_eq!(staged.building.method_levels, [1]);
    assert_eq!(staged.plan.remaining_units, 5);
    assert_eq!(place.buildings[barn].levels, 2);
}

#[test]
fn ck499_saved_ruins_decay_on_the_sixtieth_month_only() {
    use ck_sim::{Canonical, Reader};
    let mut condition = StructuralCondition {
        ruins: vec![
            Ruin {
                form: crate::BuildingForm::Timber,
                units: 3,
                year: 768,
                month: 3,
            },
            Ruin {
                form: crate::BuildingForm::Masonry,
                units: 5,
                year: 768,
                month: 3,
            },
        ],
        ..StructuralCondition::default()
    };
    decay_ruins(&mut condition.ruins, 773, 2).unwrap();
    assert_eq!(condition.ruins.len(), 2);
    let mut bytes = Vec::new();
    condition.encode(&mut bytes).unwrap();
    condition = StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap();
    decay_ruins(&mut condition.ruins, 773, 3).unwrap();
    assert_eq!(condition.ruins.len(), 1);
    assert_eq!(condition.ruins[0].form, crate::BuildingForm::Masonry);
    let before = condition.ruins.clone();
    assert!(decay_ruins(&mut condition.ruins, 767, 12).is_err());
    assert_eq!(condition.ruins, before);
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
    building.storehouse_accounts = Some(crate::empty_storehouse_accounts(&rules, 1));
    building.fee_pending[salt] = 3;
    building
        .recipe_state
        .fee_spoilage
        .set(u32::try_from(salt).unwrap(), 200_000);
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
    crate::encode_place_counters(&place.counters, &mut bytes).unwrap();
    let loaded = crate::decode_place_counters(&mut ck_sim::Reader::new(&bytes)).unwrap();
    assert_eq!(loaded.current.ruin_removed_milli["sea_salt"], 3_000);
}

#[test]
fn ck499_ruin_guard_detects_an_away_build_hand_until_the_job_ends() {
    use crate::trade_data::{Hands, Job, JobKind, PlaceTrade};
    let mut trade = PlaceTrade::default();
    trade.jobs.push(Job {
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
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(3, 1)],
            rows: Vec::new(),
            started: 0,
            done: 24,
            paid: Vec::new(),
        }),
        given_up: None,
    });
    assert!(ruin_has_away_reference(&trade, 3));
    assert!(!ruin_has_away_reference(&trade, 2));
    trade.jobs.clear();
    assert!(!ruin_has_away_reference(&trade, 3));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness retains the away hand, estate and saved-slot transition together."
)]
fn ck499_expired_ruin_waits_for_away_hands_then_reindexes_and_records_pantry() {
    use crate::trade_data::{Hands, Job, JobKind};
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
    crate::encode_place_counters(&place.counters, &mut bytes).unwrap();
    let loaded = crate::decode_place_counters(&mut ck_sim::Reader::new(&bytes)).unwrap();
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

#[test]
fn ck499_ruins_decay_only_for_perishable_forms_at_sixty_months() {
    use crate::BuildingForm::{Drystone, Masonry, Timber, WattleClay};
    for form in [WattleClay, Timber] {
        assert!(!ruin_expired(form, 59));
        assert!(ruin_expired(form, 60));
    }
    for form in [Drystone, Masonry] {
        assert!(!ruin_expired(form, 60));
        assert!(!ruin_expired(form, u32::MAX));
    }
}

#[test]
fn ck499_collapse_uses_free_units_then_newest_whole_records() {
    let plan = plan_collapse(10, &[(1, 5), (2, 1), (3, 1), (4, 1)])
        .unwrap()
        .unwrap();
    assert_eq!(plan.lost_units, 5);
    assert_eq!(plan.remaining_units, 5);
    assert_eq!(plan.removed_records, vec![4, 3, 2]);
    assert_eq!(plan.free_units, 0);

    let plan = plan_collapse(6, &[(1, 5), (2, 1)]).unwrap().unwrap();
    assert_eq!(plan.removed_records, vec![2, 1]);
    assert_eq!((plan.remaining_units, plan.free_units), (1, 1));
    let last = plan_collapse(1, &[]).unwrap().unwrap();
    assert_eq!((last.lost_units, last.remaining_units), (1, 0));
    assert_eq!(plan_collapse(0, &[]), Ok(None));
}

#[test]
fn ck499_collapse_rejects_invalid_or_overfull_records() {
    assert!(plan_collapse(5, &[(1, 0)]).is_err());
    assert!(plan_collapse(5, &[(1, 1), (1, 1)]).is_err());
    assert!(plan_collapse(5, &[(1, 5), (2, 1)]).is_err());
    assert!(plan_collapse(u32::MAX, &[(1, u32::MAX), (2, 1)]).is_err());
}
