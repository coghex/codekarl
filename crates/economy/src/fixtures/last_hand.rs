//! The last man of a pop, his work on a farm and the payday that hires him away.

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::fixtures::{add_building, sync_levels};
use crate::place_hiring::monthly::monthly_phase_traced;
use crate::{
    EconomyState, NearbyPlace, PlaceProductionLedger, PopState, ProductionLedger, Rules,
    daily_ledger, fixtures, level_job_pools, place_hiring, population, validate_wage_state,
};

pub const MAN: population::PersonCell = population::PersonCell {
    sex: population::Sex::Man,
    stage: population::Stage::Adult,
    childhood_mark: false,
};

pub fn people(pop: &mut PopState, men: u64) {
    pop.cells = population::Population::default();
    pop.cells.men.adults = men;
    pop.workers = men;
    pop.dependents = 0;
}

/// The monthly step of 1 March, which people of `old` may leave for `new`.
pub fn month(rules: &Rules, state: &mut EconomyState) -> Vec<daily_ledger::Segment> {
    let (goods, species) = (rules.goods.len(), rules.herd_species.len());
    let mut production = ProductionLedger::new(goods, species);
    let mut named = BTreeMap::new();
    for place in &state.places {
        let ledger = PlaceProductionLedger::new(&place.id, goods, species);
        production.places.push(ledger);
        production.intake_pm.push(vec![1000; place.pops.len()]);
        let nobody = vec![population::Population::default(); place.pops.len()];
        named.insert(place.id.clone(), nobody);
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let old = NearbyPlace {
        id: "old".into(),
        distance_m: 1,
    };
    let input = place_hiring::MonthlyInputs {
        date: Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
        named: &named,
        shelter: &BTreeMap::new(),
        nearby: &BTreeMap::from([("new".into(), vec![old])]),
        prices: &prices,
        quality: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
    };
    monthly_phase_traced(rules, state, &mut production, &input).unwrap()
}

/// On 30 June a man alone in slot 1 has worked the month at the farm of the peasants in slot 3, which has `oats` in store. At a price
/// of 1 the month has earned him 80; he is owed 20 besides, and has drawn 30 of the hundred. The labourers of slot 0, who are the first
/// in line for alms, those of slot 2 and those of the place `away` own nothing.
pub fn one_farm_hand(oats: u64) -> (Rules, EconomyState) {
    let mut rules = fixtures::rules();
    let good = fixtures::good(&rules, "oats");
    rules.goods[good].volume_ml = 1;
    let mut place = fixtures::place(&rules, 3);
    place.pops.push(place.pops[0].clone());
    for (pop, men) in place.pops.iter_mut().zip([2, 1, 2, 10]) {
        pop.kind = if men == 10 { "peasant" } else { "labourer" }.into();
        people(pop, men);
    }
    // He holds nothing, so his move keeps no copy of the whole place to undo it.
    place.pops[1].clothing_state.balance_tenths = 0;
    place.prices_milli.fill(1);
    let mut away = fixtures::place(&rules, 1);
    away.id = "away".into();
    people(&mut away.pops[0], 2);
    let farm = add_building(&rules, &mut place, "farm", 1);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let kind = kind.unwrap();
    let farm = &mut place.buildings[farm];
    farm.heir = Some(3);
    // With a level to work the farm is worth more than it owes.
    farm.method_levels.fill(0);
    let mixed = kind.methods.iter().position(|m| m.id == "mixed_farming");
    farm.method_levels[mixed.unwrap()] = 1;
    sync_levels(&rules, farm);
    farm.stock.fill(0);
    farm.stock[good] = oats;
    let pools = level_job_pools(kind, &vec![1; kind.methods.len()]).unwrap();
    farm.wage_offers = pools.into_iter().map(|pool| (pool.job.id, 0)).collect();
    farm.wage_offers.insert("peasant_labour".into(), 80);
    farm.wage_current.insert(1, 20);
    farm.workers_part.drawn.insert(1, 30);
    farm.workers_part.month_days = 30;
    let worked = &mut place.trade.worked_days_millionths;
    worked.insert((0, 1, "peasant_labour".into()), 30_000_000);
    let mut state = fixtures::world(vec![place, away]);
    let pops = state.places.iter_mut().flat_map(|place| &mut place.pops);
    for (id, pop) in (1..).zip(pops) {
        pop.id = ck_sim::pop_id(id);
    }
    state.next_pop_serial = 6;
    validate_wage_state(&rules, &state).unwrap();
    (rules, state)
}
