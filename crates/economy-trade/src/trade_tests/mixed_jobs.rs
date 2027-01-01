//! CK-818: a job of several kinds hires them in its order.

use super::THIRD as LABOURER;
use super::*;
use place_hiring::{HireSource, MovementPool, NextHire, NextInputs};
use population::{HireCarry, Population, Sex, Stage};

/// A place of peasants, monks and labourers, nobody grown yet, with a farm whose one job names several kinds.
struct Village {
    rules: Rules,
    place: PlaceState,
    farm: usize,
}

impl Village {
    fn new(kinds: &[&str], places: u16) -> Self {
        let mut rules = demography_fixture_rules();
        (rules.hire_pm, rules.leave_pm) = (1000, 1000);
        let mut buildings = rules.buildings.iter_mut();
        let farm = buildings.find(|item| item.id == "farm").unwrap();
        for job in farm.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
            job.places = places;
            (job.sex_target, job.sex_max) = (None, None);
        }
        let mut place = place(&rules, 3);
        for pop in &mut place.pops {
            pop.cells = Population::default();
            (pop.workers, pop.dependents) = (0, 0);
        }
        let mut village = Self {
            rules,
            place,
            farm: 0,
        };
        village.farm = village.farm(100_000);
        village
    }

    /// Another farm that offers this.
    fn farm(&mut self, offer: u64) -> usize {
        let index = add_building(&self.rules, &mut self.place, "farm", 1);
        let building = &mut self.place.buildings[index];
        building.method_levels = vec![1, 0, 0, 0];
        building.wage_offers.insert("peasant_labour".into(), offer);
        index
    }

    /// The women and men of a household.
    fn people(mut self, pop: usize, women: u64, men: u64) -> Self {
        let pop = &mut self.place.pops[pop];
        pop.cells.women.adults = women;
        pop.cells.men.adults = men;
        pop.workers = women + men;
        // Whoever changes households takes a record of diseases and conditions along.
        let mut healthy = [0; 10];
        healthy[deaths::DeathPlans::index(Sex::Woman, Stage::Adult)] = women;
        healthy[deaths::DeathPlans::index(Sex::Man, Stage::Adult)] = men;
        pop.disease_state.plague = healthy
            .map(|count| disease::PlagueCell::new(count, 0, 0, 0))
            .into();
        let track = disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: healthy.map(|count| disease::DiseaseCell::new(count, 0, 0)),
        };
        pop.disease_state.diseases = BTreeMap::from([("smallpox".into(), track)]).into();
        let cells = healthy
            .map(|count| population::Memberships::new(count, vec![vec![count, 0, 0, 0]]).unwrap());
        pop.condition_states = conditions::ConditionStates::new(vec!["pku_mark".into()], cells);
        self
    }

    fn employ(&mut self, building: usize, pop: usize, sex: Sex, count: u64) {
        let entry = &mut self.place.buildings[building].employment[pop];
        assert!(entry.add_sex_job("peasant_labour", sex, count));
        self.place.pops[pop].employment[building] = entry.clone();
    }

    fn job(&self) -> JobPool {
        let mut buildings = self.rules.buildings.iter();
        let farm = buildings.find(|item| item.id == "farm").unwrap();
        level_job_pools(farm, &[1, 0, 0, 0]).unwrap().remove(0)
    }

    fn next(&self, movement: &[MovementPool], pass: u8) -> Option<NextHire> {
        let pool = self.job();
        let input = NextInputs {
            named: &nobody(),
            eligible: &[true; 3],
            leave: &[1000; 3],
            movement,
            building: self.farm,
            job: &pool.job,
            places: pool.places,
            offer: 100_000,
            pass,
            carry: &HireCarry::default(),
            placed: None,
        };
        place_hiring::next_hire(&self.rules, &self.place, &input).unwrap()
    }

    /// The people who would change their kind for the farm's job.
    fn movers(&self, offer: u64) -> Vec<MovementPool> {
        let economy = state_of(self.place.clone());
        let ledger = place_movement::StagedLedger::snapshot_world(&self.rules, &economy).unwrap();
        let input = place_hiring::MovementInputs {
            named: &[nobody()],
            leave: &[vec![1000; 3]],
            nearby: &BTreeMap::new(),
            ledger: &ledger,
            destination_place: 0,
            destination_building: self.farm,
            job: &self.job().job,
            offer,
        };
        place_hiring::movement_candidates(&self.rules, &economy, &input).unwrap()
    }

    /// The place after the month's hiring.
    fn month(self) -> PlaceState {
        self.month_beside(Vec::new()).remove(0)
    }

    /// This place and its neighbours after the month's hiring.
    fn month_beside(self, neighbours: Vec<PlaceState>) -> Vec<PlaceState> {
        let near = neighbours.iter().map(|place| NearbyPlace {
            id: place.id.clone(),
            distance_m: 1_000,
        });
        let nearby = BTreeMap::from([(self.place.id.clone(), near.collect())]);
        let mut economy = state_of(self.place);
        economy.places.extend(neighbours);
        let ids = economy.places.iter().map(|place| place.id.clone());
        let input = place_hiring::FillInputs {
            named: &ids.map(|id| (id, nobody())).collect(),
            nearby: &nearby,
            degree_hours: &BTreeMap::new(),
            placement: None,
        };
        place_hiring::fill_places(&self.rules, &mut economy, &input).unwrap();
        economy.places
    }
}

fn nobody() -> Vec<Population> {
    vec![Population::default(); 3]
}

/// Women and men in the farm's job by the kind of their household.
fn hands(place: &PlaceState, building: usize, kind: &str) -> (u64, u64) {
    let rows = place.pops.iter().zip(&place.buildings[building].employment);
    rows.filter(|(pop, _)| pop.kind == kind)
        .filter_map(|(_, entry)| entry.sex_jobs.get("peasant_labour"))
        .fold((0, 0), |sum, count| {
            (sum.0 + count.women, sum.1 + count.men)
        })
}

fn counts(women: u64, men: u64) -> SexCounts {
    SexCounts { women, men }
}

/// Peasants who would become labourers: of this place, so many of them without work, or of another one.
fn peasants(local: bool, idle: SexCounts, people: SexCounts) -> MovementPool {
    MovementPool {
        source_place: usize::from(!local),
        source_pop: PEASANT,
        people,
        destination_kind: "labourer".into(),
        local,
        idle,
    }
}

fn is_mover(hire: &NextHire, place: usize) -> bool {
    matches!(hire.source, HireSource::Movement { source_place, .. } if source_place == place)
}

const MIXED: [&str; 2] = ["labourer", "clergy"];

#[test]
fn ck818_each_group_is_asked_before_the_next_whatever_their_sex() {
    let idle = peasants(true, counts(0, 1), counts(0, 1));
    let far = peasants(false, counts(0, 0), counts(0, 10));
    // A labourer without work, before a peasant without work.
    let village = Village::new(&MIXED, 10).people(LABOURER, 1, 0);
    let hire = village.next(std::slice::from_ref(&idle), 2).unwrap();
    assert_eq!(hire.choice.sex, Sex::Woman);
    assert_eq!(hire.source, HireSource::Unemployed(LABOURER));
    // That peasant before the monks, the monks before a peasant at work here, and that one before those of other places.
    let monks = Village::new(&MIXED, 10).people(CLERGY, 0, 50);
    let idle = peasants(true, counts(1, 0), counts(1, 0));
    let hire = monks.next(&[far.clone(), idle], 2).unwrap();
    assert!(is_mover(&hire, 0) && hire.choice.sex == Sex::Woman);
    let at_work = peasants(true, counts(0, 0), counts(1, 0));
    let hire = monks.next(&[far.clone(), at_work.clone()], 2).unwrap();
    assert_eq!(hire.source, HireSource::Unemployed(CLERGY));
    let nobody = Village::new(&MIXED, 10);
    let hire = nobody.next(&[far.clone(), at_work], 2).unwrap();
    assert!(is_mover(&hire, 0) && hire.choice.sex == Sex::Woman);
    assert!(is_mover(&nobody.next(&[far], 2).unwrap(), 1));
}

#[test]
fn ck818_the_sex_a_job_calls_is_sought_in_every_group_first() {
    let village = |monks| {
        let mut village = Village::new(&MIXED, 10)
            .people(LABOURER, 1, 9)
            .people(CLERGY, 0, monks);
        let mut buildings = village.rules.buildings.iter_mut();
        let farm = buildings.find(|item| item.id == "farm").unwrap();
        for job in farm.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.sex_target = Some(SexShares {
                women: 0,
                men: 1000,
            });
            job.sex_max = Some(SexShares {
                women: 100,
                men: 1000,
            });
        }
        village.employ(village.farm, LABOURER, Sex::Man, 9);
        village
    };
    let peasant = [peasants(true, counts(1, 0), counts(1, 0))];
    let hire = village(1).next(&peasant, 1).unwrap();
    assert_eq!(hire.source, HireSource::Unemployed(CLERGY));
    assert!(village(0).next(&peasant, 1).is_none());
    let hire = village(0).next(&peasant, 2).unwrap();
    assert_eq!(hire.source, HireSource::Unemployed(LABOURER));
}

#[test]
fn ck818_a_labourer_works_as_one_before_anybody_takes_vows() {
    let village = |labourers| {
        Village::new(&["clergy", "labourer"], 10)
            .people(PEASANT, 0, 1)
            .people(LABOURER, 0, labourers)
    };
    let with = village(1);
    let hire = with.next(&with.movers(100_000), 2).unwrap();
    assert_eq!(hire.source, HireSource::Unemployed(LABOURER));
    let without = village(0);
    let hire = without.next(&without.movers(100_000), 2).unwrap();
    let HireSource::Movement {
        source_pop,
        destination_kind,
        ..
    } = hire.source
    else {
        panic!("somebody takes vows");
    };
    assert_eq!((source_pop, destination_kind.as_str()), (PEASANT, "clergy"));
}

#[test]
fn ck818_a_months_turn_takes_the_groups_in_order() {
    let place = Village::new(&MIXED, 4)
        .people(PEASANT, 0, 1)
        .people(CLERGY, 0, 50)
        .people(LABOURER, 1, 0)
        .month();
    let farm = place.buildings.len() - 1;
    assert_eq!(hands(&place, farm, "labourer"), (1, 1));
    assert_eq!(hands(&place, farm, "clergy"), (0, 2));
    assert_eq!(hands(&place, farm, "peasant"), (0, 0));
}

#[test]
fn ck818_a_months_turn_asks_the_neighbours_last() {
    for (places, labourers, stay) in [(2, 1, 2), (3, 2, 1)] {
        // The neighbours are paid too little to stay and enough not to come for the poor farm's pay.
        let mut neighbour = Village::new(&MIXED, places).people(PEASANT, 0, 2);
        neighbour.place.id = "neighbour".into();
        neighbour.employ(neighbour.farm, PEASANT, Sex::Man, 2);
        neighbour.place.buildings[neighbour.farm]
            .wage_offers
            .insert("peasant_labour".into(), 5);
        let mut village = Village::new(&MIXED, places)
            .people(PEASANT, 0, 1)
            .people(CLERGY, 0, 1);
        let farm = village.farm;
        let poor = village.farm(1);
        village.employ(poor, PEASANT, Sex::Man, 1);
        let after = village.month_beside(vec![neighbour.place]);
        assert_eq!(hands(&after[0], farm, "clergy"), (0, 1));
        assert_eq!(hands(&after[0], farm, "labourer"), (0, labourers));
        assert_eq!(after[0].pops[PEASANT].workers, 0);
        assert_eq!(after[1].pops[PEASANT].workers, stay);
    }
}

#[test]
fn ck818_people_change_their_kind_only_to_a_jobs_first() {
    let village = |kinds: &[&str]| {
        let village = Village::new(kinds, 10).people(PEASANT, 0, 3);
        (village.movers(100_000), village.movers(0))
    };
    let kind = |movers: &[MovementPool]| {
        let kinds = movers.iter().map(|row| row.destination_kind.clone());
        kinds.collect::<Vec<_>>()
    };
    let (well_paid, unpaid) = village(&MIXED);
    assert_eq!(kind(&well_paid), ["labourer"]);
    assert!(well_paid[0].local);
    assert_eq!(well_paid[0].idle, counts(0, 3));
    assert!(unpaid.is_empty(), "nobody becomes a monk for this job");
    assert!(village(&["peasant", "labourer"]).0.is_empty());
    assert_eq!(kind(&village(&["clergy"]).0), ["clergy"]);
    // The labourers of the place still take a job that asks peasants first.
    let place = Village::new(&["peasant", "labourer"], 2)
        .people(LABOURER, 0, 2)
        .month();
    assert_eq!(hands(&place, place.buildings.len() - 1, "labourer"), (0, 2));

    let village = Village::new(&MIXED, 10).people(PEASANT, 0, 3);
    let pool = village.job();
    let mut selected = village.next(&well_paid, 2).unwrap();
    let HireSource::Movement {
        destination_kind, ..
    } = &mut selected.source
    else {
        panic!("a peasant comes");
    };
    *destination_kind = "clergy".into();
    let mut economy = state_of(village.place.clone());
    let before = economy.clone();
    let mut ledger =
        place_movement::StagedLedger::snapshot_world(&village.rules, &economy).unwrap();
    let commit = place_hiring::CommitInputs {
        destination_place: 0,
        destination_building: village.farm,
        job: &pool.job,
        places: pool.places,
        selected: &selected,
        degree_hours: 0,
    };
    let (mut named, mut leave) = (vec![nobody()], vec![vec![1000; 3]]);
    let refused = place_hiring::commit_hire(
        &village.rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &commit,
    );
    assert!(refused.is_err());
    assert_eq!(economy, before);
}

#[test]
fn ck818_people_without_work_come_by_kind_and_draw_the_sex_in_their_own() {
    let hire = |labourers: u64, monks: (u64, u64), max: Option<SexShares>| {
        let mut village = Village::new(&MIXED, 2)
            .people(LABOURER, labourers, 0)
            .people(CLERGY, monks.0, monks.1);
        let mut job = village.job().job;
        job.sex_max = max;
        let hired = place_hiring::unemployed_turn(
            &village.rules,
            &mut village.place,
            &nobody(),
            village.farm,
            &job,
            2,
            2,
            2,
            &[true; 3],
        );
        assert_eq!(hired.unwrap(), 2);
        ["labourer", "clergy"].map(|kind| hands(&village.place, village.farm, kind))
    };
    assert_eq!(hire(10, (0, 50), None), [(2, 0), (0, 0)]);
    assert_eq!(hire(1, (0, 50), None), [(1, 0), (0, 1)]);
    let men_only = SexShares {
        women: 0,
        men: 1000,
    };
    assert_eq!(hire(10, (0, 50), Some(men_only)), [(0, 0), (0, 2)]);
}

#[test]
fn ck818_nuns_leave_half_of_the_herders_places_open() {
    let mut village = Village::new(&MIXED, 2).people(CLERGY, 5, 0);
    let mut job = village.job().job;
    job.sex_target = Some(SexShares {
        women: 0,
        men: 1000,
    });
    job.sex_max = Some(SexShares {
        women: 500,
        men: 1000,
    });
    let mut hired = |pass| {
        place_hiring::unemployed_turn(
            &village.rules,
            &mut village.place,
            &nobody(),
            village.farm,
            &job,
            2,
            2,
            pass,
            &[true; 3],
        )
        .unwrap()
    };
    assert_eq!((hired(1), hired(2)), (0, 1));
}

#[test]
fn ck818_monks_never_leave_for_pay_and_others_leave_in_the_jobs_order() {
    let mut village = Village::new(&["peasant", "labourer", "clergy"], 10)
        .people(PEASANT, 0, 1)
        .people(CLERGY, 0, 1)
        .people(LABOURER, 0, 1);
    let poor = village.farm(1);
    for pop in [PEASANT, CLERGY, LABOURER] {
        village.employ(poor, pop, Sex::Man, 1);
    }
    let leaving = |order: [&str; 2]| {
        let input = place_hiring::QuitterInputs {
            named: &nobody(),
            destination_building: village.farm,
            destination_job: "peasant_labour",
            offer: 100_000,
            leave: &[1; 3],
            eligible: &[true; 3],
            pass: 2,
            pop_types: &order.map(str::to_owned),
            placed: None,
        };
        let quitters = place_hiring::quitters(&village.rules, &village.place, &input).unwrap();
        quitters.iter().map(|row| row.pop).collect::<Vec<_>>()
    };
    assert_eq!(leaving(["peasant", "labourer"]), [PEASANT, LABOURER]);
    assert_eq!(leaving(["labourer", "peasant"]), [LABOURER, PEASANT]);
}

#[test]
fn ck818_owners_of_a_later_kind_wait_when_their_building_resumes() {
    let mut village = Village::new(&MIXED, 1)
        .people(CLERGY, 0, 50)
        .people(LABOURER, 0, 1);
    let mut buildings = village.rules.buildings.iter_mut();
    let farm = buildings.find(|item| item.id == "farm").unwrap();
    let mut monks = farm.methods[0].jobs[0].clone();
    monks.id = "monks".into();
    monks.pop_types = vec!["clergy".into()];
    for method in &mut farm.methods {
        method.jobs.push(monks.clone());
    }
    let building = &mut village.place.buildings[village.farm];
    building.wage_offers.insert("monks".into(), 100_000);
    building.paused_owners = BTreeMap::from([(1, 1000)]);
    building.resumed = true;
    let farm = village.farm;
    let place = village.month();
    let monks = &place.buildings[farm].employment[CLERGY];
    assert_eq!(monks.jobs, BTreeMap::from([("monks".into(), 1)]));
    assert_eq!(hands(&place, farm, "labourer"), (0, 1));
}
