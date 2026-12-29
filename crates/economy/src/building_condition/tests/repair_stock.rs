//! Repair backing, stock commitments, and estate locks.

use super::*;

#[test]
fn ck499_commits_building_repair_from_real_stock_and_releases_the_rest() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[good] = 3;
    let key = u32::try_from(good).unwrap();
    building.recipe_state.stock_spoilage.set(key, 900_000);
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 250);
    building.recipe_state.pantry_spoilage.set(key, 125_000_000);
    building.condition.value = 60_000;
    building
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            RepairReserveLot::new(1500, 250, 3).unwrap(),
        );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: q(3600, 1),
            work_days: q(12, 1),
            attended: q(4, 1),
            needs: std::collections::BTreeMap::from([(u32::try_from(good).unwrap(), q(3, 2))]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let opened = commit_repair_building(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
        farm,
    )
    .unwrap();
    let building = &place.buildings[farm];
    assert_eq!(opened[good], 1);
    assert_eq!(building.stock[good], 2);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 750);
    assert_eq!(building.recipe_state.stock_spoilage.get(key), 600_000);
    assert_eq!(building.recipe_state.pantry_spoilage.get(key), 255_000_000);
    assert_eq!(building.condition.value, 61_200);
    assert!(building.condition.repair_reserve.is_empty());
    assert!(
        building
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .plan
            .is_none()
    );
}

#[test]
fn ck499_repair_intent_and_attended_work_survive_reload() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let state = StructuralCondition {
        repair_intent: Some(RepairIntent {
            target: 120_000,
            remaining_materials: std::collections::BTreeMap::new(),
            plan: Some(RepairPlan {
                progress: q(3600, 1),
                work_days: q(69, 5),
                attended: q(23, 5),
                needs: std::collections::BTreeMap::from([(7, q(19, 13))]),
                source_order: vec![RepairSource::Building],
            }),
        }),
        ..StructuralCondition::default()
    };
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    assert_eq!(
        StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap(),
        state
    );
    let mut invalid = state;
    invalid
        .repair_intent
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .attended = q(14, 1);
    assert!(invalid.encode(&mut Vec::new()).is_err());
}

#[test]
fn ck499_mixed_repair_commits_tools_and_straw_from_real_stock() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let rules = crate::fixtures::rules();
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let straw = crate::fixtures::good(&rules, "straw");
    let key = |index| u32::try_from(index).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    for index in [iron, stone, wood] {
        building.stock[index] = 1;
    }
    building.stock[straw] = 9;
    building.condition.value = 60_000;
    building.condition.repair_reserve.insert(
        RepairSource::Building,
        std::collections::BTreeMap::from([
            (key(iron), RepairReserveLot::new(115, 0, 1).unwrap()),
            (key(stone), RepairReserveLot::new(23, 0, 1).unwrap()),
            (key(wood), RepairReserveLot::new(23, 0, 1).unwrap()),
            (key(straw), RepairReserveLot::new(8520, 0, 9).unwrap()),
        ]),
    );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(q(3600, 1)),
            work_days: RepairAmount(q(69, 5)),
            attended: RepairAmount(q(207, 20)),
            needs: std::collections::BTreeMap::from([
                (key(iron), RepairAmount(q(115, 1000))),
                (key(stone), RepairAmount(q(23, 1000))),
                (key(wood), RepairAmount(q(23, 1000))),
                (key(straw), RepairAmount(q(213, 25))),
            ]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let saved = crate::fixtures::world(vec![place]);
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let opened =
        commit_repair_building(&rules, &mut loaded.places[0], &loaded.contracts, farm).unwrap();
    assert_eq!(
        (opened[iron], opened[stone], opened[wood], opened[straw]),
        (1, 1, 1, 7)
    );
    let building = &loaded.places[0].buildings[farm];
    assert_eq!(building.condition.value, 62_700);
    assert_eq!(building.recipe_state.pantry_milli["iron_tools"], 913);
    assert_eq!(building.recipe_state.pantry_milli["stone"], 982);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 982);
    assert_eq!(building.recipe_state.pantry_milli["straw"], 610);
    assert_eq!(building.stock[straw], 2);
}

#[test]
fn ck499_repair_commitment_opens_only_needed_earmarked_stock() {
    let lot = RepairReserveLot::new(1750, 250, 3).unwrap();
    assert_eq!(lot.earmarked_units, 2);
    assert_eq!(
        lot.committed_balances(800, 250, 3).unwrap(),
        RepairDebit {
            pantry_milli: 450,
            whole_units: 2,
            opened_units: 1,
        }
    );
    assert_eq!(
        lot.committed_balances(100, 250, 3).unwrap(),
        RepairDebit {
            pantry_milli: 150,
            whole_units: 3,
            opened_units: 0,
        }
    );
    assert!(lot.committed_balances(1751, 250, 3).is_err());
    assert!(lot.committed_balances(800, 249, 3).is_err());
}

#[test]
fn ck499_repair_sources_read_live_stock_and_other_reservations() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 90;
    place.pops[1].id = 12;
    let good = crate::fixtures::good(&rules, "oats");
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let other = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, other, 1, 1);
    place.buildings[farm].stock[good] = 4;
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("oats".into(), 300);
    let mut whole = vec![0; rules.goods.len()];
    let mut pantry = whole.clone();
    whole[good] = 1;
    pantry[good] = 100;
    let book = crate::contracts::ContractBook::default();
    let sources =
        eligible_repair_sources(&rules, &mut place, &book, farm, &whole, &pantry).unwrap();
    assert_eq!(sources[0].0, RepairSource::Building);
    assert_eq!(sources[0].1[&(u32::try_from(good).unwrap())], (200, 3));
}

#[test]
fn ck499_live_inventory_plan_reserves_then_commits_without_early_open() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let r = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let good = crate::fixtures::good(&rules, "oats");
    place.buildings[farm].stock[good] = 1;
    place.buildings[farm].condition.value = 60_000;
    place.buildings[farm].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: None,
    });
    let progress = RepairProgress {
        iron: r(300, 1),
        pairs: r(300, 1),
        work_days: r(6, 1),
    };
    let needs = std::collections::BTreeMap::from([(u32::try_from(good).unwrap(), r(3, 2))]);
    let empty = vec![0; rules.goods.len()];
    let book = crate::contracts::ContractBook::default();
    assert!(
        plan_repair_from_selected_goods(
            &rules, &mut place, &book, farm, progress, needs, &empty, &empty
        )
        .unwrap()
    );
    assert_eq!(place.buildings[farm].stock[good], 1);
    let plan = place.buildings[farm]
        .condition
        .repair_intent
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap();
    assert_eq!(plan.progress.0, r(400, 1));
    plan.attended.0 = plan.work_days.0.clone();
    let opened = commit_repair_building(&rules, &mut place, &book, farm).unwrap();
    assert_eq!(opened[good], 1);
    assert_eq!(place.buildings[farm].stock[good], 0);
    assert_eq!(place.buildings[farm].condition.value, 60_400);
    assert!(place.buildings[farm].condition.repair_reserve.is_empty());
}

#[test]
fn ck499_install_plan_clips_shared_good_and_reserves_it_atomically() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let r = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let mut condition = StructuralCondition {
        value: 60_000,
        repair_intent: Some(RepairIntent {
            target: 120_000,
            remaining_materials: std::collections::BTreeMap::new(),
            plan: None,
        }),
        ..StructuralCondition::default()
    };
    let progress = RepairProgress {
        iron: r(300, 1),
        pairs: r(300, 1),
        work_days: r(6, 1),
    };
    let needs = std::collections::BTreeMap::from([(7, r(3, 2))]);
    let sources = [(
        RepairSource::Building,
        std::collections::BTreeMap::from([(7, (0, 1))]),
    )];
    assert!(
        install_repair_plan(&mut condition, progress.clone(), needs.clone(), &sources).unwrap()
    );
    let plan = condition
        .repair_intent
        .as_ref()
        .unwrap()
        .plan
        .as_ref()
        .unwrap();
    assert_eq!(plan.progress.0, r(400, 1));
    assert_eq!(plan.work_days.0, r(4, 1));
    assert_eq!(
        condition.repair_reserve[&RepairSource::Building][&7].earmarked_units,
        1
    );
    let before = condition.clone();
    assert!(install_repair_plan(&mut condition, progress, needs, &sources).is_err());
    assert_eq!(condition, before);
}

#[test]
fn ck499_mixed_repair_and_its_wood_are_exact() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let work = q(460, 120_000);
    let mixed = repair_progress(&work, &q(115, 1000), true, &q(120_000, 1)).unwrap();
    assert_eq!(
        (mixed.iron, mixed.pairs, mixed.work_days),
        (q(3000, 1), q(600, 1), q(138, 10))
    );
    let mut pair = repair_progress(&work, &q(0, 1), true, &q(120_000, 1)).unwrap();
    assert_eq!(pair.pairs, q(1200, 1));
    // The walls take 0.6 of wood and the sticks to work with none (CK-778).
    let mut needs = std::collections::BTreeMap::from([(7, q(6, 10))]);
    let available = std::collections::BTreeMap::from([(7, q(3, 10))]);
    let scale = clip_repair_to_stock(&mut pair, &mut needs, &available).unwrap();
    assert_eq!(scale, q(1, 2));
    assert_eq!(pair.pairs, q(600, 1));
    assert_eq!(needs[&7], q(3, 10));
    assert_eq!(repair_reserve_milli(&q(1, 200_000)).unwrap(), 1);
    assert_eq!(repair_reserve_milli(&q(71, 230_000)).unwrap(), 1);
    let last = repair_progress(&work, &q(1, 1), true, &q(3, 23)).unwrap();
    assert_eq!(last.iron, q(3, 23));
    assert_eq!(last.pairs, q(0, 1));
    // Ground without a stone and a stick leaves the work to the iron.
    let bare = repair_progress(&work, &q(115, 1000), false, &q(120_000, 1)).unwrap();
    assert_eq!((bare.iron, bare.pairs), (q(3000, 1), q(0, 1)));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows death, reload, contract settlement and repair commitment."
)]
fn ck499_fractional_repair_backing_survives_estate_collection_and_reload() {
    use crate::contracts::{Contract, Direction, OrderedBundle, Period, Resource, Schedule};
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::rules();
    let straw = crate::fixtures::good(&rules, "straw");
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let good = u32::try_from(straw).unwrap();
    let iron_good = u32::try_from(iron).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let method = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.pops[0].workers = 1;
    place.pops[1].workers = 10;
    for pop in &mut place.pops {
        pop.dependents = 0;
    }
    place.pops[0].stock[iron] = 2;
    place.pops[1].stock[iron] = 0;
    crate::tests::prepare_test_people(&mut place);
    let building = &mut place.buildings[farm];
    building.stock[straw] = 4;
    building.condition.value = 60_000;
    building.condition.repair_reserve.insert(
        RepairSource::Building,
        std::collections::BTreeMap::from([(good, RepairReserveLot::new(3400, 0, 4).unwrap())]),
    );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(R::from(3400)),
            work_days: RepairAmount(R::ONE),
            attended: RepairAmount(R::ONE),
            needs: std::collections::BTreeMap::from([(good, RepairAmount(R::from_signed(17, 5)))]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let mut book = crate::contracts::ContractBook::default();
    let start = ck_sim::Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 99],
        start: 0,
        number: 0,
        schedule: Schedule::new(start, Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([
                (Resource::Good(good), 2),
                (Resource::Good(iron_good), 2),
            ])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    let whole_before = crate::total_stored_goods(&rules, &place).unwrap();
    crate::place_deaths::remove_with_estates(
        &rules,
        &mut place,
        0,
        &crate::population::Population::default(),
        crate::population::Sex::Man,
        crate::population::Stage::Adult,
        None,
        &mut book,
    )
    .unwrap();
    assert_eq!(
        crate::total_stored_goods(&rules, &place).unwrap(),
        whole_before
    );
    assert_eq!(place.pops[0].stock[iron], 2);
    assert_eq!(book.estates[&42].personal[&iron_good], 2);
    let lot = &place.buildings[farm].condition.repair_reserve[&RepairSource::Building][&good];
    assert_eq!((lot.reserved_milli, lot.earmarked_units), (2000, 2));
    assert_eq!(
        book.estates[&42].buildings[&u32::try_from(farm).unwrap()][&Resource::Good(good)],
        2
    );
    let mut saved = crate::fixtures::world(vec![place]);
    saved.contracts = book;
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].pops[0].stock[iron], 2);
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    crate::contracts::run_noon_stage(
        &rules,
        &mut loaded,
        ck_sim::Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(loaded.places[0].buildings[farm].stock[straw], 2);
    assert_eq!(loaded.places[0].pops[1].stock[iron], 2);
    assert!(loaded.contracts.records.is_empty());
    let opened =
        commit_repair_building(&rules, &mut loaded.places[0], &loaded.contracts, farm).unwrap();
    assert_eq!(opened[straw], 2);
    assert_eq!(loaded.places[0].buildings[farm].stock[straw], 0);
    assert_eq!(loaded.places[0].buildings[farm].condition.value, 62_000);
}

#[test]
fn ck499_estate_locks_displace_whole_repair_backing_not_pantry() {
    let mut lot = RepairReserveLot::new(3400, 0, 4).unwrap();
    assert_eq!((lot.pantry_milli, lot.earmarked_units), (0, 4));
    lot.lock(4, 2).unwrap();
    assert_eq!((lot.reserved_milli, lot.earmarked_units), (2000, 2));
    let mut open = RepairReserveLot::new(3400, 600, 4).unwrap();
    assert_eq!((open.pantry_milli, open.earmarked_units), (600, 3));
    open.lock(4, 2).unwrap();
    assert_eq!(
        (open.pantry_milli, open.earmarked_units, open.reserved_milli),
        (600, 2, 2600)
    );
    assert!(RepairReserveLot::new(4001, 0, 4).is_err());
    assert!(open.lock(1, 1).is_err());
}

#[test]
fn ck499_estate_lock_takes_earmarked_old_before_unearmarked_make() {
    use crate::contracts::{ContractBook, Resource};
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let straw = crate::fixtures::good(&rules, "straw");
    let good = u32::try_from(straw).unwrap();
    place.buildings[farm].stock[straw] = 4;
    place.buildings[farm].monthly_make.insert(good, 2);
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(good, RepairReserveLot::new(2000, 0, 2).unwrap());
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    let hold = &book.estates[&42];
    assert_eq!(
        hold.buildings[&u32::try_from(farm).unwrap()][&Resource::Good(good)],
        2
    );
    assert!(
        !hold
            .building_made
            .contains_key(&u32::try_from(farm).unwrap())
    );
    apply_estate_capture(&mut place, &book, 42).unwrap();
    let lot = &place.buildings[farm].condition.repair_reserve[&RepairSource::Building][&good];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (0, 0));
}
