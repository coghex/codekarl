//! The hands of a finished build are offered another job when their place was flagged.

use std::collections::BTreeMap;

use ck_sim::Date;

use crate::fixtures::ranked_transfer_fixture;

#[test]
fn completed_build_offers_its_flagged_hands_another_job() {
    use crate::{
        away::AwayRow,
        population::Sex,
        trade_data::{Hands, Job, JobKind},
    };
    let (rules, mut place, _) = ranked_transfer_fixture();
    for pop in &mut place.pops {
        pop.employment[0] = crate::Employment::default();
    }
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 2,
    };
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: now - 1,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(0, 1)],
            rows: vec![AwayRow {
                building: Some(0),
                job: Some("low".into()),
                sex: Sex::Woman,
                count: 1,
                flagged: 1,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: now - 1,
            done: now,
            paid: vec![],
        }),
        given_up: None,
    });
    let id = place.id.clone();
    let mut state = crate::EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
        places: vec![place],
        trade: crate::TradeCounters::default(),
    };
    crate::run_trade_hour_with_quality(
        &rules,
        &mut state,
        date,
        &BTreeMap::from([(id, crate::FarmlandQuality::uniform(1000))]),
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[0].employment[0].sex_jobs["high"].women, 1);
    assert_eq!(
        place.pops[0].employment[0],
        place.buildings[0].employment[0]
    );
    assert!(place.trade.jobs.is_empty());
}
