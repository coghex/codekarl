//! Recipe inputs, named stock debits, and protected reserves.

use super::*;

#[test]
fn ck519_processing_skip_reads_saved_stock_and_pantry() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    // Milk that spoils waits for the evening (CK-792). Here it keeps, so that noon churns it.
    let fresh = rules.clone();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    rules.goods[milk].spoil_ppm = 0;
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[method].push((0, crate::fractions::Fraction::integer(1)));
    assert!(!has_process_input(
        &rules,
        definition,
        &place.buildings[farm],
        &work
    ));
    place.buildings[farm].stock[milk] = 1;
    assert!(has_process_input(
        &rules,
        definition,
        &place.buildings[farm],
        &work
    ));
    let farm_kind = fresh.buildings.iter().find(|kind| kind.id == "farm");
    assert!(!has_process_input(
        &fresh,
        farm_kind.unwrap(),
        &place.buildings[farm],
        &work
    ));
    let state = crate::fixtures::world(vec![place]);
    let restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert!(has_process_input(
        &rules,
        definition,
        &restored.places[0].buildings[farm],
        &work
    ));
    let mut pantry = restored.places[0].buildings[farm].clone();
    pantry.stock[milk] = 0;
    pantry
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 1);
    assert!(has_process_input(&rules, definition, &pantry, &work));
}

#[test]
fn ck519_consumption_records_named_stock_entries_per_place() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let oats = crate::fixtures::good(&rules, "oats");
    place.pops[0].stock[oats] = 30;
    crate::tests::prepare_test_people(&mut place);
    let mut other = place.clone();
    other.id = "other".into();
    other.pops[0].stock[oats] = 0;
    let prices = vec![place.prices_milli.clone(), other.prices_milli.clone()];
    let mut state = crate::fixtures::world(vec![place, other]);
    let mut segments = Vec::new();
    crate::run_daily_consumption_at_prices(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        Some(&mut segments),
    )
    .unwrap();
    assert_eq!(segments.len(), 2);
    assert!(segments[0].reconciles());
    assert!(segments[0].left["goods opened"][oats] > 0);
    assert!(segments[1].reconciles());
    assert_eq!(segments[1].left["goods opened"][oats], 0);
}

#[test]
fn ck519_noon_cheaper_fuel_does_not_replace_the_reserved_member() {
    let mut rules = crate::fixtures::shipped();
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[kind].methods[method]
        .annual_output
        .insert("oats".into(), 310);
    rules.buildings[kind].methods[method].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Class("fuel".into()),
        input_units: 1000,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("oats".into(), 1000)]),
        season: None,
    }];
    let definition = &rules.buildings[kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let wood = crate::fixtures::good(&rules, "hardwood");
    let peat = crate::fixtures::good(&rules, "peat");
    building.stock[wood] = 1;
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[wood] = 1000;
    prices[peat] = 1_000_000;
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        3,
        &today,
    )
    .unwrap();
    assert_eq!(morning[farm].recipes.reservation.stock[wood], 1);
    place.buildings[farm].stock[peat] = 1;
    prices[peat] = 1;
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    morning[farm]
        .process_reserved(&rules, &mut place, farm, &prices, 3, &[1000], &rates)
        .unwrap();
    assert_eq!(place.buildings[farm].stock[wood], 0);
    assert_eq!(place.buildings[farm].stock[peat], 1);
}

#[test]
fn ck499_recipe_reservation_cannot_use_repair_backing() {
    let rules = crate::fixtures::rules();
    let good = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[good] = 4;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 600);
    building
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(good).unwrap(),
            crate::building_condition::RepairReserveLot::new(3400, 600, 4).unwrap(),
        );
    let holds = crate::contracts::PlaceEstateLocks::snapshot(
        &place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let locks = (0..rules.goods.len())
        .map(|i| {
            holds
                .building_good_split(farm, u32::try_from(i).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    let view = holds.supply_view(&place, &rules).unwrap();
    assert_eq!(view.buildings[farm].stock[good], 1);
    assert!(view.buildings[farm].condition.repair_reserve.is_empty());
    assert!(
        !view.buildings[farm]
            .recipe_state
            .pantry_milli
            .contains_key("hardwood")
    );
    let mut debit = vec![0; rules.goods.len()];
    debit[good] = 1000;
    let reservation = reserve_inputs(&rules, &place.buildings[farm], &locks, &debit).unwrap();
    assert_eq!(
        (reservation.pantry_milli[good], reservation.stock[good]),
        (0, 1)
    );
    debit[good] = 1001;
    assert!(reserve_inputs(&rules, &place.buildings[farm], &locks, &debit).is_err());
}

#[test]
fn ck519_recipe_reservation_uses_pantry_then_unlocked_whole_stock() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 3;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let mut locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    locks[wood].old = 1;
    let mut debit = vec![0; rules.goods.len()];
    debit[wood] = 1_801;
    let reservation = reserve_inputs(&rules, building, &locks, &debit).unwrap();
    assert_eq!(
        (reservation.pantry_milli[wood], reservation.stock[wood]),
        (300, 2)
    );
    debit[wood] = 2_301;
    assert!(reserve_inputs(&rules, building, &locks, &debit).is_err());
    assert_eq!(building.stock[wood], 3);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 300);
}

#[test]
fn ck499_processing_rejects_invalid_exact_tools_before_consuming() {
    use crate::fractions::Fraction;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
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
    place.buildings[farm].units = 5;
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut plans = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let before = place.clone();
    assert!(
        plans[farm]
            .process_reserved_with_exact_tools(
                &rules,
                &mut place,
                farm,
                &prices,
                4,
                &[800],
                &[Fraction::ratio(1, 4)],
                &rates
            )
            .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn ck499_processing_multiplies_exact_tools_with_other_shortages() {
    use crate::fractions::Fraction;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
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
    place.buildings[farm].units = 5;
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let zeros = vec![0; rules.goods.len()];
    let holds = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let nominal = BTreeMap::from([(
        0,
        BTreeMap::from([("straw".into(), Fraction::integer(100_100))]),
    )]);
    let ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let result = finish_recipe_output(
        &rules,
        &mut place,
        farm,
        &prices,
        &[800],
        Some(&[Fraction::ratio(3, 4)]),
        &rates,
        &holds,
        &zeros,
        &zeros,
        &nominal,
        &BTreeMap::new(),
        &[],
        &zeros,
        &crate::workers_part::Theirs::default(),
        crate::fixtures::noon(768, 3, 1),
        ledger,
    )
    .unwrap();
    let straw = crate::fixtures::good(&rules, "straw");
    assert_eq!(result.produced[straw], 60);
}

#[test]
fn ck519_processing_opens_the_reserved_old_and_make_after_receipts() {
    let rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let id = u32::try_from(wood).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 3;
    building.monthly_make.insert(id, 1);
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 300);
    let mut estate = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    estate[wood].old = 1;
    let mut debit = vec![0; rules.goods.len()];
    debit[wood] = 1801;
    let reservation = reserve_inputs(&rules, building, &estate, &debit).unwrap();
    let mut splits = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    splits[wood] = daily_production::split_hold(3, 1, 1, 0, 2).unwrap();
    building.stock[wood] += 1; // An old receipt, after the reservation.
    building.recipe_state.stock_spoilage.set(id, 1_200_000);
    building.recipe_state.pantry_spoilage.set(id, 150_000_000);
    let mut invalid = debit.clone();
    invalid[wood] += 1000;
    let before = building.clone();
    assert!(
        consume_reserved_inputs(&rules, building, &reservation, &splits, &estate, &invalid)
            .is_err()
    );
    assert_eq!(*building, before);
    consume_reserved_inputs(&rules, building, &reservation, &splits, &estate, &debit).unwrap();
    assert_eq!(building.stock[wood], 2);
    assert!(!building.monthly_make.contains_key(&id));
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 499);
    assert_eq!(building.recipe_state.stock_spoilage.get(id), 600_000);
    assert_eq!(building.recipe_state.pantry_spoilage.get(id), 162_717_392);
}
