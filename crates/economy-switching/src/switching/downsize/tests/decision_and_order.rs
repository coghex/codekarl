//! Tests for downsize rounding, decision threshold, removal order, and save roundtrips.

use super::*;

fn date() -> Date {
    Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    }
}

fn settle(rules: &Rules, place: &mut PlaceState, farm: usize, order: &[u32]) {
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let mut book = crate::contracts::ContractBook::default();
    crate::structural_losses::settle_lost_units(
        rules,
        place,
        farm,
        date(),
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut book,
        Some(order),
    )
    .unwrap();
}

#[test]
fn rounding_goes_half_away_from_zero() {
    let q = |n: i64, d: i64| round_half_away(&R::new(n.into(), d.into()));
    assert_eq!(q(5, 2), BigInt::from(3));
    assert_eq!(q(-5, 2), BigInt::from(-3));
    assert_eq!(q(7, 3), BigInt::from(2));
    assert_eq!(q(-7, 3), BigInt::from(-2));
    assert_eq!(q(1, 2), BigInt::from(1));
    assert_eq!(q(-1, 2), BigInt::from(-1));
    assert_eq!(q(0, 5), BigInt::from(0));
}

#[test]
fn a_downsize_needs_the_building_and_its_best_change_both_below_nothing() {
    let money = BigInt::from;
    // Profitable as it stands, and at exactly nothing (§5): no downsize.
    assert!(!plans_downsize(&money(500), None));
    assert!(!plans_downsize(&money(0), None));
    // A change pays (+1,500): the look's ordinary move stands.
    assert!(!plans_downsize(&money(-20_500), Some(&money(1_500))));
    assert!(!plans_downsize(&money(-20_500), Some(&money(0))));
    // The best change still loses (-1,500), or the look built none: downsize.
    assert!(plans_downsize(&money(-20_500), Some(&money(-1_500))));
    assert!(plans_downsize(&money(-20_500), None));
}

#[test]
fn the_order_takes_unused_units_then_paused_records_then_the_poorest_per_unit() {
    // 15 units: a 5-unit level (4,000), six beekeepers (one at 500), one paused beekeeper and 3 unused units.
    let (rules, place, farm) = farm(7, true, 15);
    let building = &place.buildings[farm];
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let mut figures = vec![figure(0, 5, 5_000)];
    figures.extend((1..=6).map(|number| figure(number, 1, 1_000)));
    figures[3] = figure(3, 1, 500);
    assert_eq!(removal_order(def, building, &figures), [7, 3]);
    // Equal per unit: the highest-numbered goes first.
    figures[3] = figure(3, 1, 1_000);
    assert_eq!(removal_order(def, building, &figures), [7, 6]);
}

#[test]
fn a_record_larger_than_needed_goes_whole_and_leaves_its_surplus_unused() {
    // Seven beekeepers at 1,000 and mixed farming at 800 a unit: the 5-unit level is the poorest per unit.
    let (rules, mut place, farm) = farm(7, false, 15);
    let def = crate::staffed_production::definition(&rules, &place.buildings[farm]).unwrap();
    let mut figures = vec![figure(0, 5, 4_000)];
    figures.extend((1..=7).map(|number| figure(number, 1, 1_000)));
    let order = removal_order(def, &place.buildings[farm], &figures);
    assert_eq!(order, [0]);
    let before = place.buildings[farm].records_version;
    let condition = place.buildings[farm].condition.value;
    settle(&rules, &mut place, farm, &order);
    let building = &place.buildings[farm];
    assert_eq!(building.units, 10);
    assert_eq!(building.level_records.len(), 7);
    assert!(
        building
            .level_records
            .iter()
            .all(|record| record.method != 0)
    );
    assert_eq!(building.records_version, before + 1);
    assert_eq!(building.condition.value, condition);
    assert_eq!(building.condition.ruins.len(), 1);
    assert_eq!(building.condition.ruins[0].units, 5);
    assert!(!building.condition.ruins_only);
}

#[test]
fn a_downsize_takes_the_unused_units_then_the_ordered_records_and_a_ruin() {
    let (rules, mut place, farm) = farm(7, true, 15);
    // The order the look saved: the paused record, then the poorest working beekeeper.
    settle(&rules, &mut place, farm, &[7, 3]);
    let building = &place.buildings[farm];
    assert_eq!(building.units, 10);
    let numbers = building.level_records.len();
    assert_eq!(numbers, 6);
    assert_eq!(building.condition.ruins.len(), 1);
    assert_eq!(building.condition.ruins[0].units, 5);
    // Every remaining unit is used: five of mixed farming and five beekeepers.
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let used = building
        .level_records
        .iter()
        .map(|record| def.methods[record.method as usize].size_units)
        .sum::<u32>();
    assert_eq!(used, 10);
}

#[test]
fn a_small_building_loses_all_its_units() {
    let (rules, mut place, farm) = farm(0, false, 5);
    settle(&rules, &mut place, farm, &[0]);
    let building = &place.buildings[farm];
    assert_eq!(building.units, 0);
    assert!(building.level_records.is_empty());
    assert!(building.condition.ruins_only);
}

#[test]
fn the_saved_order_is_applied_as_it_stands() {
    // Records 7 and 9 both work at the look; 7 is the lower earner and is saved. Pausing 9 afterwards leaves the order alone.
    let (rules, mut place, farm) = farm(3, false, 8);
    let building = &mut place.buildings[farm];
    building.level_records[3].paused = true;
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let sizes = building
        .level_records
        .iter()
        .map(|record| {
            (
                record.number,
                def.methods[record.method as usize].size_units,
            )
        })
        .collect::<Vec<_>>();
    let plan = crate::building_condition::plan_downsize(8, &sizes, &[3, 1, 2, 0])
        .unwrap()
        .unwrap();
    // 8 units, all used (5 + 3): three single units and then the 5-unit level reach the five lost, in the saved order.
    assert_eq!(plan.lost_units, 5);
    assert_eq!(plan.removed_records, [3, 1, 2, 0]);
    assert_eq!(plan.free_units, 3);
}

#[test]
fn a_plan_that_a_change_would_rescue_is_judged_on_one_demand_snapshot() {
    // One mature level in a building with room to open one more, wants capped at 1.5 levels' output. Standing: all sold.
    // Opened: only the capped part sells. Both are valued against the same wants, which leave the building out.
    let (mut rules, place, farm) = farm(0, false, 10);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 800)]);
    def.methods[0].gear_annual_milli.clear();
    let prices_base = prices(&rules);
    let owners = [1000, 1000];
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let quality = rules.fertility_reference_pm;
    let def = crate::staffed_production::definition(&rules, &place.buildings[farm]).unwrap();
    let upkeep = structural_upkeep(&rules, def, &place.buildings[farm], &prices_base).unwrap();
    let standing = place.buildings[farm].clone();
    let mut opened = standing.clone();
    let mut second = opened.level_records[0].clone();
    second.number = 1;
    opened.level_records.push(second);
    opened.method_levels[0] = 2;
    opened.levels = 2;
    // The level's yearly oats, read from how the figure moves with the oats price.
    let at = |price: u64, cap: u128, state: &BuildingState| {
        let mut prices = prices_base.clone();
        prices[oats] = price;
        let mut want = ample(&rules);
        want.goods[oats] = Fraction::integer(cap);
        let frame = Frame {
            rules: &rules,
            place: &place,
            prices: &prices,
            want: &want,
            month: 1,
            quality: &crate::FarmlandQuality::uniform(quality),
            owners: &owners,
            salting: None,
        };
        total_of(&frame, state)
    };
    let big = 10_u64.pow(6);
    let rise = at(2 * big, 10_u128.pow(12), &standing) - at(big, 10_u128.pow(12), &standing);
    let per_oat = R::new(rise, BigInt::from(big));
    assert!(per_oat.is_pos(), "the fixture level makes oats");
    let q = per_oat; // oats a level makes in the year
    // The filed case scaled: a level makes 560 where the filed one makes 8, and the wants are 700 where it has 10 (five
    // quarters of a level), so a second level adds only a quarter of a level's output to what sells.
    assert_eq!(q, R::from_integer(560.into()));
    let cap = 700_u128;
    // Find a price at which the standing building loses and the opened one pays, on the same cap.
    let mut found = None;
    let mut price = 1_u64;
    while price < 10_u64.pow(9) {
        let alone = at(price, cap, &standing);
        let more = at(price, cap, &opened);
        if alone.is_neg() && more.is_pos() {
            found = Some((alone, more));
            break;
        }
        price += price / 8 + 1;
    }
    let (alone, more) = found.expect("a price exists where only the opened building pays");
    assert!(upkeep.is_pos());
    // E < 0 and E* > 0 on one snapshot: no downsize.
    assert!(!plans_downsize(&alone, Some(&more)));
    // Both states are valued on the 700 cap: the opened one sells 140 more oats than the 560 the standing one sells.
    assert_eq!(
        more.clone() - &alone,
        BigInt::from(140) * BigInt::from(price)
    );
    // Judged against a cap that already counts the standing output (the ordinary move's marginal cap) it would lose.
    let marginal = at(
        price,
        cap - u128::try_from(q.floor().to_integer()).unwrap(),
        &opened,
    );
    assert!(marginal < more);
    // The ordinary move's marginal cap would count the oats the building already sells, and call the opening a loss.
    assert!(marginal.is_neg());
}

#[test]
fn the_saved_order_is_applied_after_a_pause_and_a_reload() {
    // 12 units: a 5-unit level, four beekeepers (records 1-4, each on its own ground) and 3 unused units.
    let (rules, mut place, farm) = farm(4, false, 12);
    for (index, record) in place.buildings[farm].level_records.iter_mut().enumerate() {
        record.ground = Some(format!("g{index}"));
    }
    let building = &place.buildings[farm];
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    // All four work at the look; record 3 earns least per unit, then record 1.
    let figures = [
        figure(0, 5, 5_000),
        figure(1, 1, 900),
        figure(2, 1, 1_000),
        figure(3, 1, 400),
        figure(4, 1, 1_100),
    ];
    let order = removal_order(def, building, &figures);
    assert_eq!(order, [3, 1]);
    let plan = crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: 0,
        grounds: Vec::new(),
        feeders: Vec::new(),
        downsize: Some(order),
    };
    let mut bytes = Vec::new();
    plan.encode(&mut bytes).unwrap();
    let reloaded = crate::PlannedMove::decode(&mut Reader::new(&bytes)).unwrap();
    // Before the 1st record 2 pauses (the version is unchanged). A fresh ranking would now take it first, then record 3.
    place.buildings[farm].level_records[2].paused = true;
    assert_eq!(
        reloaded.records_version,
        place.buildings[farm].records_version
    );
    settle(
        &rules,
        &mut place,
        farm,
        reloaded.downsize.as_deref().unwrap(),
    );
    let grounds = place.buildings[farm]
        .level_records
        .iter()
        .filter_map(|record| record.ground.clone())
        .collect::<Vec<_>>();
    // The saved records 3 and 1 went; the paused record 2 stays, as do 0 and 4.
    assert_eq!(grounds, ["g0", "g2", "g4"]);
    assert_eq!(place.buildings[farm].units, 7);
    assert!(place.buildings[farm].level_records[1].paused);
}

#[test]
fn a_planned_downsize_saves_and_reloads() {
    let plan = crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: 4,
        sources: Vec::new(),
        target: 0,
        grounds: Vec::new(),
        feeders: Vec::new(),
        downsize: Some(vec![7, 3]),
    };
    let mut bytes = Vec::new();
    plan.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(crate::PlannedMove::decode(&mut reader).unwrap(), plan);
}
