//! Shared test fixtures and assertion helpers for downsize evaluation and settlement.

use super::*;

pub(super) fn figure(number: u32, size: u32, earnings: i64) -> RecordFigure {
    RecordFigure {
        number,
        size,
        earnings: BigInt::from(earnings),
        made: BTreeMap::new(),
        used: BTreeMap::new(),
    }
}

/// The spec's 15-unit farm: one 5-unit mixed-farming level (record 0), `bees` 1-unit beekeeping levels (records 1..) and
/// room left unused. The last beekeeping record is paused when `paused` is set.
pub(super) fn farm(bees: u32, paused: bool, units: u32) -> (Rules, PlaceState, usize) {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    place.buildings[farm].method_levels = vec![0; def.methods.len()];
    place.buildings[farm].method_levels[method("mixed_farming")] = 1;
    place.buildings[farm].method_levels[method("beekeeping")] = bees;
    place.buildings[farm].units = units;
    place.buildings[farm].condition.value = 90_000;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    if paused {
        place.buildings[farm]
            .level_records
            .last_mut()
            .unwrap()
            .paused = true;
    }
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    (rules, place, farm)
}

/// Wants far above anything the fixtures make, so output is valued at its price.
pub(super) fn ample(rules: &Rules) -> Wanted {
    let goods = rules.goods.len();
    Wanted {
        goods: vec![Fraction::integer(10_u128.pow(15)); goods],
        jobs: vec![Fraction::integer(0); goods],
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: crate::fresh_food::FreshWants::default(),
    }
}

pub(super) fn prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

pub(super) fn framed<'a>(
    rules: &'a Rules,
    place: &'a PlaceState,
    prices: &'a [u64],
    want: &'a Wanted,
    quality: &'a crate::FarmlandQuality,
    owners: &'a [u64],
) -> Frame<'a> {
    Frame {
        rules,
        place,
        prices,
        want,
        month: 1,
        quality,
        owners,
        salting: None,
    }
}

pub(super) fn total_of(frame: &Frame<'_>, building: &BuildingState) -> BigInt {
    earnings(frame, building, &building.herds).unwrap().total
}

pub(super) fn priced(rules: &Rules, set: &[(&str, u64)]) -> Vec<u64> {
    let mut prices = vec![0_u64; rules.goods.len()];
    for (id, price) in set {
        let at = rules.goods.iter().position(|good| good.id == *id).unwrap();
        prices[at] = *price;
    }
    prices
}

/// The review's cow farm and its variants: cattle herding (record 0, 25 cows), two-place milking (1), cheese (2), then `more`
/// methods in the order given, each one level. Owners' own labour, no gear.
pub(super) fn cow_farm(more: &[&str], cheese: u32) -> (Rules, PlaceState, usize) {
    let units = 3 + u32::try_from(more.len()).unwrap() + cheese.saturating_sub(1);
    let (mut rules, mut place, farm) = farm(0, false, units);
    crate::fixtures::without_byproducts(&mut rules);
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("sheep".into(), 1000);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let index = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[index("cattle_herding")] = 1;
    building.method_levels[index("milking")] = 1;
    building.method_levels[index("cheese_making")] = cheese;
    for id in more {
        building.method_levels[index(id)] += 1;
    }
    crate::tests::sync_levels(&rules, building);
    building.level_records[0].ground = Some("pasture".into());
    building.herds = vec![0; rules.herd_species.len()];
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    building.herds[cattle] = 25;
    for entry in &mut building.employment {
        entry.jobs.insert("peasant_labour".into(), 50);
    }
    (rules, place, farm)
}

pub(super) fn salt_priced(rules: &Rules, set: &[(&str, u64)], salt: u64) -> Vec<u64> {
    let mut prices = priced(rules, set);
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("salt", 1) > 0 {
            prices[index] = salt;
        }
    }
    prices
}

pub(super) fn ident(records: usize) -> Vec<u32> {
    (0..u32::try_from(records).unwrap()).collect()
}

pub(super) fn flows(records: usize) -> Vec<BTreeMap<usize, R>> {
    vec![BTreeMap::new(); records]
}

pub(super) fn milks(rules: &Rules) -> (usize, usize, usize) {
    let at = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    (at("cow_milk"), at("sheep_milk"), at("buttermilk"))
}

pub(super) fn need(units: i64, quality: &[(&str, u64)], byproducts: Vec<(usize, R)>) -> ClassNeed {
    ClassNeed {
        class: "milk".into(),
        units: R::from_integer(units.into()),
        quality: quality
            .iter()
            .map(|(id, pm)| ((*id).to_owned(), *pm))
            .collect(),
        byproducts,
    }
}

pub(super) fn figures_full(
    rules: &Rules,
    place: &PlaceState,
    farm: usize,
    prices: &[u64],
    want: &Wanted,
) -> Vec<RecordFigure> {
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let frame = framed(rules, place, prices, want, &quality, &[1000, 1000]);
    let building = &place.buildings[farm];
    earnings(&frame, building, &building.herds).unwrap().figures
}

pub(super) fn by_number(figures: &[RecordFigure], number: u32) -> &RecordFigure {
    figures.iter().find(|item| item.number == number).unwrap()
}

pub(super) fn good_at(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

pub(super) fn whole(value: i64) -> R {
    R::from_integer(value.into())
}

pub(super) fn net(credit: &[BigInt], debit: &[BigInt]) -> BigInt {
    credit.iter().fold(BigInt::from(0), |sum, item| sum + item)
        - debit.iter().fold(BigInt::from(0), |sum, item| sum + item)
}
