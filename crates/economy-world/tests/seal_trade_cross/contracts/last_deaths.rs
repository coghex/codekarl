//! A trader that dies out leaves the goods of its jobs to its estate.

use std::collections::BTreeMap;

use ck_sim::Canonical;

use crate::{
    EconomyState, Employment, Rules, SexCounts, fixtures,
    fixtures::death_hours::{
        adults, due_death, elders, inputs_for, place_with_people, rules, when,
    },
    place_hour::{Inputs, apply},
    population::Sex,
    trade_data::{Job, JobKind},
};

/// A trader pop of one elder with a trade job that gathers goods and three cattle, and another that holds one head on offer. A
/// herder of another pop keeps its herd, which has room for two.
fn waiting_trader() -> (Rules, EconomyState) {
    let mut rules = Rules {
        buildings: fixtures::herd_rules().buildings,
        ..rules()
    };
    for row in &mut rules.causes.work_risk {
        row.death_ppm_year = [0; 2];
        row.injury_ppm_year = [0; 2];
    }
    let rules = &rules;
    let mut place = due_death(rules, "trader", 1);
    let man = adults(Sex::Man, 1);
    let herder = place_with_people(rules, "herder", 2, man.clone(), &man);
    place.pops.extend(herder.pops);
    let farm = crate::swap_tests::cattle_farm(rules, &mut place, 8, &[]);
    place.buildings[farm].heir = Some(0);
    let mut conditions = crate::herd_condition::Conditions::default();
    conditions.begin(0);
    place.buildings[farm]
        .recipe_state
        .conditions
        .clone_from(&conditions);
    let employment = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 1, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[farm].employment[1] = employment.clone();
    place.pops[1].employment[farm] = employment;
    place.trade.vehicles.push(crate::trade_data::Vehicle {
        free: false,
        ..crate::trade_data::Vehicle::given(rules, (1, 0, 0), |_| true).unwrap()
    });
    let made = when(6).hours();
    let mut animals = vec![0; rules.herd_species.len()];
    animals[0] = 1;
    let held = Job {
        number: 2,
        pop: 0,
        kind: JobKind::Held {
            origin: animals.clone(),
        },
        made,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: animals.clone(),
        fleece: BTreeMap::new(),
        conditions,
        hands: None,
        given_up: Some(made),
    };
    animals[0] = 3;
    let mut stock = vec![0; rules.goods.len()];
    stock[fixtures::good(rules, "oats")] = 5;
    let mut plan = crate::expedition_tests::the_plan(rules, 6, 5);
    plan.supplies.clone_from(&stock);
    plan.cargo.fill(0);
    plan.cargo[fixtures::good(rules, "cattle")] = 3;
    let waiting = Job {
        number: 1,
        kind: JobKind::Trade {
            plan: Box::new(plan),
        },
        need_goods: stock.clone(),
        need_animals: animals.clone(),
        stock,
        animals,
        given_up: None,
        ..held.clone()
    };
    place.trade.jobs = vec![waiting, held];
    let oats = u32::try_from(fixtures::good(rules, "oats")).unwrap();
    let mut age = crate::spoilage::Ages::default();
    age.set(oats, 400_000);
    place.trade.job_spoilage.insert(1, age);
    place.pops[0].consumption.stock_spoilage.set(oats, 600_000);
    let market = place_with_people(rules, "market", 3, elders(2), &elders(2));
    let mut state = fixtures::world(vec![place, market]);
    state.trade.jobs = 2;
    state.next_pop_serial = 4;
    crate::initialize_supper(rules, &mut state, when(14).hours()).unwrap();
    crate::validate_supper_state_at(rules, &state, when(14).hours()).unwrap();
    crate::validate_trade_state_at(rules, &state, when(14).hours()).unwrap();
    (rules.clone(), state)
}

/// The jobs of a trader that died out at 14:00 are part of its estate, and the state still loads and reaches supper.
fn assert_jobs_joined_the_estate(rules: &Rules, before: &EconomyState, after: &EconomyState) {
    let oats = fixtures::good(rules, "oats");
    let key = u32::try_from(oats).unwrap();
    let place = &after.places[0];
    assert_eq!(place.pops[0].workers + place.pops[0].dependents, 0);
    assert!(place.trade.jobs.is_empty(), "the unstarted jobs ended");
    assert!(place.trade.job_spoilage.is_empty());
    assert!(place.trade.vehicles[0].free);
    assert_eq!(place.buildings[0].herds[0], 10);
    // Two of the four head found no room.
    let mut expected = ck_economy::internal::total_stored_goods(rules, &before.places[0]).unwrap();
    expected[oats] += 5;
    for yielded in &rules.herd_species[0].yields {
        expected[fixtures::good(rules, &yielded.good)] += 2 * yielded.units;
    }
    assert_eq!(
        ck_economy::internal::total_stored_goods(rules, place).unwrap(),
        expected
    );
    let personal = &after.contracts.estates[&place.pops[0].id].personal;
    for (good, units) in expected.into_iter().enumerate() {
        let good = u32::try_from(good).unwrap();
        assert_eq!(personal.get(&good).copied().unwrap_or(0), units);
    }
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 1_000_000);
    let loaded = EconomyState::from_bytes(&after.to_bytes().unwrap()).unwrap();
    crate::validate_trade_state_at(rules, &loaded, when(15).hours()).unwrap();
    crate::validate_supper_state_at(rules, &loaded, when(15).hours()).unwrap();
}

#[test]
fn an_unnamed_last_death_puts_the_traders_jobs_in_its_estate() {
    let (rules, before) = waiting_trader();
    let (named, temperature) = inputs_for(&before.places);
    let mut after = before.clone();
    apply(
        &rules,
        &mut after,
        &Inputs {
            quality: &BTreeMap::new(),
            named: &named,
            temperature: &temperature,
            seed: 42,
            when: when(14),
        },
    )
    .unwrap();
    assert_jobs_joined_the_estate(&rules, &before, &after);
}

#[test]
fn a_named_last_death_puts_the_traders_jobs_in_its_estate_until_it_is_undone() {
    let (rules, before) = waiting_trader();
    let mut state = before.clone();
    let mut person = crate::population::PersonCell {
        sex: Sex::Man,
        stage: crate::population::Stage::Adult,
        childhood_mark: false,
    };
    assert!(
        state
            .remove_character_head_named_with_rules("trader", 0, person, "age", &rules)
            .is_err()
    );
    assert_eq!(state, before);
    person.stage = crate::population::Stage::Elder;
    let undo = state
        .remove_character_head_named_with_rules("trader", 0, person, "age", &rules)
        .unwrap();
    assert_jobs_joined_the_estate(&rules, &before, &state);
    state.restore_character_head(&undo);
    assert_eq!(state, before);
}
