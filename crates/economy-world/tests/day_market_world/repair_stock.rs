//! Goods set aside for repairs, when an estate that holds them is settled.

use ck_economy::building_condition::{
    RepairAmount, RepairIntent, RepairPlan, RepairReserveLot, RepairSource,
};
use ck_economy_herds_upkeep::internal::contract_tests::commit_repair_building;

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
    let farm = crate::fixtures::add_building(&rules, &mut place, "farm", 1);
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
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    crate::fixtures::own(&mut place, farm, 0, 1);
    crate::fixtures::own(&mut place, farm, 1, 1);
    place.pops[0].workers = 1;
    place.pops[1].workers = 10;
    for pop in &mut place.pops {
        pop.dependents = 0;
    }
    place.pops[0].stock[iron] = 2;
    place.pops[1].stock[iron] = 0;
    crate::fixtures::prepare_test_people(&mut place);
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
    let whole_before = ck_economy::internal::total_stored_goods(&rules, &place).unwrap();
    ck_economy_hiring::place_deaths::remove_with_estates(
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
        ck_economy::internal::total_stored_goods(&rules, &place).unwrap(),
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
