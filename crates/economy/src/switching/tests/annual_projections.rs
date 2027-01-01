//! Seasonal maturation and annual production forecasts.

use super::*;

#[test]
fn a_new_herding_record_gets_founders_only_when_the_herd_is_empty() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = Some("pasture".into());
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.herds.fill(0);
    let (heads, gone, founders, dead) = switching_heads_for(
        &rules,
        building,
        def,
        &building.method_levels,
        true,
        Some(("cattle", 1)),
    )
    .unwrap();
    assert_eq!(
        (heads[cattle], gone[cattle], founders[cattle], dead[cattle]),
        (2, 0, 2, 0)
    );
    building.herds = heads;
    let (_, _, founders, _) = switching_heads_for(
        &rules,
        building,
        def,
        &building.method_levels,
        true,
        Some(("cattle", 1)),
    )
    .unwrap();
    assert_eq!(founders[cattle], 0);
}

#[test]
fn joint_projection_does_not_let_dead_or_butchered_heads_produce_again() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 80;
    let animal = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    rules.buildings[def_index].methods[method].recipes.retain(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(species) if species == "cattle"));
    rules.buildings[def_index].methods[method].recipes[0].outputs_milli =
        BTreeMap::from([("beef".into(), 25_000)]);
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.level_records[0].paused = false;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.herd_grazing_sums.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(22, 31)];
    assert_eq!(pools.len(), 1);
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    prices[beef] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[beef], Fraction::integer(275));
    assert_eq!(result.debit, Fraction::integer(220));
    assert!(result.growth.negative);
    assert_eq!(result.growth.magnitude, Fraction::integer(20));
}

#[test]
fn joint_projection_milks_only_each_months_survivors() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 80;
    let animal = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[def_index].methods[method].recipes;
    recipes.retain(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Milk(species) if species == "cattle"),
    );
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = None;
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.herd_grazing_sums.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from(2)];
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    prices[milk] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    let mut heads = 12;
    let mut carry = 0;
    let mut expected = 0_u128;
    for _ in 0..12 {
        let step = crate::herd::step(&crate::herd::Step {
            heads,
            room: 0,
            soft_limit: 0,
            births_pm_year: 0,
            deaths_pm_year: 80,
            grazing_pm: 0,
            birth_season_pm: 0,
            care: &ExactRatio::ONE,
            condition_pm: 1000,
            birth_carry: 0,
            death_carry: carry,
        })
        .unwrap();
        heads = step.heads;
        carry = step.death_carry;
        expected += u128::from(heads);
    }
    assert_eq!(result.output[milk], Fraction::integer(expected));
    assert!(result.growth.negative);
    assert_eq!(result.debit, Fraction::integer(0));
}

fn assert_november_ordinary_maturity() {
    let (mut rules, place) = fixture(1200, "oats");
    let (year, month) = forecast_start(Date {
        year: 768,
        month: 11,
        day: 14,
        hour: 12,
    })
    .unwrap();
    assert_eq!((year, month), (768, 12));
    let building = &place.buildings[1];
    let oats = crate::tests::good_at(&rules, "oats");
    for (season_month, numerator) in [(11, 1), (10, 12)] {
        let mut season = vec![0; 12];
        season[season_month] = 1000;
        rules.seasons.insert("grain".into(), season);
        let def = definition(&rules, building).unwrap();
        let record = &building.level_records[0];
        let forecast = |full| {
            output(
                &rules,
                &place,
                building,
                def,
                &def.methods[0],
                record.ground.as_deref(),
                1,
                month,
                &crate::FarmlandQuality::uniform(1000),
                full,
                None,
                None,
            )
            .unwrap()[oats]
                .clone()
        };
        let mature = forecast(true);
        let growing = forecast(false);
        assert_ne!(mature, Fraction::integer(0));
        assert_eq!(
            growing.mul(&Fraction::integer(12)),
            mature.mul(&Fraction::integer(numerator)),
            "season month {}",
            season_month + 1
        );
    }
}

#[test]
fn november_look_pairs_december_and_november_shares_with_their_maturity() {
    assert_november_ordinary_maturity();
}

#[test]
fn november_look_forecasts_december_through_the_next_november_once() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 0;
    rules.seasons.insert(
        "november_milk".into(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000, 0],
    );
    let milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    rules.buildings[def_index]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 100;
    let herding = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[def_index].methods[method].recipes;
    recipes.retain(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Milk(species) if species == "cattle"),
    );
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = Some("november_milk".into());
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records = vec![
        crate::tests::level(0, u32::try_from(herding).unwrap(), Some("pasture"), 13),
        crate::tests::level(1, u32::try_from(method).unwrap(), None, 13),
    ]
    .into();
    building.method_levels.fill(0);
    building.method_levels[herding] = 1;
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 30;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let prices = vec![1; rules.goods.len()];
    let (year, month) = forecast_start(Date {
        year: 768,
        month: 11,
        day: 14,
        hour: 12,
    })
    .unwrap();
    assert_eq!((year, month), (768, 12));
    let projection = joint_projection(
        &rules, building, def, &pools, &staff, 1000, year, month, &prices,
    )
    .unwrap();
    assert_eq!(projection.output[milk], Fraction::integer(30));
    assert_november_ordinary_maturity();
}

#[test]
fn joint_projection_applies_birth_season_before_that_months_milk() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 1000;
    rules.herd_species[cattle].deaths_pm_year = 0;
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let herd = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let milk_method = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[farm_index].methods[milk_method].recipes;
    recipes.retain(|r| matches!(&r.input, crate::RecipeInput::Milk(s) if s == "cattle"));
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = None;
    let def = &rules.buildings[farm_index];
    let building = &mut place.buildings[0];
    building.level_records = vec![
        crate::tests::level(0, u32::try_from(herd).unwrap(), Some("pasture"), 13),
        crate::tests::level(1, u32::try_from(milk_method).unwrap(), None, 13),
    ]
    .into();
    building.method_levels.fill(0);
    building.method_levels[herd] = 1;
    building.method_levels[milk_method] = 1;
    let (suitability, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    building.herds[cattle] = 10;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    let milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    prices[milk] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[milk], Fraction::integer(240));
}

#[test]
fn joint_projection_opens_a_stored_input_once_over_the_year() {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let input = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let product = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let mut method = rules.buildings[def_index].methods[0].clone();
    method.id = "fixture_recipe".into();
    method.resource = "none".into();
    method.grows = false;
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![crate::Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: crate::RecipeInput::Good("oats".into()),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("cow_milk".into(), 1000)]),
        season: None,
    }];
    let method_index = rules.buildings[def_index].methods.len();
    rules.buildings[def_index].methods.push(method);
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method_index] = 1;
    building.herds.fill(0);
    building.stock.fill(0);
    building.stock[input] = 1;
    crate::tests::stock_fixture_upkeep(&rules, building);
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    prices[input] = 90;
    prices[product] = 100;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[product], Fraction::integer(1));
    assert_eq!(result.debit, Fraction::integer(90));
    let mut base = wanted_base(
        &rules,
        &place,
        &BTreeMap::new(),
        1,
        &crate::FarmlandQuality::uniform(1000),
        768,
        &prices,
        None,
    )
    .unwrap();
    assert_eq!(base.produced[product], Fraction::integer(1));
    base.goods[product] = Fraction::integer(1);
    let others = wanted_without(
        &rules,
        &base,
        0,
        &vec![Fraction::integer(0); rules.goods.len()],
    );
    let own = wanted_without(&rules, &base, 0, &result.output);
    assert_eq!(others.goods[product], Fraction::integer(0));
    assert_eq!(own.goods[product], Fraction::integer(1));
}

#[test]
fn natural_look_keeps_carries_and_values_roomless_deaths() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 80;
    let animal = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let herding = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.level_records[0].method = u32::try_from(herding).unwrap();
    building.level_records[0].paused = true;
    building.method_levels.fill(0);
    building.method_levels[herding] = 1;
    building.employment.fill(crate::Employment::default());
    let (_, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.herd_grazing_sums = grazing;
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    let staying = natural_herd_value(&rules, &place, &place.buildings[0], def, 1, &prices).unwrap();
    assert_eq!(staying.magnitude, Fraction::integer(0));
    let mut roomless = place.buildings[0].clone();
    roomless.level_records.clear();
    roomless.method_levels.fill(0);
    roomless.herd_grazing_sums.fill(0);
    let after = natural_herd_value(&rules, &place, &roomless, def, 1, &prices).unwrap();
    assert!(after.negative);
    assert_eq!(positive_difference(&staying, &after), after.magnitude);
    assert!(after.magnitude.cmp(&Fraction::integer(100)) == Ordering::Greater);
}

#[test]
fn herd_growth_value_is_signed_and_scales_with_room() {
    let mut rules = crate::fixtures::shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let prices = vec![1000; rules.goods.len()];
    let healthy = crate::herd_condition::Conditions::default();
    let value =
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &healthy).unwrap();
    assert!(!value.negative);
    assert_eq!(value.magnitude, Fraction::ratio(1225, 2));
    let cattle = rules
        .herd_species
        .iter_mut()
        .find(|species| species.animal == "cattle")
        .unwrap();
    cattle.births_pm_year = 20;
    cattle.deaths_pm_year = 80;
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let value =
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &healthy).unwrap();
    assert!(value.negative);
    assert_eq!(value.magnitude, Fraction::ratio(175, 2));
}

#[test]
fn joint_projection_accumulates_mature_loss_when_ramped_output_is_zero() {
    // A newly opened farm level (paydays = 0) has count = 1 on step 0, so count.saturating_sub(1) == 0
    // gives zero ramped output on step 0 while mature output is positive. With zero tools stock,
    // upkeep shortage is nonzero and lost_mature must still record the loss independently of ramped.
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    place.buildings[0].level_records[0].paydays = 0;
    let pools = level_job_pools(
        def,
        &crate::working_method_levels(&place.buildings[0]).unwrap(),
    )
    .unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    let projected = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        768,
        9,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    // Starting in September (oats harvest at step 0), paydays = 0 -> count = 1 -> ramped == 0
    // on the only harvest month while mature > 0. Under zero tools stock, lost_mature must be
    // nonzero while lost_ramped stays zero.
    assert!(!projected.lost_mature[oats].numerator.is_zero());
    assert!(projected.lost_ramped[oats].numerator.is_zero());
    assert_eq!(
        projected.lost_mature_by_level[0][oats],
        projected.lost_mature[oats]
    );
}

#[test]
fn ck886_a_thin_flock_is_worth_its_own_births_in_growth_profit_and_wages() {
    use crate::herd_condition::{Condition, Conditions};
    let rules = crate::fixtures::shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let at = |animal: &str| {
        let species = rules.herd_species.iter();
        species.clone().position(|species| species.animal == animal)
    };
    let sheep = at("sheep").unwrap();
    let herds = |method: &Method| method.herding.as_deref() == Some("sheep");
    let index = farm.methods.iter().position(herds).unwrap();
    let conditions = |points| {
        let mut conditions = Conditions::default();
        let condition = Condition {
            points,
            ..Default::default()
        };
        conditions.set(sheep, condition);
        conditions
    };
    // A thousand sheep gain 720, 120 and lose 80 a year. Those at half of full condition are worth three quarters of the price, and those at
    // a quarter five eighths (CK-881).
    let prices = vec![1000; rules.goods.len()];
    let value = |points| {
        let method = &farm.methods[index];
        let conditions = conditions(points);
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &conditions).unwrap()
    };
    let (healthy, thin, starved) = (value(1_000_000), value(500_000), value(250_000));
    assert!(!healthy.negative && !thin.negative && starved.negative);
    let times = |value: &SignedFraction, by| value.magnitude.mul(&Fraction::integer(by));
    assert_eq!(times(&thin, 8), healthy.magnitude);
    assert_eq!(times(&starved, 72), times(&healthy, 5));
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let earns = |points| {
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].kind = "peasant".into();
        place.prices_milli.fill(1000);
        let animal = crate::fixtures::good(&rules, "sheep");
        place.prices_milli[animal] = 1_000_000;
        let slot = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let building = &mut place.buildings[slot];
        building.method_levels = vec![0; farm.methods.len()];
        building.method_levels[index] = 1;
        crate::tests::sync_levels(&rules, building);
        building.level_records[0].ground = Some("pasture".into());
        building.herds = vec![0; rules.herd_species.len()];
        building.herds[sheep] = 10;
        building.recipe_state.conditions = conditions(points);
        building.wage_offers.insert("peasant_labour".into(), 1000);
        let building = &place.buildings[slot];
        let profit = monthly_level_profit(
            &rules,
            &place.pops,
            &place.prices_milli,
            building,
            farm,
            &building.level_records[0],
            &[0],
            4,
            &quality,
            &place.waters,
        )
        .unwrap();
        commit_wage_offers(&rules, &mut place, None, 4, &quality).unwrap();
        (profit, place.buildings[slot].wage_offers["peasant_labour"])
    };
    let [healthy, thin, starved] = [1_000_000, 500_000, 250_000].map(earns);
    for (more, less) in [(&healthy, &thin), (&thin, &starved)] {
        assert_eq!(more.0.cmp(&less.0), Ordering::Greater);
    }
    assert!(
        healthy.1 > thin.1 && thin.1 >= starved.1,
        "{healthy:?} {thin:?}"
    );
}
