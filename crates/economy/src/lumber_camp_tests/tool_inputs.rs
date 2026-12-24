//! Raw production and tools input accounting, including ore and water.

use super::*;

/// The farm's woodcutting method renamed `name`, its annual output set to `annual` (the good it makes) and the rules' goods left as given:
/// returns the rules and the index of the new method.
fn farm_with_method(mut rules: Rules, name: &str, annual: &str) -> (Rules, usize) {
    if !rules
        .buildings
        .iter()
        .any(|b| b.id == "farm" && b.methods.iter().any(|m| m.id == "woodcutting"))
    {
        tests::with_farm_wood(&mut rules);
    }
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let source = farm
        .methods
        .iter()
        .position(|m| m.id == "woodcutting")
        .unwrap();
    let mut method = farm.methods[source].clone();
    method.id = name.to_owned();
    method.annual_output = BTreeMap::from([(annual.to_owned(), 3000)]);
    method.score_share_pm = BTreeMap::from([(annual.to_owned(), 1000)]);
    method.made_by = BTreeMap::from([(annual.to_owned(), method.jobs[0].id.clone())]);
    method.byproducts = BTreeMap::new();
    // A tools need large enough to be seen in whole loads.
    method.gear_annual_milli.insert("tools".to_owned(), 200_000);
    farm.methods.push(method);
    let index = farm.methods.len() - 1;
    (rules, index)
}

/// A farm of `methods.len()` forest levels, level `n` on `methods[n]`, with the hardwood stocked, run for the payday of `month`: the
/// ledger's output of every good and the stock the run drew down of every good.
fn forestry_payday(rules: &Rules, methods: &[usize], month: u8) -> (Vec<u64>, Vec<i128>) {
    payday_on(rules, methods, "forest", month, None)
}

/// As `forestry_payday`, the levels on `ground` and the place's fertility `quality` (the reference when `None`).
fn payday_on(
    rules: &Rules,
    methods: &[usize],
    ground: &str,
    month: u8,
    quality: Option<u16>,
) -> (Vec<u64>, Vec<i128>) {
    // Scale one fixture day to the prior monthly nominal amount, preserving the ratio of output to upkeep.
    let days = u64::from(days_in_month(768, month).unwrap());
    let mut daily_rules = rules.clone();
    let farm = daily_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap();
    for method in methods
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
    {
        for annual in farm.methods[method].annual_output.values_mut() {
            *annual *= days;
        }
        for gear in farm.methods[method].gear_annual_milli.values_mut() {
            *gear *= days;
        }
    }
    let farm = daily_rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap();
    let mut state = tests::shipped_production_fixture(&daily_rules);
    let building = &mut state.places[0].buildings[0];
    building.levels = u32::try_from(methods.len()).unwrap();
    building.level_records.truncate(1);
    while building.level_records.len() < methods.len() {
        let record = building.level_records[0].clone();
        building.level_records.push(record);
    }
    building.method_levels = vec![0; farm.methods.len()];
    for (number, (record, method)) in building.level_records.iter_mut().zip(methods).enumerate() {
        record.number = u32::try_from(number).unwrap();
        record.method = u32::try_from(*method).unwrap();
        record.ground = Some(ground.to_owned());
        record.paydays = MATURE_PAYDAYS;
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
        building.method_levels[*method] += 1;
    }
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&daily_rules, farm, &building.level_records).unwrap();
    building
        .production_carries
        .resize_with(farm.methods.len(), || vec![0; daily_rules.goods.len()]);
    building.stock.fill(0);
    let wood = daily_rules
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    building.stock[wood] = 10_000;
    let iron = daily_rules
        .goods
        .iter()
        .position(|g| g.id == "iron_tools")
        .unwrap();
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    building.stock[iron] = 100;
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&daily_rules, &mut state).unwrap();
    let date = Date {
        year: 768,
        month,
        day: 15,
        hour: 12,
    };
    let place = state.places[0].id.clone();
    let qualities = BTreeMap::from([(
        place,
        FarmlandQuality::uniform(quality.unwrap_or(daily_rules.fertility_reference_pm)),
    )]);
    let ledger =
        run_daily_economy_with_quality(&daily_rules, &mut state, date, &qualities).unwrap();
    let drawn = ledger
        .recipe_inputs_opened
        .iter()
        .map(|&amount| i128::from(amount))
        .collect();
    (ledger.produced, drawn)
}

/// CK-499 draws tools from existing stock, not from today's raw output, even if that output is a tool-class good.
#[test]
fn a_tools_class_raw_output_is_not_used_before_it_is_made() {
    let peat = shipped().goods.iter().position(|g| g.id == "peat").unwrap();
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    // Peat is cut in August and September: the payday of 1 September settles August.
    let run = |peat_is_tools: bool| {
        let (mut rules, method) = farm_with_method(shipped(), "peat_felling", "peat");
        if peat_is_tools {
            let good = rules.goods.iter_mut().find(|g| g.id == "peat").unwrap();
            good.tags.push("tools".to_owned());
            good.supplies.insert("tools".to_owned(), 1000);
        }
        assert_eq!(
            tools_goods(
                &rules,
                &rules
                    .buildings
                    .iter()
                    .find(|b| b.id == "farm")
                    .unwrap()
                    .methods[method],
            ),
            if peat_is_tools { vec![peat] } else { vec![] }
        );
        forestry_payday(&rules, &[method], 9)
    };
    let (own, own_drawn) = run(true);
    let (plain, plain_drawn) = run(false);
    assert_eq!(
        own_drawn[wood], 0,
        "its own peat is its tools: no hardwood is drawn"
    );
    assert_eq!(plain_drawn[wood], 0, "hardwood alone is not a tool");
    assert_eq!(own[peat], plain[peat], "today's peat is not withheld");
    assert!(own[peat] > 0);
}

/// Two qualifying methods in one building each hold back only their own levels' tools (CK-498): a building with a level of each of two
/// identical methods makes what two levels of one of them make, and the by-product exclusion stands for both.
#[test]
fn two_qualifying_methods_in_one_building_do_not_withhold_each_others_tools() {
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    let (rules, felling) = farm_with_method(shipped(), "felling", "hardwood");
    let (rules, hewing) = farm_with_method(rules, "hewing", "hardwood");
    let one = forestry_payday(&rules, &[felling], 1).0[wood];
    let both_felling = forestry_payday(&rules, &[felling, felling], 1).0[wood];
    let mixed = forestry_payday(&rules, &[felling, hewing], 1).0[wood];
    assert!(one > 0 && both_felling > 0, "{one} and {both_felling}");
    // Each method's output is cut by its own levels' tools only: a method that withheld the whole building's would differ by the
    // tools of the other level, far over the one load a rounded carry can move.
    assert!(
        mixed.abs_diff(both_felling) <= 1,
        "{mixed} against {both_felling}"
    );
}

/// A tool-class grain output follows the grain season and fertility; CK-499 does not use that day's output as tools.
#[test]
fn a_tools_class_grain_is_not_withheld_from_todays_output() {
    let oats = shipped().goods.iter().position(|g| g.id == "oats").unwrap();
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    let (mut rules, method) = farm_with_method(shipped(), "oat_tools", "oats");
    {
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.methods[method].resource = "usable_land".to_owned();
        farm.methods[method].cells_per_level = None;
    }
    let supplied = 1000;
    let run = |tools: bool, quality: Option<u16>| {
        let mut rules = rules.clone();
        if tools {
            let good = rules.goods.iter_mut().find(|g| g.id == "oats").unwrap();
            good.tags.push("tools".to_owned());
            good.supplies.insert("tools".to_owned(), supplied);
        }
        rules.validate("economy.toml").unwrap();
        // September is the grain month; there is no `oats` key in the seasons.
        assert!(!rules.seasons.contains_key("oats"));
        payday_on(&rules, &[method], "pasture", 9, quality)
    };
    // Both fertile and poor land route the same crop whether it is also a tool.
    let (off, off_drawn) = run(false, None);
    let (on, on_drawn) = run(true, None);
    assert!(off[oats] > 0);
    assert_eq!(on[oats], off[oats]);
    assert_eq!((on_drawn[wood], off_drawn[wood]), (0, 0));
    let (poor_off, poor_off_drawn) = run(false, Some(2));
    let (poor_on, poor_on_drawn) = run(true, Some(2));
    assert!(poor_off[oats] < off[oats]);
    assert_eq!(poor_on[oats], poor_off[oats]);
    assert_eq!((poor_on_drawn[wood], poor_off_drawn[wood]), (0, 0));
}

/// A synthetic method makes two tool-class goods, peat and hemp, in the same season.
fn rules_with_two_tools_goods() -> (Rules, usize) {
    let (mut rules, method) = farm_with_method(shipped(), "both", "peat");
    let supplied = 1000;
    let peat = rules.goods.iter_mut().find(|g| g.id == "peat").unwrap();
    peat.tags.push("tools".to_owned());
    peat.supplies.insert("tools".to_owned(), supplied);
    let good = rules.goods.iter_mut().find(|g| g.id == "hemp").unwrap();
    good.tags.push("tools".to_owned());
    good.supplies.insert("tools".to_owned(), supplied);
    let season = rules.seasons["hardwood"].clone();
    rules.seasons.insert("hemp".to_owned(), season.clone());
    rules.seasons.insert("peat".to_owned(), season);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let both = &mut farm.methods[method];
    both.annual_output.insert("hemp".to_owned(), 3000);
    both.score_share_pm = BTreeMap::from([("peat".to_owned(), 500), ("hemp".to_owned(), 500)]);
    both.made_by
        .insert("hemp".to_owned(), both.jobs[0].id.clone());
    (rules, method)
}

/// Two tool-class outputs are valid, but CK-499 takes today's tools before producing them.
#[test]
fn two_tools_class_outputs_are_not_withheld_before_production() {
    let (rules, method) = rules_with_two_tools_goods();
    rules.validate("economy.toml").unwrap();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    assert_eq!(tools_goods(&rules, &farm.methods[method]).len(), 2);
    let wood = rules.goods.iter().position(|g| g.id == "peat").unwrap();
    let hemp = rules.goods.iter().position(|g| g.id == "hemp").unwrap();
    // The same method with only peat supplying tools.
    let mut one = rules.clone();
    let good = one.goods.iter_mut().find(|g| g.id == "hemp").unwrap();
    good.tags.retain(|tag| tag != "tools");
    good.supplies.remove("tools");
    one.validate("economy.toml").unwrap();
    let (both_made, _) = forestry_payday(&rules, &[method], 1);
    let (one_made, _) = forestry_payday(&one, &[method], 1);
    // Both output lots are routed whole; neither can pay the morning tool debit.
    assert_eq!(one_made[hemp], 750, "{one_made:?}");
    assert_eq!(one_made[wood], 750, "{one_made:?}");
    assert!(hemp < wood);
    assert_eq!(both_made[wood], one_made[wood]);
    assert_eq!(both_made[hemp], one_made[hemp]);
    let total = |made: &[u64]| made[wood] + made[hemp];
    assert!(
        total(&both_made).abs_diff(total(&one_made)) <= 1,
        "{both_made:?} against {one_made:?}"
    );
}

/// The order of the draw (CK-498 review 2): a level meets its tools need from its own tools goods in the rules' good order, each up to
/// its nominal output, the need falling by what each supplies; what it draws is returned per level and good.
#[test]
fn a_level_draws_its_tools_goods_in_good_order_each_up_to_its_nominal_output() {
    use ck_sim::exact_ratio::ExactRatio;
    let (rules, method) = rules_with_two_tools_goods();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let goods = tools_goods(&rules, &farm.methods[method]);
    let (first, second) = (goods[0], goods[1]);
    assert!(first < second);
    let mut state = tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    let eff = |good: usize| {
        ExactRatio::new(
            rules.goods[good].category_supplied("tools", 1).into(),
            1000.into(),
        )
    };
    let milli = |n: i64| ExactRatio::from_signed(i128::from(n), 1000);
    let mut nominal = vec![vec![milli(0); rules.goods.len()]];
    nominal[0][first] = milli(2000);
    nominal[0][second] = milli(3000);
    let draw = |need: ExactRatio| {
        let mut needs = vec![upkeep::Need {
            level: 0,
            class: "tools".to_owned(),
            amount: need,
        }];
        let used = upkeep::forestry_own_wood(&rules, farm, building, &nominal, &mut needs).unwrap();
        (used, needs.remove(0).amount)
    };
    // Less than the first good's output: only the first is drawn.
    let (used, left) = draw(&eff(first) * milli(1500));
    assert_eq!(used[0][first], milli(1500));
    assert_eq!(used[0][second], milli(0));
    assert_eq!(left, milli(0));
    // More: the first in full, then the second for the rest.
    let need = &eff(first) * milli(2000) + &eff(second) * milli(1000);
    let (used, left) = draw(need);
    assert_eq!(used[0][first], milli(2000));
    assert_eq!(used[0][second], milli(1000));
    assert_eq!(left, milli(0));
    // Far more: both in full, and the rest of the need stands.
    let (used, left) = draw(&eff(first) * ExactRatio::from(100));
    assert_eq!(used[0][first], milli(2000));
    assert_eq!(used[0][second], milli(3000));
    assert_eq!(
        left,
        &eff(first) * ExactRatio::from(100)
            - &eff(first) * milli(2000)
            - &eff(second) * milli(3000)
    );
}

/// A farm of one level on a copy of the shipped `bog_ore_digging` method (iron ore, no ground), with the hardwood stocked and the
/// claim's carrying factor `ore_factor_pm`, run for the payday of `month`: the ledger's output and the stock the run drew down.
fn ore_payday(
    rules: &Rules,
    method: usize,
    month: u8,
    ore_factor_pm: u16,
) -> (Vec<u64>, Vec<i128>) {
    let production_month = if month == 1 { 12 } else { month - 1 };
    let days = u64::from(days_in_month(768, production_month).unwrap());
    let mut daily_rules = rules.clone();
    let farm = daily_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap();
    for annual in farm.methods[method].annual_output.values_mut() {
        *annual *= days;
    }
    for gear in farm.methods[method].gear_annual_milli.values_mut() {
        *gear *= days;
    }
    let farm = daily_rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap();
    let mut state = tests::shipped_production_fixture(&daily_rules);
    let building = &mut state.places[0].buildings[0];
    building.levels = 1;
    building.level_records.truncate(1);
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    let record = &mut building.level_records[0];
    record.method = u32::try_from(method).unwrap();
    record.ground = None;
    record.paydays = MATURE_PAYDAYS;
    record.ore_factor_pm = ore_factor_pm;
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&daily_rules, farm, &building.level_records).unwrap();
    building
        .production_carries
        .resize_with(farm.methods.len(), || vec![0; daily_rules.goods.len()]);
    building.stock.fill(0);
    let wood = daily_rules
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    building.stock[wood] = 10_000;
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&daily_rules, &mut state).unwrap();
    let date = Date {
        year: 768,
        month: production_month,
        day: 15,
        hour: 12,
    };
    let place = state.places[0].id.clone();
    let qualities = BTreeMap::from([(
        place,
        FarmlandQuality::uniform(daily_rules.fertility_reference_pm),
    )]);
    let ledger =
        run_daily_economy_with_quality(&daily_rules, &mut state, date, &qualities).unwrap();
    let drawn = ledger
        .recipe_inputs_opened
        .iter()
        .map(|&amount| i128::from(amount))
        .collect();
    (ledger.produced, drawn)
}

/// A bog-ore level keeps its claim factor, and CK-499 does not withhold the day's newly made ore as tools.
#[test]
fn a_tool_class_bog_ore_output_keeps_its_claim_factor() {
    let ore = shipped()
        .goods
        .iter()
        .position(|g| g.id == "bog_ore")
        .unwrap();
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    let mut rules = shipped();
    let method;
    {
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        method = farm
            .methods
            .iter()
            .position(|m| m.id == "bog_ore_digging")
            .expect("the shipped farm digs bog ore");
        let digging = &mut farm.methods[method];
        // Little ore against the level's tools need, so a wrong month or factor would over-withhold.
        digging.annual_output.insert("bog_ore".to_owned(), 20);
        digging.gear_annual_milli.insert("tools".to_owned(), 60_000);
    }
    let supplied = 1000;
    let run = |tools: bool, month: u8, factor: u16| {
        let mut rules = rules.clone();
        if tools {
            let good = rules.goods.iter_mut().find(|g| g.id == "bog_ore").unwrap();
            good.tags.push("tools".to_owned());
            good.supplies.insert("tools".to_owned(), supplied);
        }
        rules.validate("economy.toml").unwrap();
        ore_payday(&rules, method, month, factor)
    };
    // 1 May: April has no ore. The tagged rules settle exactly as the untagged ones (the need comes from stock) and do not fail.
    let (off, off_drawn) = run(false, 5, 1000);
    let (on, on_drawn) = run(true, 5, 1000);
    assert_eq!((off[ore], on[ore]), (0, 0));
    assert_eq!(off_drawn, on_drawn, "no ore to withhold in April");
    assert_eq!(off_drawn[wood], 0, "hardwood alone is not a tool");
    // 1 June: both variants route the ore made at the claim's factor.
    let mut full_ore = 0;
    for factor in [1000_u16, 400] {
        let (off, off_drawn) = run(false, 6, factor);
        let (on, on_drawn) = run(true, 6, factor);
        if factor == 1000 {
            assert!(off[ore] > 0, "May makes ore at full claim");
            full_ore = off[ore];
        } else {
            assert!(off[ore] < full_ore, "the reduced claim makes less ore");
        }
        assert_eq!(on[ore], off[ore]);
        assert_eq!(on_drawn[wood], off_drawn[wood]);
    }
}

/// A water catch is routed whole whether or not it is a tool-class good; CK-499 draws tools from existing stock.
#[test]
fn a_water_methods_catch_that_supplies_tools_is_routed_whole_and_its_tools_come_from_stock() {
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    let shellfish = shipped()
        .goods
        .iter()
        .position(|g| g.id == "shellfish")
        .unwrap();
    let mut rules = shipped();
    let method;
    {
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        method = farm
            .methods
            .iter()
            .position(|m| m.id == "shore_gathering")
            .expect("the shipped farm gathers from the shore");
        // A tools need large enough to be seen in whole loads.
        farm.methods[method]
            .gear_annual_milli
            .insert("tools".to_owned(), 200_000);
    }
    let supplied = 1000;
    let run = |tools: bool| {
        let mut rules = rules.clone();
        if tools {
            let good = rules
                .goods
                .iter_mut()
                .find(|g| g.id == "shellfish")
                .unwrap();
            good.tags.push("tools".to_owned());
            good.supplies.insert("tools".to_owned(), supplied);
        }
        rules.validate("economy.toml").unwrap();
        // June settles May's catch.
        ore_payday(&rules, method, 6, 1000)
    };
    let (off, off_drawn) = run(false);
    let (on, on_drawn) = run(true);
    assert!(off[shellfish] > 0, "the level catches shellfish");
    assert_eq!(off_drawn[wood], 0, "hardwood alone is not a tool");
    assert_eq!(on, off, "the catch is routed whole");
    assert_eq!(
        on_drawn[wood], off_drawn[wood],
        "neither run uses hardwood as tools"
    );
}
