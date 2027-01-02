//! CK-686: wood and turf that nobody has room for stay stacked at their maker.

use super::*;
use crate::daily_production::{DrawSource, HoldSplit, debit_building};
use crate::fixtures::{
    fuel_stacks::{ledger, made, make, set_turf_levels, stack_rules, turf_farm},
    good,
};
use crate::spoilage::{daily_loss_with_stack, effective_rate, multiplier, spoil_place};

#[test]
fn only_a_makers_own_wood_and_turf_stay_and_only_when_no_one_has_room() {
    let rules = stack_rules();
    let (peat, brushwood) = (good(&rules, "peat"), good(&rules, "brushwood"));
    // The household has room for 200, so it ends the day as before.
    let (mut place, farm) = turf_farm(&rules, 1);
    place.pops[0].stock[peat] -= 200;
    let home = place.pops[0].stock[peat];
    assert_eq!(make(&rules, &mut place, farm, peat, 250), 0);
    assert_eq!(place.buildings[farm].stock[peat], 50);
    assert_eq!(place.pops[0].stock[peat], home + 200);
    // Turf the farm receives and has no room for is thrown away, and so is its own brushwood.
    let mut received = ledger(&rules, &place);
    settle_overflow(
        &rules,
        &food_plan::AlmsDay::default(),
        &mut place.pops,
        &mut place.buildings,
        farm,
        peat,
        &[(None, 70)],
        &mut place.counters,
        &mut received,
    )
    .unwrap();
    assert_eq!(
        (received.lost[peat], place.buildings[farm].stock[peat]),
        (70, 50)
    );
    place.counters.current.losses = 0;
    let room = make(&rules, &mut place.clone(), farm, brushwood, 0);
    assert_eq!(room, 0);
    assert!(make(&rules, &mut place, farm, brushwood, 100_000) > 0);
    assert_eq!(
        place.buildings[farm].stock[brushwood],
        made(&place, farm, brushwood)
    );
}

/// The loss of a day by the rule: the part within the limit at the building's rate, the rest at the rate of a stack.
fn expected(stock: u64, limit: u64, rate: u32, stack_rate: u32, carried: u128) -> (u64, u128) {
    let open = stock.saturating_sub(limit);
    let total = u128::from(stock - open) * u128::from(rate)
        + u128::from(open) * u128::from(stack_rate)
        + carried;
    (u64::try_from(total / 1_000_000).unwrap(), total % 1_000_000)
}

fn building_rate(rules: &Rules, building: &BuildingState, good: usize) -> u32 {
    let kind = rules
        .buildings
        .iter()
        .find(|b| b.id == building.kind)
        .unwrap();
    let item = &rules.goods[good];
    let factor = multiplier(&kind.spoil_pm, item).unwrap();
    effective_rate(item.spoil_ppm, factor, building.condition.value).unwrap()
}

fn spoil(rules: &Rules, place: &mut PlaceState) {
    spoil_place(rules, place, &mut contracts::ContractBook::default()).unwrap();
}

#[test]
fn a_stack_spoils_at_its_own_rate_day_by_day() {
    let rules = stack_rules();
    let peat = good(&rules, "peat");
    let key = u32::try_from(peat).unwrap();
    let (mut place, farm) = turf_farm(&rules, 1);
    place.buildings[farm].stock[peat] = 1050;
    let rate = building_rate(&rules, &place.buildings[farm], peat);
    let (mut stock, mut carried) = (1050, 0);
    for day in 1..=30 {
        spoil(&rules, &mut place);
        let (lost, left) = expected(stock, 50, rate, 1900, carried);
        (stock, carried) = (stock - lost, left);
        let building = &place.buildings[farm];
        assert_eq!(building.stock[peat], stock, "day {day}");
        assert_eq!(building.recipe_state.stock_spoilage.get(key), carried);
    }
    // About two in a thousand a day, where turf within the limit loses one in eighteen thousand.
    assert_eq!(stock, 995);
    assert_eq!(daily_loss_with_stack(5, (6, 1900), 0, rate), None);
}

#[test]
fn after_a_lost_level_the_stack_is_what_stands_above_the_new_limit() {
    let rules = stack_rules();
    let (peat, wood) = (good(&rules, "peat"), good(&rules, "hardwood"));
    let stack = |building: &BuildingState, good| {
        open_stack(&rules, building, good, 0, &LiveCaps).unwrap().0
    };
    let (mut place, farm) = turf_farm(&rules, 2);
    let building = &mut place.buildings[farm];
    building.stock[peat] = 200;
    assert_eq!(stack(building, peat), 100);
    set_turf_levels(&rules, building, 1);
    let split = HoldSplit::default();
    debit_building(building, peat, 30, split, DrawSource::Ordinary).unwrap();
    assert_eq!((building.stock[peat], stack(building, peat)), (170, 120));
    // Without a level that cuts turf nothing is a stack.
    let mut idle = building.clone();
    idle.method_levels.fill(0);
    assert_eq!(stack(&idle, peat), 0);

    // A wright makes no wood, so all it holds above its limit spoils at the ordinary rate. Nothing is trimmed.
    let mut shop = craft_workshop(&rules, 1, "wright", 1, Some("gaelic".into())).unwrap();
    shop.stock[wood] = 50_000;
    assert!(building_good_cap(&rules, &shop, wood).unwrap() < 50_000);
    assert_eq!(stack(&shop, wood), 0);
    let rate = building_rate(&rules, &shop, wood);
    place.pops[0].employment.push(Employment::default());
    place.buildings.push(shop);
    spoil(&rules, &mut place);
    assert_eq!(place.buildings[farm].stock[peat], 170);
    let lost = 50_000 * u64::from(rate) / 1_000_000;
    assert_eq!(place.buildings.last().unwrap().stock[wood], 50_000 - lost);
}

#[test]
fn a_sale_takes_the_stack_before_the_months_make_and_wages_may_be_paid_from_it() {
    let rules = stack_rules();
    let peat = good(&rules, "peat");
    let (mut place, farm) = turf_farm(&rules, 1);
    make(&rules, &mut place, farm, peat, 300);
    let building = &mut place.buildings[farm];
    let split = HoldSplit::default();
    debit_building(building, peat, 240, split, DrawSource::Ordinary).unwrap();
    assert_eq!((building.stock[peat], made(&place, farm, peat)), (60, 50));
    let building = &mut place.buildings[farm];
    debit_building(building, peat, 30, split, DrawSource::Ordinary).unwrap();
    assert_eq!((building.stock[peat], made(&place, farm, peat)), (30, 30));

    // Arrears worth 40 loads, no output of the month: they are paid from the stack.
    let (mut place, farm) = turf_farm(&rules, 1);
    place.pops[0].stock.fill(0);
    let building = &mut place.buildings[farm];
    building.stock.fill(0);
    building.stock[peat] = 300;
    building.wage_arrears = BTreeMap::from([(0, 40 * place.prices_milli[peat])]);
    let kind = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let none = vec![0; rules.goods.len()];
    let paid = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        kind,
        1,
        &none,
        &[],
        30,
        &[0],
    )
    .unwrap();
    assert!(paid.is_empty());
    assert_eq!((building.stock[peat], place.pops[0].stock[peat]), (260, 40));
}

#[test]
fn a_stacks_rate_is_at_least_the_ordinary_one() {
    let mut rules = fixtures::shipped();
    let rate = |id| rules.goods[good(&rules, id)].stack_spoil_ppm;
    assert_eq!((rate("hardwood"), rate("peat")), (Some(1100), Some(1900)));
    assert_eq!(
        rules
            .goods
            .iter()
            .filter(|g| g.stack_spoil_ppm.is_some())
            .count(),
        2
    );
    let peat = good(&rules, "peat");
    for (wrong, right) in [(54, 55), (1_000_001, 1_000_000)] {
        rules.goods[peat].stack_spoil_ppm = Some(wrong);
        assert!(rules.validate("fixture").is_err());
        rules.goods[peat].stack_spoil_ppm = Some(right);
        rules.validate("fixture").unwrap();
    }
}
