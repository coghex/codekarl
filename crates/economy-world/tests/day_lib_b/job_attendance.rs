//! Tests for job attendance.

use super::*;

#[test]
fn noons_charge_ordinary_jobs_and_the_payday_uses_those_days() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let tools = good_at(&rules, "beeswax");
    rules.goods[tools].tags.push("tools".into());
    rules.goods[tools].supplies.insert("tools".into(), 1000);
    state.places[0].buildings[1].stock[tools] = 10;

    rules.buildings[0].penalty_pm = 500;
    rules.buildings[0].methods[0].annual_output = BTreeMap::from([("food".into(), 90)]);
    rules.buildings[0].methods[0].jobs = vec![
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "steward".into(),
            places: 1,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1500,
            manager: true,
        },
        ProductionJob {
            activity: 2,
            sex_max: None,
            sex_target: None,
            id: "field_hands".into(),
            places: 2,
            pop_types: vec!["peasant".into()],
            wage_weight_pm: 1000,
            manager: false,
        },
    ];
    rules
        .seasons
        .insert("food".into(), vec![0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0, 0]);
    let place = &mut state.places[0];
    place.buildings[0].fee_pending = vec![0; rules.goods.len()];
    place.buildings[0].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    place.pops[0].workers = 3;
    let farm = &mut place.buildings[1];
    farm.herds.clear();

    farm.fee_pending = vec![0; rules.goods.len()];
    farm.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("steward".into(), 1), ("field_hands".into(), 2)]),
            workers: 3,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    place.pops[0].employment[1] = farm.employment[0].clone();
    place.pops[1].employment[1] = Employment::default();
    let buildings = hand_buildings(&rules, place, 0, 1);
    assert_eq!(buildings, [(1, 1)]);
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: buildings,
            rows: Vec::new(),
            started: 0,
            done: 1000,
            paid: vec![],
        }),
        given_up: None,
    });
    for _ in 0..10 {
        trade::count_days_away(place);
    }
    assert_eq!(place.trade.days_away.get(&(1, 0)), Some(&10));
    let pools = level_job_pools(&rules.buildings[0], &[1]).unwrap();
    let days = staffed_job_days(&pools, &place.buildings[1].employment[0], 30, 10).unwrap();
    assert_eq!((days[0], days[1]), (30, 50));
    let result = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(result.produced[0], 0, "payday does not repeat daily output");
    assert!(state.places[0].trade.days_away.is_empty());
}
