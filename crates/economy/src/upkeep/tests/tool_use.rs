//! Tools for days and months whose wear rounds to nothing, and the wool of a shearing month (CK-778).

use super::*;

struct Farm {
    rules: Rules,
    building: BuildingState,
    prices: Vec<u64>,
    iron: usize,
}

/// A farm of two levels with this much iron, in thousandths, on good or bare ground, with stone and hardwood in its store.
fn farm(iron_milli: u64, local: bool) -> Farm {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    place.buildings[index].method_levels[0] = 2;
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let mut building = place.buildings.remove(index);
    for id in ["stone", "hardwood"] {
        building.stock[crate::fixtures::good(&rules, id)] = 5;
    }
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), iron_milli);
    if local {
        building.local_tools = crate::fixtures::BOTH;
    }
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let mut prices = vec![1000; rules.goods.len()];
    prices[iron] = 100_000;
    Farm {
        rules,
        building,
        prices,
        iron,
    }
}

/// The factors of a day with these needs and working levels, and the thousandths of iron that it takes.
fn day(
    farm: &Farm,
    needs: &[u64],
    working: &[bool],
    output: u64,
    iron_first: bool,
) -> (Vec<ExactRatio>, u64) {
    let mut building = farm.building.clone();
    let nothing = vec![0; farm.rules.goods.len()];
    let locks = vec![crate::daily_production::HoldSplit::default(); farm.rules.goods.len()];
    let got = allocate_building_production_tools(
        &farm.rules,
        &mut building,
        &ProductionToolRequest {
            prices: &farm.prices,
            reserved: &nothing,
            reserved_pantry: &nothing,
            locks: &locks,
            needs_milli: needs,
            output_value_milli: &ExactRatio::from(output),
            working,
            iron_first,
        },
    )
    .unwrap();
    assert_eq!(got.opened, nothing);
    assert_eq!(building.stock, farm.building.stock);
    for (row, &need) in got.levels.iter().zip(needs) {
        assert_eq!(
            &row.iron + &row.pairs + &row.missing,
            q(i64::try_from(need).unwrap(), 1000)
        );
    }
    let left = |building: &BuildingState| {
        let pantry = &building.recipe_state.pantry_milli;
        pantry.get("iron_tools").copied().unwrap_or(0)
    };
    let factors = got.effective.into_iter().map(|row| row.factor).collect();
    (factors, left(&farm.building) - left(&building))
}

/// The factors of a month with the same needs, and the thousandths of iron that it takes.
fn month(
    farm: &Farm,
    needs: &[u64],
    uses: &ToolUse,
    output: u64,
    month: u8,
) -> (Vec<ExactRatio>, u64) {
    let mut building = farm.building.clone();
    let needs = needs
        .iter()
        .enumerate()
        .map(|(level, &milli)| Need {
            level,
            class: "tools".into(),
            amount: q(i64::try_from(milli).unwrap(), 1000),
        })
        .collect::<Vec<_>>();
    let gross = [ExactRatio::from(output), ExactRatio::ZERO];
    let got = forecast_month_upkeep(
        &farm.rules,
        &farm.prices,
        &mut building,
        &needs,
        &gross,
        uses,
        month,
    )
    .unwrap();
    assert_eq!(got.factors, got.tools);
    assert_eq!(building.stock, farm.building.stock);
    assert_eq!(
        got.costs.iter().cloned().sum::<ExactRatio>(),
        ExactRatio::ZERO
    );
    let left = |building: &BuildingState| {
        let pantry = &building.recipe_state.pantry_milli;
        pantry.get("iron_tools").copied().unwrap_or(0)
    };
    (got.tools, left(&farm.building) - left(&building))
}

/// These levels at work, with no shearing and no cutters.
fn at_work(working: &[bool]) -> ToolUse {
    let mut uses = idle();
    uses.working = working.to_vec();
    uses
}

#[test]
fn a_day_of_no_wear_has_the_tools_of_a_day_of_wear_in_play_and_in_the_forecast() {
    let (full, seven, three, half) = (q(1, 1), q(7, 8), q(3, 4), q(1, 2));
    // Iron in thousandths, the ground, the needs, the levels at work, the factors and the iron taken.
    for (iron, local, needs, working, factors, taken) in [
        // Without iron the ground decides, and what the store holds of stone and wood does not.
        (0, true, [0, 0], [true, true], [&three, &three], 0),
        (0, false, [0, 0], [true, true], [&half, &half], 0),
        (0, true, [4, 0], [true, true], [&three, &three], 0),
        (0, false, [4, 0], [true, true], [&half, &half], 0),
        // A level that wears nothing at all, or stands idle, is at full speed.
        (0, false, [0, 0], [false, false], [&full, &full], 0),
        (0, false, [4, 0], [true, false], [&half, &full], 0),
        // With iron the trial takes none of it.
        (9, true, [0, 0], [true, true], [&full, &full], 0),
        (9, false, [4, 0], [true, true], [&full, &full], 4),
        // Half the iron.
        (2, true, [4, 0], [true, false], [&seven, &full], 2),
        (2, false, [4, 0], [true, false], [&three, &full], 2),
        (1, true, [0, 0], [true, true], [&seven, &seven], 0),
        (1, false, [0, 0], [true, true], [&three, &three], 0),
    ] {
        let farm = farm(iron, local);
        let expected = (factors.map(Clone::clone).to_vec(), taken);
        let uses = at_work(&working);
        assert_eq!(day(&farm, &needs, &working, 1_000_000, false), expected);
        assert_eq!(month(&farm, &needs, &uses, 1_000_000, 3), expected);
    }
}

#[test]
fn cheap_output_leaves_the_iron_and_a_day_of_no_wear_follows_the_draw() {
    let farm = farm(1000, true);
    let uses = at_work(&[true, true]);
    // Four thousandths of iron cost 400: the choice turns where a quarter of the output is worth as much.
    for (output, factor, taken) in [(1600, q(1, 1), 4), (1599, q(3, 4), 0), (0, q(3, 4), 0)] {
        // The trial would ask for five thousandths, and so would leave the iron for the first output too.
        let expected = (vec![factor.clone(), factor], taken);
        assert_eq!(day(&farm, &[4, 0], &[true, true], output, false), expected);
        assert_eq!(month(&farm, &[4, 0], &uses, output, 3), expected);
    }
    // Iron comes first in a month when a level shears, whatever the day's output.
    assert_eq!(
        day(&farm, &[4, 0], &[true, true], 0, true),
        (vec![q(1, 1); 2], 4)
    );
    assert!(farm.rules.goods[farm.iron].category_supplied("tools", 1) > 0);
}

#[test]
fn a_level_shears_in_june_while_somebody_works_there() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let at = |id: &str| {
        definition
            .methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    for method in [at("mixed_farming"), at("shearing")] {
        place.buildings[index].method_levels[method] = 1;
    }
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let building = &mut place.buildings[index];
    let uses = |building: &BuildingState, days: i64| {
        let pools = crate::building_job_pools(definition, building).unwrap();
        let staffed = vec![q(days, 1); pools.len()];
        ToolUse::forecast(&rules, definition, building, &pools, &staffed).unwrap()
    };
    let busy = uses(building, 1);
    assert_eq!(busy.working, [true, true]);
    assert!((1..=12).all(|month| busy.shears_in(month) == (month == 6)));
    let idle = uses(building, 0);
    assert_eq!(idle.working, [false, false]);
    assert!(!idle.shears_in(6));
    for record in &mut building.level_records {
        record.paused = record.method as usize == at("shearing");
    }
    assert!(!uses(building, 1).shears_in(6));
}
