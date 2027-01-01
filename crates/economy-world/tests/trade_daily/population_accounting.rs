use super::*;

#[test]
fn daily_sick_work_combines_conditions_and_reduces_payday_days() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    only_workers(&mut place, PEASANT, 10);
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 10;
    let building = farm_workers(&rules, &mut place, PEASANT, 10);
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut tb = disease::DiseaseTrack {
        introduction_ppm: 1_000_000,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    tb.cells[adult] = disease::DiseaseCell::new(8, 2, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("tuberculosis".into(), tb);
    place.pops[PEASANT].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0]]).unwrap()
    });
    cells[adult] = population::Memberships::new(10, vec![vec![9, 1], vec![9, 0, 1]]).unwrap();
    place.pops[PEASANT].condition_states = Some(
        conditions::ConditionStates::new(vec!["cancer".into(), "haemochromatosis".into()], cells)
            .unwrap(),
    );
    let mut live = state_of(place.clone());
    run_daily_economy(&rules, &mut live, at(2, 12)).unwrap();
    assert_eq!(
        live.places[0].pops[PEASANT]
            .consumption
            .sick_share_millionths,
        170_650
    );
    let mut bytes = Vec::new();
    live.encode(&mut bytes).unwrap();
    let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(
        loaded.places[0].pops[PEASANT]
            .consumption
            .sick_share_millionths,
        170_650
    );
    assert_eq!(
        live.places[0].trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        1_706_500
    );
    for _ in 0..2 {
        trade::accumulate_sick_days(&rules, &mut place).unwrap();
    }
    assert_eq!(
        place.trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        3_413_000
    );
    assert_eq!(trade::take_days_away(&mut place, building), vec![3]);
    let id = u32::try_from(building).unwrap();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("field_hands".into()),
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    trade::count_days_away(&mut place);
    trade::accumulate_sick_days(&rules, &mut place).unwrap();
    assert_eq!(place.trade.sick_days_millionths[&(id, 0)], 1_535_850);
    assert_eq!(trade::take_days_away(&mut place, building), vec![2]);
}
