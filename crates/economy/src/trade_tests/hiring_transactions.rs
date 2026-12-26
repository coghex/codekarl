//! CK-617: ordered payday-movement transactions and late rollback.
use super::*;
use population::{EmploymentChoice, Population, Sex, Stage};

fn hiring_rules() -> Rules {
    let mut rules = herd_rules();
    rules.hire_pm = 1000;
    rules.leave_pm = 1000;
    let demesne = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "demesne")
        .unwrap();
    let job = demesne
        .methods
        .iter_mut()
        .flat_map(|m| &mut m.jobs)
        .find(|job| job.id == "field_hands")
        .unwrap();
    job.places = 4;
    job.sex_max = None;
    job.sex_target = None;
    rules
}

fn adults(rules: &Rules, id: &str, people: u64, children: u64) -> PlaceState {
    let mut source = place(rules, 1);
    source.id = id.into();
    let pop = &mut source.pops[0];
    pop.cells = Population::default();
    pop.cells.men.adults = people;
    pop.cells.men.children = children;
    pop.workers = people;
    pop.dependents = children;
    pop.clothing_state.balance_tenths = 40;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[adult] = disease::DiseaseCell::new(people, 0, 0);
    disease_cells[child] = disease::DiseaseCell::new(children, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    pop.disease_state.plague[adult] = disease::PlagueCell::new(people, 0, 0, 0);
    pop.disease_state.plague[child] = disease::PlagueCell::new(children, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(people, vec![vec![people, 0, 0, 0]]).unwrap();
    memberships[child] =
        population::Memberships::new(children, vec![vec![children, 0, 0, 0]]).unwrap();
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    pop.stock[good(rules, "oats")] = 40;
    source
}

fn field_building(rules: &Rules, place: &mut PlaceState) -> usize {
    let index = add_building(rules, place, "demesne", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    place.buildings[index].method_levels = vec![0; definition.methods.len()];
    place.buildings[index].method_levels[0] = 1;
    place.buildings[index]
        .wage_offers
        .insert("field_hands".into(), 100_000);
    index
}

fn field_job(rules: &Rules, place: &PlaceState, building: usize) -> JobPool {
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    building_job_pools(definition, &place.buildings[building].method_levels)
        .unwrap()
        .into_iter()
        .find(|pool| pool.job.id == "field_hands")
        .unwrap()
}

fn motion(source: usize) -> place_hiring::NextHire {
    place_hiring::NextHire {
        choice: place_hiring::Choice {
            sex: Sex::Man,
            source: 2,
            women_share: 250,
        },
        source: place_hiring::HireSource::Movement {
            source_place: source,
            source_pop: 0,
        },
    }
}

struct Fixture {
    rules: Rules,
    economy: EconomyState,
    ledger: place_movement::StagedLedger,
    named: Vec<Vec<Population>>,
    leave: Vec<Vec<u64>>,
    job: JobPool,
}

impl Fixture {
    fn new() -> Self {
        Self::with_salt(0)
    }

    fn with_salt(salt: u64) -> Self {
        let rules = hiring_rules();
        let mut local = adults(&rules, "local", 5, 4);
        local.pops[0].id = 1;
        local.pops[0].consumption.salt_pantry_milli = salt;
        let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
        local.pops[0]
            .disease_state
            .diseases
            .get_mut("smallpox")
            .unwrap()
            .cells[adult] = disease::DiseaseCell::new(4, 0, 0);
        local.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(4, 0, 0, 0);
        let mut memberships =
            std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
        memberships[adult] = population::Memberships::new(4, vec![vec![4, 0, 0, 0]]).unwrap();
        memberships[child] = population::Memberships::new(4, vec![vec![4, 0, 0, 0]]).unwrap();
        local.pops[0].condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
        let mut remote = place(&rules, 1);
        remote.id = "remote".into();
        let empty = &mut remote.pops[0];
        empty.id = 2;
        empty.kind = "labourer".into();
        empty.cells = Population::default();
        empty.workers = 0;
        empty.dependents = 0;
        empty.clothing_state = clothing::ClothingState::default();
        let _ = field_building(&rules, &mut local);
        let _ = field_building(&rules, &mut remote);
        let job = field_job(&rules, &local, 0);
        let economy = EconomyState {
            places: vec![local, remote],
            next_pop_serial: 100,
            ..EconomyState::default()
        };
        let mut named = vec![vec![Population::default()], vec![Population::default()]];
        named[0][0].men.adults = 1;
        let leave = vec![vec![4], vec![0]];
        let ledger =
            place_movement::StagedLedger::snapshot_world_with_named(&rules, &economy, &named)
                .unwrap();
        Self {
            rules,
            economy,
            ledger,
            named,
            leave,
            job,
        }
    }

    fn hire(
        &mut self,
        destination: usize,
        job: &ProductionJob,
    ) -> Result<Option<usize>, DataError> {
        let selected = motion(0);
        let input = place_hiring::CommitInputs {
            destination_place: destination,
            destination_building: 0,
            job,
            places: self.job.places,
            selected: &selected,
            degree_hours: 7,
        };
        place_hiring::commit_hire(
            &self.rules,
            &mut self.economy,
            &mut self.ledger,
            &mut self.named,
            &mut self.leave,
            &input,
        )
    }

    fn snapshot(&self) -> String {
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}",
            self.economy, self.ledger, self.named, self.leave
        )
    }
    fn economy_digest(&self) -> u64 {
        ck_sim::fnv1a(format!("{:?}\n{:?}\n{:?}", self.economy, self.named, self.leave).as_bytes())
    }
    fn ledger_digest(&self) -> u64 {
        let debug = format!("{:?}", self.ledger);
        // The optional test trace adds the known original-adult census to
        // Debug; keep a common reference for the production ledger fields.
        #[cfg(feature = "test-fixtures")]
        let debug = debug.replace(", original_adults: [4, 0]", "");
        ck_sim::fnv1a(debug.as_bytes())
    }
}

#[test]
fn ck617_ordered_hiring_matches_accepted_transaction() {
    let mut f = Fixture::new();
    let job = f.job.job.clone();
    // One new local slot, then a second contribution to the same pair;
    // the remote pair refills a previously empty eligible slot.
    assert_eq!(f.hire(0, &job).unwrap(), Some(1));
    assert_eq!(f.hire(0, &job).unwrap(), Some(1));
    assert_eq!(f.hire(1, &job).unwrap(), Some(0));
    assert_eq!(f.hire(1, &job).unwrap(), Some(0));
    assert_eq!(f.economy.next_pop_serial, 101);
    assert_eq!(f.economy.places[1].pops[0].id, 2);
    assert_eq!(f.economy.places[0].pops[0].workers, 1);
    assert_eq!(f.economy.places[0].pops[1].workers, 2);
    assert_eq!(f.economy.places[1].pops[0].workers, 2);
    assert_eq!(f.named[0][0].men.adults, 1);
    assert_eq!(
        f.named[0],
        vec![f.named[0][0].clone(), Population::default()]
    );
    assert_eq!(f.named[1], vec![Population::default()]);
    assert_eq!(f.leave, vec![vec![0, 0], vec![0]]);
    for (i, pop) in [(0, 1), (1, 0)] {
        assert_eq!(
            place_movement::movement_pool(
                &f.rules,
                &f.economy.places[i],
                i,
                pop,
                &f.named[i][pop],
                &f.ledger
            )
            .unwrap(),
            SexCounts::default()
        );
        assert_eq!(
            f.economy.places[i].buildings[0].employment[pop].sex_jobs["field_hands"].men,
            2
        );
    }
    // The complete pre-settlement state (including carry and private ledger)
    // and the complete settled state/flows are pinned to the accepted build.
    // CK-724 adds a good, tallow, to every list kept by good.
    assert_eq!(f.economy_digest(), 0x8a66_e93b_9d75_b5c4);
    assert_eq!(f.ledger_digest(), 0x2831_51f6_c51a_425f);
    let movement = f
        .ledger
        .settle_with_movement(&f.rules, &mut f.economy, &f.named)
        .unwrap();
    assert_eq!(f.economy_digest(), 0xd4d5_f816_a0a1_6d3a);
    assert_eq!(f.ledger_digest(), 0x753e_46fd_fd08_9d74);
    let flows = f.ledger.stock_flows();
    assert_eq!(
        ck_sim::fnv1a(format!("{movement:?}\n{flows:?}").as_bytes()),
        0xed35_ccdc_76c2_5896
    );
    assert_eq!(movement, vec![vec![0, 4], vec![3]]);
    let oats = good(&f.rules, "oats");
    assert_eq!(
        f.economy
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .map(|p| p.stock[oats])
            .sum::<u64>(),
        40
    );
}

#[test]
fn ck617_late_failures_keep_all_public_inputs() {
    let mut f = Fixture::new();
    let job = f.job.job.clone();
    let mut bad_job = job.clone();
    bad_job.id = "missing_job".into();
    let expected = missing_data(
        "movement.people".into(),
        "invalid primary, home census, or destination job",
    );
    // Previous remote success, then a local attempt which first creates a new pop.
    assert_eq!(f.hire(1, &job).unwrap(), Some(0));
    let before = f.snapshot();
    assert_eq!(f.hire(0, &bad_job).unwrap_err(), expected);
    assert_eq!(f.snapshot(), before);
    assert_eq!(f.hire(0, &job).unwrap(), Some(1));
    // A source remains after both successes; destination buildings are valid.
    let primary = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let census = f.named[0][0].clone();
    let local = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: 0,
        destination_job: "missing_job",
        named: &census,
        primaries: &primary,
        alone: false,
    };
    let before = f.snapshot();
    assert_eq!(
        place_movement::move_local_primary_deferred(
            &f.rules,
            &mut f.economy.places[0],
            0,
            &local,
            &mut f.ledger
        )
        .unwrap_err(),
        expected
    );
    assert_eq!(f.snapshot(), before);
    let remote = place_movement::RemoteMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 1,
        destination_kind: "clergy",
        destination_building: 0,
        destination_job: "missing_job",
        named: &census,
        primaries: &primary,
        alone: true,
        degree_hours: 9,
    };
    assert_eq!(
        place_movement::move_remote_primary_deferred(
            &f.rules,
            &mut f.economy,
            &remote,
            &mut f.ledger
        )
        .unwrap_err(),
        expected
    );
    assert_eq!(f.snapshot(), before);
}

#[test]
fn ck617_full_fill_rolls_back_after_first_fresh_destination() {
    let rules = hiring_rules();
    let mut a = adults(&rules, "a", 1, 0);
    a.pops[0].id = 1;
    let mut b = adults(&rules, "b", 1, 0);
    b.pops[0].id = 2;
    let mut first = place(&rules, 0);
    first.id = "first".into();
    let mut second = place(&rules, 0);
    second.id = "second".into();
    let _ = field_building(&rules, &mut first);
    let _ = field_building(&rules, &mut second);
    let mut economy = EconomyState {
        places: vec![a, first, b, second],
        next_pop_serial: u64::MAX - 2,
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("a".into(), vec![Population::default()]),
        ("first".into(), Vec::new()),
        ("b".into(), vec![Population::default()]),
        ("second".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([
        (
            "first".into(),
            vec![NearbyPlace {
                id: "a".into(),
                distance_m: 1,
            }],
        ),
        (
            "second".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 1,
            }],
        ),
    ]);
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    let mut enough = economy.clone();
    let movement = place_hiring::fill_places(&rules, &mut enough, &input).unwrap();
    assert_eq!(movement, vec![vec![0], vec![1], vec![0], vec![1]]);
    assert_eq!(enough.places[1].pops[0].id, ck_sim::pop_id(u64::MAX - 2));
    assert_eq!(enough.places[3].pops[0].id, ck_sim::pop_id(u64::MAX - 1));
    assert_eq!(enough.next_pop_serial, u64::MAX);
    economy.next_pop_serial = u64::MAX - 1;
    let before = format!("{economy:?}");
    let error = place_hiring::fill_places(&rules, &mut economy, &input).unwrap_err();
    assert_eq!(
        error,
        missing_data(
            "pop.id".into(),
            "population serial exhausted; destination second building 0 job field_hands, selected Movement { source_place: 2, source_pop: 0 }; ordinary turn at second job field_hands",
        )
    );
    assert_eq!(format!("{economy:?}"), before);
}

#[test]
fn newcomers_do_not_take_an_emptied_slot_whose_pop_has_a_contract() {
    let rules = hiring_rules();
    // The abbey, hiring first, takes the last labourer of the home place as a monk. The home place then hires peasants as
    // labourers.
    let mut abbey = place(&rules, 0);
    abbey.id = "abbey".into();
    let garden = add_building(&rules, &mut abbey, "monastery", 1);
    let garden = &mut abbey.buildings[garden];
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    garden.method_levels = monastery
        .methods
        .iter()
        .map(|method| u32::from(method.id == "monastic_garden"))
        .collect();
    garden.wage_offers.insert("monks".into(), 100_000);
    let mut home = adults(&rules, "home", 20, 0);
    home.pops[0].id = 2;
    let mut labourer = adults(&rules, "home", 1, 0).pops.remove(0);
    labourer.id = 1;
    labourer.kind = "labourer".into();
    home.pops.insert(0, labourer);
    let _ = field_building(&rules, &mut home);
    let mut economy = EconomyState {
        places: vec![abbey, home],
        next_pop_serial: 100,
        ..EconomyState::default()
    };
    for (id, credit) in [(1, 300), (2, 500)] {
        economy
            .contracts
            .credit
            .insert(id, contracts::Credit::new(credit).unwrap());
    }
    let named = BTreeMap::from([
        ("abbey".into(), Vec::new()),
        ("home".into(), vec![Population::default(); 2]),
    ]);
    let nearby = BTreeMap::from([(
        "abbey".into(),
        vec![NearbyPlace {
            id: "home".into(),
            distance_m: 1,
        }],
    )]);
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &BTreeMap::new(),
        placement: None,
    };
    let mut free = economy.clone();
    place_hiring::fill_places(&rules, &mut free, &input).unwrap();
    assert_eq!(free.places[0].pops[0].workers, 1);
    assert_eq!(free.places[1].pops.len(), 2);
    assert!(free.places[1].pops[0].workers > 0);

    economy
        .contracts
        .insert(contracts::Contract {
            kind: "loan".into(),
            parties: [2, 1],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(at(1, 12), contracts::Period::Monthly, Some(2))
                .unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    let monk = economy.places[0].pops[0].id;
    let pops = &economy.places[1].pops;
    assert_eq!((pops[0].id, pops[0].workers), (1, 0));
    let newcomers = &pops[2];
    assert_eq!(newcomers.kind, "labourer");
    assert!(newcomers.workers > 0);
    assert!(![1, 2, monk].contains(&newcomers.id));
    let book = &economy.contracts;
    assert_eq!(book.records[&1].parties, [2, monk]);
    assert_eq!(book.credit[&monk].value(), 300);
    assert_eq!(book.credit[&newcomers.id].value(), 500);
}

#[test]
fn ck619_second_pair_salt_failure_rolls_back_entire_settlement() {
    let mut f = Fixture::with_salt(900);
    let job = f.job.job.clone();
    for destination in [0, 0, 1, 1] {
        assert_eq!(
            f.hire(destination, &job).unwrap(),
            Some(usize::from(destination == 0))
        );
    }
    let mut clean = f.economy.clone();
    let mut clean_ledger = f.ledger.clone();
    let movement = clean_ledger
        .settle_with_movement(&f.rules, &mut clean, &f.named)
        .unwrap();
    assert_eq!(movement, vec![vec![0, 4], vec![3]]);
    let oats = good(&f.rules, "oats");
    assert!(clean.places[0].pops[1].stock[oats] > 0);
    assert!(clean.places[1].pops[0].stock[oats] > 0);
    assert_eq!(clean.places[0].pops[1].consumption.salt_pantry_milli, 400);
    assert_eq!(clean.places[1].pops[0].consumption.salt_pantry_milli, 300);
    assert!(clean_ledger.stock_flows()[0].1[oats] > 0);
    // CK-724 adds a good, tallow, to every list kept by good.
    assert_eq!(
        ck_sim::fnv1a(
            format!("{clean:?}\n{movement:?}\n{:?}", clean_ledger.stock_flows()).as_bytes()
        ),
        0x72ab_004a_a43a_d702
    );

    let salt = f.economy.places[1].pops[0].consumption.salt_pantry_milli;
    f.economy.places[1].pops[0].consumption.salt_pantry_milli = u64::MAX;
    let before = f.snapshot();
    let error = missing_data(
        "movement.assets".into(),
        "invalid snapshot, transfer, or arithmetic",
    );
    assert_eq!(
        f.ledger
            .settle_with_movement(&f.rules, &mut f.economy, &f.named)
            .unwrap_err(),
        error
    );
    assert_eq!(f.snapshot(), before);
    assert_eq!(
        f.ledger
            .settle(&f.rules, &mut f.economy, &f.named)
            .unwrap_err(),
        error
    );
    assert_eq!(f.snapshot(), before);

    f.economy.places[1].pops[0].consumption.salt_pantry_milli = salt;
    let mut other_economy = f.economy.clone();
    let mut other_ledger = f.ledger.clone();
    let retry = f
        .ledger
        .settle_with_movement(&f.rules, &mut f.economy, &f.named)
        .unwrap();
    assert_eq!(retry, movement);
    assert_eq!(
        format!("{:?}\n{:?}", f.economy, f.ledger),
        format!("{clean:?}\n{clean_ledger:?}")
    );
    assert_eq!(
        other_ledger
            .settle(&f.rules, &mut other_economy, &f.named)
            .unwrap(),
        3
    );
    assert_eq!(
        format!("{other_economy:?}\n{other_ledger:?}"),
        format!("{clean:?}\n{clean_ledger:?}")
    );
}
