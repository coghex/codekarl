//! Tests for daily slaughter allocation, carcass carry, and herd milk accrual.

use super::*;

#[test]
fn ck519_daily_slaughter_commits_once_and_finishes_on_day_five() {
    let rules = crate::fixtures::shipped();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[cattle_good] = 1;
    prices[beef] = 1000;
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    let mut limits = vec![None; rules.herd_species.len()];
    limits[cattle] = Some(50);
    let line = crate::herd_standard_level(&rules, 50);
    building.herds[cattle] = line + 1;
    building.recipe_state.culture = Some("connachta".into());
    let locks = crate::contracts::PlaceEstateLocks::default();
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[method].push((7, Fraction::ratio(2, 5)));
    let first = slaughter_pass(
        &rules, definition, building, farm, &mut work, &limits, &locks, &prices, 4,
    )
    .unwrap();
    assert_eq!(first.heads[cattle], 1);
    assert_eq!(first.nominal[&7]["beef"], Fraction::integer(44_000));
    assert_eq!(building.herds[cattle], line);
    assert_eq!(
        building.recipe_state.work_in_hand["butchering"].work_milli,
        1600
    );
    for day in 2..=5 {
        work[method][0].1 = Fraction::ratio(2, 5);
        let pass = slaughter_pass(
            &rules, definition, building, farm, &mut work, &limits, &locks, &prices, 4,
        )
        .unwrap();
        assert_eq!(pass.heads[cattle], 0, "day {day}");
        assert_eq!(pass.nominal[&7]["beef"], Fraction::integer(44_000));
        assert_eq!(
            building.herds[cattle], line,
            "the committed head is unavailable for sale"
        );
    }
    assert!(
        !building
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
    assert_eq!(building.herds[cattle], line);
    work[method][0].1 = Fraction::ratio(2, 5);
    let no_head = slaughter_pass(
        &rules, definition, building, farm, &mut work, &limits, &locks, &prices, 4,
    )
    .unwrap();
    assert_eq!(no_head.heads[cattle], 0);
    assert!(no_head.nominal.is_empty());
    assert!(building.recipe_state.work_in_hand.is_empty());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both ranked herd cases and the reload share one authored mixed method."
)]
fn ck519_shared_morning_ranks_slaughter_milk_and_stock_work() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let butcher = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let milker = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let butter = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let slaughter = rules.buildings[kind].methods[butcher]
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(id) if id == "cattle"))
        .unwrap()
        .clone();
    let milk = rules.buildings[kind].methods[milker]
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Milk(id) if id == "cattle"))
        .unwrap()
        .clone();
    let mut stock = rules.buildings[kind].methods[butter].recipes[0].clone();
    stock.input = crate::RecipeInput::Good("oats".into());
    stock.input_units = 1;
    stock.input_denominator = 1;
    stock.extra_inputs.clear();
    stock.physical_byproducts.clear();
    stock.work_milli = 200;
    rules.buildings[kind].methods[butcher].recipes = vec![slaughter, milk, stock];
    let definition = &rules.buildings[kind];
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let cow_milk = crate::fixtures::good(&rules, "cow_milk");
    let butter_good = crate::fixtures::good(&rules, "butter");
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[cattle_good] = 1;
    prices[beef] = 1000;
    prices[cow_milk] = 10;
    prices[butter_good] = 1;
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[butcher] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.recipe_state.culture = Some("connachta".into());
    let mut limits = vec![None; rules.herd_species.len()];
    limits[cattle] = Some(50);
    let floor = crate::herd_standard_level(&rules, 50);
    building.herds[cattle] = floor + 1;
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[butcher].push((building.level_records[0].number, Fraction::integer(1)));
    let estate = vec![crate::daily_production::HoldSplit::default(); rules.goods.len()];
    let locks = crate::contracts::PlaceEstateLocks::default();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let allocate = |b: &crate::BuildingState| {
        allocate_shared_morning(
            &rules,
            definition,
            b,
            farm,
            &prices,
            date,
            &estate,
            &locks,
            &limits,
            &work,
            None,
            &CuttingSpeeds::new(),
        )
        .unwrap()
    };
    let starting = building.clone();
    let first = allocate(&starting);
    assert_eq!(first.slaughtered[cattle], 1);
    assert_eq!(
        first.herd_nominal[&work[butcher][0].0]["beef"],
        Fraction::integer(110_000)
    );
    assert!(first.milk_nominal[butcher].is_empty());
    assert_eq!(first.remaining[butcher][0].1, Fraction::integer(0));
    let mut saved = crate::fixtures::world(vec![place.clone()]);
    saved.places[0].buildings[farm] = first.preview.unwrap();
    let saved = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let second = allocate(&saved.places[0].buildings[farm]);
    assert_eq!(second.slaughtered[cattle], 0);
    assert_eq!(
        second.herd_nominal[&work[butcher][0].0]["beef"],
        Fraction::integer(110_000)
    );
    assert!(
        !second
            .preview
            .unwrap()
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
    let mut dairy = starting;
    dairy.herds[cattle] = 10;
    let no_surplus = allocate(&dairy);
    assert_eq!(no_surplus.slaughtered[cattle], 0);
    assert_eq!(no_surplus.remaining[butcher][0].1, Fraction::ratio(1, 5));
    assert_eq!(
        no_surplus.milk_nominal[butcher][&work[butcher][0].0]["cow_milk"],
        Fraction::integer(40_000)
    );
    assert!(no_surplus.stock.recipes.is_empty());
    let mut noon = no_surplus.preview.as_ref().unwrap().clone();
    let oats = crate::fixtures::good(&rules, "oats");
    noon.stock[oats] = 1;
    let remaining = no_surplus
        .remaining
        .iter()
        .map(|levels| {
            levels
                .iter()
                .fold(Fraction::integer(0), |sum, (_, amount)| sum.add(amount))
        })
        .collect::<Vec<_>>();
    let after_purchase =
        plan_morning(&rules, definition, &noon, &prices, 4, &estate, &remaining).unwrap();
    assert_eq!(after_purchase.reservation.stock[oats], 1);
    assert_eq!(after_purchase.remaining_work[butcher], Fraction::integer(0));
    let mut live_place = place.clone();
    live_place.buildings[farm] = dairy.clone();
    let mut morning = crate::daily_stage::BuildingMorning {
        date: crate::fixtures::noon(768, 4, 1),
        recipes: no_surplus.stock,
        level_work: no_surplus.remaining,
        reservation_splits: vec![crate::daily_production::HoldSplit::default(); rules.goods.len()],
        estate: estate.clone(),
        stock_nominal: no_surplus.stock_nominal,
        herd_nominal: no_surplus.herd_nominal,
        milk_nominal: no_surplus.milk_nominal,
        milk_lots: no_surplus.milk_lots,
        herd_preview: no_surplus.preview,
        herds_settled: false,
        slaughtered: no_surplus.slaughtered,
        has_herd: true,
        workshop: None,
        butchers: None,
    };
    let rates = recipe_credit_rates(&rules, definition).unwrap();
    let morning_ledger = morning
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut live_place,
            farm,
            &prices,
            4,
            &[1000],
            &[Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(morning_ledger.produced[cow_milk], 40);
    assert!(
        crate::daily_ledger::production_segment(crate::daily_ledger::Phase::Raw, &morning_ledger)
            .is_some()
    );
    live_place.buildings[farm].stock[oats] = 1;
    let processing = morning
        .process_reserved(&rules, &mut live_place, farm, &prices, 4, &[1000], &rates)
        .unwrap();
    assert_eq!(processing.produced[butter_good], 1);
    assert_eq!(processing.recipe_inputs_opened[oats], 1);
    assert!(
        crate::daily_ledger::production_segment(
            crate::daily_ledger::Phase::Processing,
            &processing
        )
        .is_some()
    );
    let mut locked_herd = dairy;
    locked_herd.herds[cattle] = floor;
    let mut held = crate::contracts::PlaceEstateLocks::default();
    held.set_herd_total(farm, u32::try_from(cattle).unwrap(), floor);
    let mut enough_work = work.clone();
    enough_work[butcher][0].1 = Fraction::integer(100);
    let locked = allocate_shared_morning(
        &rules,
        definition,
        &locked_herd,
        farm,
        &prices,
        date,
        &estate,
        &held,
        &limits,
        &enough_work,
        None,
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(locked.slaughtered[cattle], 0);
    assert_eq!(
        locked.milk_nominal[butcher][&work[butcher][0].0]["cow_milk"],
        Fraction::integer(u128::from(floor) * 4000)
    );
    let mut shadow = place.clone();
    crate::swap_tests::own(&mut shadow, farm, 0, 1);
    shadow.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "connachta".into(),
        components: Vec::new(),
        targets: [Some(Fraction::integer(u128::from(floor + 1))), None],
    });
    shadow.buildings[farm].herds[cattle] = floor + 2;
    let source = shadow.buildings[farm].clone();
    let protected = allocate_shared_morning(
        &rules,
        definition,
        &source,
        farm,
        &prices,
        date,
        &estate,
        &locks,
        &limits,
        &enough_work,
        Some(&mut shadow),
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(
        protected.slaughtered[cattle], 1,
        "the second take must see the first"
    );
    assert_eq!(protected.preview.unwrap().herds[cattle], floor + 1);

    // The live estate keeps its half-share and its locked eleven heads while
    // two routine commitments each recompute the physical status reserve.
    let mut estate_rules = rules.clone();
    estate_rules.herd_standard_pm = 340; // the ordinary line is 17 of 50
    let estate_definition = &estate_rules.buildings[kind];
    let mut estate_place = crate::fixtures::place(&estate_rules, 2);
    estate_place.pops[0].id = 1;
    estate_place.pops[1].id = 2;
    let estate_farm = crate::swap_tests::add_building(&estate_rules, &mut estate_place, "farm", 1);
    crate::swap_tests::own(&mut estate_place, estate_farm, 0, 1);
    crate::swap_tests::own(&mut estate_place, estate_farm, 1, 1);
    let estate_building = &mut estate_place.buildings[estate_farm];
    estate_building.method_levels[butcher] = 1;
    crate::tests::sync_levels(&estate_rules, estate_building);
    estate_building.herds = vec![0; estate_rules.herd_species.len()];
    estate_building.herds[cattle] = 22;
    estate_building.recipe_state.culture = Some("connachta".into());
    estate_place.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "connachta".into(),
        components: Vec::new(),
        targets: [Some(Fraction::integer(10)), None],
    });
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&estate_place, 1).unwrap();
    estate_place.pops[1].workers = 0;
    estate_place.pops[1].dependents = 0;
    let held = crate::contracts::PlaceEstateLocks::snapshot(&estate_place, &book).unwrap();
    let estate_source = estate_place.buildings[estate_farm].clone();
    let committed = allocate_shared_morning(
        &estate_rules,
        estate_definition,
        &estate_source,
        estate_farm,
        &prices,
        date,
        &estate,
        &held,
        &limits,
        &enough_work,
        Some(&mut estate_place),
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(committed.slaughtered[cattle], 2);
    assert_eq!(committed.preview.unwrap().herds[cattle], 20);
}

#[test]
fn ck519_carcass_commit_respects_floor_culture_viability_and_locks() {
    let rules = crate::fixtures::shipped();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let recipe = definition.methods[method].recipes.iter().position(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "cattle")).unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let animal_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[animal_good] = 1;
    prices[beef] = 1000;
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.herds = vec![0; rules.herd_species.len()];
    let mut limits = vec![None; rules.herd_species.len()];
    limits[cattle] = Some(50);
    let line = crate::herd_standard_level(&rules, 50);
    building.herds[cattle] = line + 1;
    building
        .recipe_state
        .fleece
        .insert("cattle".into(), (line + 1) * 12_000);
    let mut locks = crate::contracts::PlaceEstateLocks::default();
    assert!(
        !commit_carcass(
            &rules, definition, building, farm, method, recipe, &limits, &locks, &prices, 4
        )
        .unwrap()
    );
    building.recipe_state.culture = Some("connachta".into());
    locks.set_herd_total(farm, u32::try_from(cattle).unwrap(), line + 1);
    assert!(
        !commit_carcass(
            &rules, definition, building, farm, method, recipe, &limits, &locks, &prices, 4
        )
        .unwrap()
    );
    locks.set_herd_total(farm, u32::try_from(cattle).unwrap(), 0);
    let mut expensive = prices.clone();
    expensive[animal_good] = u64::MAX;
    assert!(
        !commit_carcass(
            &rules, definition, building, farm, method, recipe, &limits, &locks, &expensive, 4
        )
        .unwrap()
    );
    assert!(
        commit_carcass(
            &rules, definition, building, farm, method, recipe, &limits, &locks, &prices, 4
        )
        .unwrap()
    );
    assert_eq!(building.herds[cattle], line);
    assert_eq!(building.recipe_state.fleece["cattle"], line * 12_000);
    assert_eq!(
        building.recipe_state.work_in_hand["butchering"].species,
        "cattle"
    );
    building.recipe_state.work_in_hand.clear();
    assert!(
        !commit_carcass(
            &rules, definition, building, farm, method, recipe, &limits, &locks, &prices, 4
        )
        .unwrap()
    );
}

#[test]
fn ck519_paused_carcass_spoilage_keeps_the_fraction() {
    let mut carcass = crate::WorkInHand {
        species: "cattle".into(),
        work_milli: 2000,
        outputs_milli: BTreeMap::from([("beef".into(), 220_000)]),
        ..Default::default()
    };
    spend_in_hand(&mut carcass, &Fraction::ratio(1, 3)).unwrap();
    let mut state = crate::RecipeState::default();
    state.work_in_hand.insert("butchering".into(), carcass);
    state.spoiled_milli.insert("beef".into(), 5);
    spoil_in_hand(&mut state, "butchering").unwrap();
    assert!(!state.work_in_hand.contains_key("butchering"));
    let total = saved_quantity(
        state.spoiled_milli["beef"],
        state.spoiled_fractions.get("beef"),
    )
    .unwrap();
    assert_eq!(rational(&total), ExactRatio::from_signed(550_015, 3));
}

#[test]
fn ck519_in_hand_carcass_advances_pro_rata_and_survives_reload() {
    use ck_sim::Canonical;
    let mut carcass = crate::WorkInHand {
        species: "cattle".into(),
        work_milli: 2000,
        outputs_milli: BTreeMap::from([("beef".into(), 220_000)]),
        ..Default::default()
    };
    let (spent, first) = spend_in_hand(&mut carcass, &Fraction::ratio(1, 3)).unwrap();
    assert_eq!(spent, Fraction::ratio(1, 3));
    assert_eq!(
        rational(&first["beef"]),
        ExactRatio::from_signed(110_000, 3)
    );
    let mut bytes = Vec::new();
    carcass.encode(&mut bytes).unwrap();
    let mut loaded = crate::WorkInHand::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    assert_eq!(loaded, carcass);
    let (spent, rest) = spend_in_hand(&mut loaded, &Fraction::ratio(5, 3)).unwrap();
    assert_eq!(spent, Fraction::ratio(5, 3));
    assert_eq!(rational(&rest["beef"]), ExactRatio::from_signed(550_000, 3));
    assert_eq!(loaded.work_milli, 0);
    assert!(loaded.work_fraction.is_none());
    assert!(loaded.outputs_milli.is_empty());
    assert!(loaded.output_fractions.is_empty());
}

#[test]
fn ck519_first_month_forecast_can_use_its_own_milk_for_butter() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let butter = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let milk_good = crate::fixtures::good(&rules, "cow_milk");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    let building = &mut place.buildings[farm];
    building.method_levels[milking] = 1;
    building.method_levels[butter] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 100;
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_grazing_sums = vec![0; rules.herd_species.len()];
    building.recipe_state.culture = Some("connachta".into());
    building.stock[salt] = 100;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let projection = crate::recipe::monthly_recipe_projection(
        &rules, definition, building, 4, 30, &prices, None,
    )
    .unwrap();
    let index = building
        .level_records
        .iter()
        .position(|record| record.method as usize == butter)
        .unwrap();
    assert!(
        projection.nominal[index]
            .get("butter")
            .is_some_and(|amount| amount > &ExactRatio::ZERO)
    );
    assert_eq!(projection.projected.stock[milk_good], 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares both ranked allocations on the same mixed-method fixture."
)]
fn ck519_mixed_method_forecast_shares_ranked_work_with_own_milk() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let milking = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.id == "milking")
        .unwrap();
    let butter = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.id == "butter_making")
        .unwrap();
    let churn = rules.buildings[kind].methods[butter].recipes[0].clone();
    rules.buildings[kind].methods[milking].recipes.push(churn);
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let butter_good = crate::fixtures::good(&rules, "butter");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[milking] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 10;
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_grazing_sums = vec![0; rules.herd_species.len()];
    building.recipe_state.culture = Some("connachta".into());
    building.stock[salt] = 100;
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[milk] = 100_000;
    prices[butter_good] = 1;
    let projection = crate::recipe::monthly_recipe_projection(
        &rules,
        &rules.buildings[kind],
        building,
        4,
        30,
        &prices,
        None,
    )
    .unwrap();
    let output = &projection.nominal[0];
    assert_eq!(output.get("cow_milk"), Some(&ExactRatio::from(1200)));
    assert!(
        output
            .get("butter")
            .is_some_and(|amount| amount > &ExactRatio::ZERO)
    );
    assert!(
        !projection
            .projected
            .recipe_state
            .pantry_milli
            .contains_key("cow_milk")
    );
    let mut competing = building.clone();
    competing.herds[cattle] = 1000;
    competing.stock[milk] = 1000;
    let milk_first = crate::recipe::monthly_recipe_projection(
        &rules,
        &rules.buildings[kind],
        &competing,
        4,
        30,
        &prices,
        None,
    )
    .unwrap();
    prices[milk] = 1;
    prices[butter_good] = 100_000;
    let butter_first = crate::recipe::monthly_recipe_projection(
        &rules,
        &rules.buildings[kind],
        &competing,
        4,
        30,
        &prices,
        None,
    )
    .unwrap();
    let none = ExactRatio::ZERO;
    assert!(butter_first.nominal[0].get("butter").unwrap_or(&none) > &none);
    assert!(
        butter_first.nominal[0].get("cow_milk").unwrap_or(&none)
            < milk_first.nominal[0].get("cow_milk").unwrap_or(&none)
    );
}

#[test]
fn ck519_forecast_internal_use_preserves_exact_output_carry() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let oats = crate::fixtures::good(&rules, "oats");
    let building = &mut place.buildings[farm];
    building
        .recipe_state
        .output_milli
        .insert("oats".into(), 250);
    let mut output = vec![0; rules.goods.len()];
    output[oats] = 5;
    let mut consumed = vec![ExactRatio::ZERO; rules.goods.len()];
    consumed[oats] = ExactRatio::from_signed(3001, 2);
    crate::recipe::net_internal_outputs(&rules, building, &mut output, &consumed).unwrap();
    assert_eq!(output[oats], 3);
    assert_eq!(building.recipe_state.output_milli["oats"], 749);
    assert_eq!(
        crate::recipe::fraction_value(building.recipe_state.output_fractions.get("oats")).unwrap(),
        ExactRatio::from_signed(1, 2)
    );
}

#[test]
fn ck519_milk_uses_two_work_days_for_twenty_five_cow_days() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 100;
    building.recipe_state.culture = Some("connachta".into());
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[method].push((building.level_records[0].number, Fraction::integer(2)));
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 0,
    };
    let mut no_culture = building.clone();
    no_culture.recipe_state.culture = None;
    let mut no_culture_work = work.clone();
    assert_eq!(
        accrue_milk(
            &rules,
            definition,
            &mut no_culture,
            &prices,
            date,
            &mut no_culture_work,
            &[1000]
        )
        .unwrap()[milk],
        0
    );
    assert_eq!(no_culture_work, work);
    let output = accrue_milk(
        &rules,
        definition,
        building,
        &prices,
        date,
        &mut work,
        &[1000],
    )
    .unwrap();
    assert_eq!(output[milk], 100);
    assert_eq!(work[method][0].1, Fraction::integer(0));
    assert_eq!(building.herds[cattle], 100);
}
