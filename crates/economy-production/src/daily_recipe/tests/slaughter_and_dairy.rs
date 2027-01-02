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
    crate::fixtures::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    let mut limits = vec![None; rules.herd_species.len()];
    limits[cattle] = Some(50);
    let line =
        ck_economy::internal::production_tests::herd_capacity::herd_standard_level(&rules, 50);
    building.herds[cattle] = line + 1;
    building.recipe_state.culture = Some("connachta".into());
    let locks = ck_economy::contracts::PlaceEstateLocks::default();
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
    let line =
        ck_economy::internal::production_tests::herd_capacity::herd_standard_level(&rules, 50);
    building.herds[cattle] = line + 1;
    building
        .recipe_state
        .fleece
        .insert("cattle".into(), (line + 1) * 12_000);
    let mut locks = ck_economy::contracts::PlaceEstateLocks::default();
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
    crate::fixtures::sync_levels(&rules, building);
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
    crate::fixtures::sync_levels(&rules, building);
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
        ck_economy::internal::production_tests::ledger_ops::fraction_value(
            building.recipe_state.output_fractions.get("oats")
        )
        .unwrap(),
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
    crate::fixtures::sync_levels(&rules, building);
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
