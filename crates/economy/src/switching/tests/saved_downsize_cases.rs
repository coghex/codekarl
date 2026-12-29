//! Filed fifteen-unit and sheep conversion cases.

use super::*;

/// §5's 15-unit farm: one 5-unit mixed-farming level (record 0), `bees` one-unit beekeepers, a poorer one-unit pond keeper
/// last of the working levels when `pond`, one paused beekeeper when `paused`, and the rest of the 15 units unused. Tools are
/// the only upkeep, priced so a year of it for 15 units is 30,000; staffing is empty so no worker tools or wages are charged.
/// Returns the rules, the state, the land and the oats' output per level (what `oats_price` multiplies).
fn fifteen_unit_farm(
    bees: u32,
    pond: bool,
    paused: bool,
    sea: bool,
) -> (Rules, EconomyState, LandCounts, Vec<u64>) {
    let (mut rules, mut state, mut land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 700)]);
        for index in [2, 3] {
            let mut method = def.methods[0].clone();
            method.id = if index == 2 { "pond" } else { "bee" }.into();
            method.size_units = 1;
            method.resource = "none".into();
            method.suitability = "none".into();
            method.grows = false;
            method.jobs[0].places = 1;
            method.made_by.clear();
            method.score_share_pm.clear();
            method.annual_output =
                BTreeMap::from([(if index == 2 { "peas_beans" } else { "honey" }.into(), 1)]);
            def.methods[index] = method;
        }
        for method in &mut def.methods {
            method.gear_annual_milli.clear();
        }
    });
    // Tools are the only structural upkeep.
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        cost.timber = 0;
        cost.wood = 0;
        cost.clay = 0;
        cost.straw = 0;
        cost.stone = 0;
        cost.cut_stone = 0;
        cost.lime = 0;
    }
    land.sea = u32::from(sea);
    let mut records = vec![level(0, 0, Some("pasture"), 13)];
    let mut number = 1;
    for _ in 0..bees {
        records.push(level(number, 3, None, 13));
        number += 1;
    }
    if pond {
        records.push(level(number, 2, None, 13));
        number += 1;
    }
    if paused {
        records.push(level(number, 3, None, 13));
        records.last_mut().unwrap().paused = true;
    }
    farm_with(&rules, &mut state, records);
    for pop in &mut state.places[0].pops {
        pop.kind = "peasant".into();
    }
    let farm = &mut state.places[0].buildings[0];
    farm.units = 15;
    farm.employment[0].jobs.clear();
    // The prices: every good worth nothing but the tools, the oats, the honey, the peas and the fish.
    let goods = rules.goods.len();
    let mut prices = vec![0_u64; goods];
    let at = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    prices[at("honey")] = 1000;
    prices[at("peas_beans")] = 500;
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("tools", 1) > 0 {
            prices[index] = 83_333;
        }
        if ["stone", "wood"]
            .iter()
            .any(|class| good.category_supplied(class, 1) > 0)
        {
            prices[index] = 1_000_000_000;
        }
    }
    (rules, state, land, prices)
}

/// What `fifteen_decision` returns: `E`, `E*`, the saved plan, the rules, the state and the land and prices to apply it with, and
/// the move the look's own scoring chose (target, sources, number of levels, and the earnings its own after-state leaves).
type FifteenDecision = (
    BigInt,
    Option<BigInt>,
    Option<crate::PlannedMove>,
    Rules,
    EconomyState,
    LandCounts,
    Vec<u64>,
    Option<(usize, Vec<u32>, usize, BigInt)>,
);

/// What the scheduled look makes of the 15-unit farm at these prices: `E`, `E*` over the candidates its look built, the plan it
/// saved, and the state to apply it to.
fn fifteen_decision(
    farm: (Rules, EconomyState, LandCounts, Vec<u64>),
    oats: u64,
    fish: u64,
) -> FifteenDecision {
    let (rules, mut state, land, mut prices) = farm;
    prices[good_named(&rules, "oats")] = oats;
    prices[good_named(&rules, "white_fish")] = fish;
    state.places[0]
        .month_opening_prices_milli
        .clone_from(&prices);
    let wants = ["oats", "honey", "peas_beans", "white_fish", "sheep"]
        .iter()
        .map(|id| ((*id).to_owned(), 1_000_000_000_000_u64))
        .collect::<BTreeMap<_, _>>();
    // Each decision names its own place, so wants fixed here are seen by no other test's look.
    state.places[0].id = own_look_place_id("fixed-wants-fifteen", decision_day());
    let _fixed = fix_place_wants(&state.places[0].id, wants.clone());
    let place = state.places[0].clone();
    let mut context =
        PlaceLookContext::new(&rules, &place, &land, &wants, 12, Some(YEAR), &prices, None)
            .unwrap();
    let standing = downsize::Standing::new(
        &rules,
        &place,
        &context.base,
        0,
        12,
        &context.quality,
        &prices,
    )
    .unwrap();
    context.collect_after = true;
    let look = look_in_year_with_context(
        &rules,
        &place,
        &land,
        0,
        12,
        Some(YEAR),
        &prices,
        &wants,
        0,
        Some(&context),
    )
    .unwrap();
    // The move the look's own scoring chose: its target, the source records and the number of levels it makes.
    let after_values = standing
        .after_values(&rules, &place, &context.quality, &prices, &look.after)
        .unwrap();
    assert_eq!(after_values.len(), look.moves.len());
    let answer = look.answer.map(|index| {
        let entry = &look.moves[index];
        let plan = entry.plan.as_ref().unwrap();
        (
            entry.method,
            plan.sources.clone(),
            plan.grounds.len(),
            after_values[index].total.clone(),
        )
    });
    let best = standing
        .best_after(&rules, &place, &context.quality, &prices, &look.after)
        .unwrap();
    let mut scheduled = state.places[0].clone();
    plan_place_switches(
        &rules,
        &mut scheduled,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = scheduled.buildings[0].planned_move.clone();
    state.places[0].buildings[0].planned_move = plan.clone();
    (
        standing.total(),
        best,
        plan,
        rules,
        state,
        land,
        prices,
        answer,
    )
}

fn first_of_december(rules: &Rules, state: &mut EconomyState, land: &LandCounts, prices: &[u64]) {
    let place = &mut state.places[0];
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches(rules, place, land, on(12, YEAR), prices, &mut ledger, 0).unwrap();
}

/// The filed "a change pays" farm (§5, the 15-unit fixture): one 5-unit mixed-farming level, six one-unit beekeeping levels
/// (the last of them young, so it earns about half of the others), one paused beekeeper, three unused units, and 750 held sheep
/// on the pasture; the look's paying candidate is the conversion of mixed farming to five sheep-herding levels. No sea, no fish,
/// no pond. Its hands are exactly its places (16), so the crew works at the factor of one and every open place is filled, and
/// the worker tools (a tenth of a tool a staffed place) are priced with the structural upkeep: tools 216 a tool and straw 439 a
/// truss make the upkeep 30,000 a year. The prices are chosen so the real valuation gives the filed figures: `E` = -20,500
/// (mixed farming 3,998, five beekeepers about 1,002 each, the young one 491), and the five-sheep conversion leaves +1,500
/// (five herding levels about 5,200 each from the heads' natural increase, the beekeepers unchanged), the best of the candidates.
#[expect(
    clippy::too_many_lines,
    reason = "The fixture builds the rules, the records, the herd and the prices of the filed farm together."
)]
fn filed_sheep_farm() -> (Rules, EconomyState, LandCounts, Vec<u64>) {
    let (mut rules, mut state, land) = winter_march(|rules| {
        let authored = level_rules();
        let authored_farm = authored
            .buildings
            .iter()
            .find(|def| def.id == "farm")
            .unwrap();
        let sheep_herding = authored_farm
            .methods
            .iter()
            .find(|method| method.id == "sheep_herding")
            .unwrap()
            .clone();
        let herds = authored_farm.herds.clone();
        let sheep = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "sheep")
            .unwrap();
        rules.herd_species[sheep].births_pm_year = 216;
        rules.herd_species[sheep].deaths_pm_year = 80;
        rules
            .grazing
            .entry("pasture".into())
            .or_default()
            .insert("sheep".into(), 1000);
        // Honey is harvested in June: a beekeeper with no paydays earns half of a mature one over the forecast year.
        rules
            .seasons
            .insert("honey".into(), vec![0, 0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0]);
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        def.herds = herds;
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 4214)]);
        def.methods[1] = sheep_herding;
        let mut bee = def.methods[0].clone();
        bee.id = "bee".into();
        bee.size_units = 1;
        bee.resource = "none".into();
        bee.suitability = "none".into();
        bee.grows = true;
        bee.jobs[0].places = 1;
        bee.made_by.clear();
        bee.score_share_pm.clear();
        bee.annual_output = BTreeMap::from([("honey".into(), 1)]);
        def.methods[2] = bee;
        for output in def.methods[3].annual_output.values_mut() {
            *output = 0;
        }
        for method in &mut def.methods {
            method.gear_annual_milli.clear();
        }
    });
    // Tools are the only structural upkeep, as in the other filed 15-unit cases.
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        cost.timber = 0;
        cost.wood = 0;
        cost.clay = 0;
        cost.stone = 0;
        cost.cut_stone = 0;
        cost.lime = 0;
    }
    let mut records = vec![level(0, 0, Some("pasture"), 13)];
    for number in 1..=5 {
        records.push(level(number, 2, None, 13));
    }
    records.push(level(6, 2, None, 0));
    records.push(level(7, 2, None, 13));
    records.last_mut().unwrap().paused = true;
    farm_with(&rules, &mut state, records);
    for pop in &mut state.places[0].pops {
        pop.kind = "peasant".into();
    }
    let mut entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers: 16,
        ..crate::Employment::default()
    };
    entry.jobs.insert("peasant_labour".into(), 16);
    state.places[0].pops[0].workers = 16;
    state.places[0].pops[0].employment[0] = entry.clone();
    let farm = &mut state.places[0].buildings[0];
    farm.employment[0] = entry;
    farm.units = 15;
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    farm.herds.fill(0);
    // 750 held sheep fill the room of five sheep-herding levels (150 each) but not of four (600) or of the three the unused units hold.
    farm.herds[sheep] = 750;
    let mut prices = vec![0_u64; rules.goods.len()];
    let at = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    prices[at("honey")] = 1024;
    prices[at("sheep")] = 257;
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("tools", 1) > 0 {
            prices[index] = 216;
        }
        if good.category_supplied("straw", 1) > 0 {
            prices[index] = 439;
        }
        if ["stone", "wood"]
            .iter()
            .any(|class| good.category_supplied(class, 1) > 0)
        {
            prices[index] = 1_000_000_000;
        }
    }
    (rules, state, land, prices)
}

#[test]
fn a_change_that_pays_is_the_filed_five_sheep_conversion_and_the_look_saves_that_move() {
    // §5, a change pays, exactly: the standing mixed farm loses (E < 0); a candidate of the look, switching mixed farming to
    // five sheep-herding levels on its pasture and the held sheep, pays (E* >= 0), so there is no downsize and the look's
    // ordinary move stands. The look is run on that farm (no sea, no fish, no pond; the lower-earning beekeeper is a young
    // one), and the saved ordinary move IS the five-sheep-level conversion: its target, its source and its count.
    let (e, best, plan, rules, _, _, _, answer) = fifteen_decision(filed_sheep_farm(), 1, 0);
    // The filed figures, from the real valuation: the standing farm earns -20,500 (`E` < 0), and the conversion's own after-state
    // earns +1,500, the best any candidate leaves, so `E*` = +1,500 >= 0 and nothing is downsized.
    assert_eq!(e, BigInt::from(-20_500));
    assert_eq!(best, Some(BigInt::from(1_500)));
    let (target, sources, count, own_after) = answer.expect("the look chose a move");
    assert_eq!(own_after, BigInt::from(1_500));
    assert!(!downsize::plans_downsize(&e, best.as_ref()));
    let plan = plan.expect("the ordinary move is saved");
    assert_eq!(plan.downsize, None);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    assert_eq!(def.methods[plan.target as usize].id, "sheep_herding");
    assert_eq!(
        plan.sources
            .iter()
            .map(|source| source.number)
            .collect::<Vec<_>>(),
        [0]
    );
    assert_eq!(
        def.methods[plan.sources[0].method as usize].id,
        "mixed_farming"
    );
    assert_eq!(plan.grounds.len(), 5);
    assert!(
        plan.grounds
            .iter()
            .all(|ground| ground.as_deref() == Some("pasture"))
    );
    // It is the move the look's own scoring chose, not one substituted for it.
    assert_eq!((target, sources, count), (plan.target as usize, vec![0], 5));
}

#[test]
fn the_filed_fifteen_unit_cases_run_through_the_real_look_the_saved_action_and_the_first() {
    // §5, 15 units, tools the only upkeep (30,000 a year): one 5-unit mixed-farming level of 700 oats, five beekeepers at 1,000,
    // one pond keeper at 500, one paused beekeeper, three unused units. `E` = 700 × the oats' price + 5,500 − 30,000.
    let farm = |sea| fifteen_unit_farm(5, true, true, sea);
    // Profitable as it stands: E >= 0, nothing planned, the unused units stay.
    let (e, _, plan, ..) = fifteen_decision(farm(false), 36, 0);
    assert_eq!(e, BigInt::from(700));
    assert!(plan.is_none());
    // Exactly nothing: E = 0 is still not a downsize (it must be below 0).
    let (e, _, plan, ..) = fifteen_decision(farm(false), 35, 0);
    assert_eq!(e, BigInt::from(0));
    assert!(plan.is_none());
    // The best change still loses: E* < 0, so the look saves the downsize in the filed order (the paused level, then the
    // poorest working one: the pond keeper), and the next 1st applies it.
    let (e, best, plan, rules, mut state, land, prices, _) = fifteen_decision(farm(false), 10, 0);
    assert_eq!(e, BigInt::from(-17_500));
    assert!(best.is_some_and(|best| best.sign() == num_bigint::Sign::Minus));
    let plan = plan.expect("the downsize");
    assert_eq!(plan.downsize, Some(vec![7, 6]));
    let before = state.places[0].buildings[0].records_version;
    first_of_december(&rules, &mut state, &land, &prices);
    let farm = &state.places[0].buildings[0];
    // Ten units, all used (the 5-unit level and five beekeepers), a 5-unit ruin, the version raised, the pond keeper gone.
    assert_eq!(farm.units, 10);
    assert_eq!(farm.level_records.len(), 6);
    assert!(
        farm.level_records
            .iter()
            .all(|record| record.method != 2 && !record.paused)
    );
    assert_eq!(farm.records_version, before + 1);
    assert_eq!(farm.condition.ruins.len(), 1);
    assert_eq!(farm.condition.ruins[0].units, 5);
    let def = definition(&rules, farm).unwrap();
    assert_eq!(free_capacity(def, farm).unwrap(), 0);
    // A record larger than needed: seven beekeepers, none paused, mixed farming at 700 a unit the poorest per unit. E = -19,500
    // and the look's best candidate still loses; the order is the three unused units, then the whole 5-unit level: ten units
    // stand, seven used and three unused, and there is a 5-unit ruin.
    let (e, best, plan, rules, mut state, land, prices, _) =
        fifteen_decision(fifteen_unit_farm(7, false, false, false), 5, 0);
    assert_eq!(e, BigInt::from(-19_500));
    assert!(best.is_some_and(|best| best.sign() == num_bigint::Sign::Minus));
    assert_eq!(plan.expect("the downsize").downsize, Some(vec![0]));
    first_of_december(&rules, &mut state, &land, &prices);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 10);
    assert_eq!(farm.level_records.len(), 7);
    let def = definition(&rules, farm).unwrap();
    assert_eq!(free_capacity(def, farm).unwrap(), 3);
    assert_eq!(farm.condition.ruins[0].units, 5);
}
