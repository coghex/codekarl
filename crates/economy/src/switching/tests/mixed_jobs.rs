//! CK-818: who of a building's own people may take a job of several kinds before the month's hiring.

use super::*;
use crate::{
    EconomyState,
    away::AwayRow,
    place_hiring,
    population::{Population, Sex},
};

const LABOURER: usize = 0;
const MONK: usize = 1;

/// A building with a place in each of three jobs, the best first, that these kinds may hold; and two jobs of the definition, `closed`
/// for labourers and then monks and `shut` for monks, whose last levels are gone. Its people are labourers and monks.
struct House {
    rules: Rules,
    place: PlaceState,
    def: BuildingType,
}

impl House {
    fn new(jobs: [&[&str]; 3]) -> Self {
        let (mut rules, mut place, mut def) = ranked_transfer_fixture();
        for (method, kinds) in def.methods.iter_mut().zip(jobs) {
            method.jobs[0].pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
        }
        for (id, kinds) in [
            ("closed", &["labourer", "clergy"][..]),
            ("shut", &["clergy"]),
        ] {
            let mut method = def.methods[2].clone();
            method.id = id.into();
            method.jobs[0].id = id.into();
            method.jobs[0].pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
            for maker in method.made_by.values_mut() {
                *maker = id.into();
            }
            def.methods.push(method);
        }
        let mut buildings = rules.buildings.iter_mut();
        *buildings.find(|item| item.id == def.id).unwrap() = def.clone();
        let goods = rules.goods.len();
        let building = &mut place.buildings[0];
        building.method_levels = vec![1, 1, 1, 0, 0];
        building.production_carries = vec![vec![0; goods]; 5];
        building.method_suitability = vec![vec![1000; goods]; 5];
        place.pops[LABOURER].kind = "labourer".into();
        place.pops[MONK].kind = "clergy".into();
        for pop in &mut place.pops {
            (pop.workers, pop.dependents) = (4, 0);
            pop.cells = Population::default();
            pop.cells.men.adults = 4;
        }
        Self { rules, place, def }
    }

    fn employ(&mut self, pop: usize, job: &str) {
        let entry = &mut self.place.buildings[0].employment[pop];
        assert!(entry.add_sex_job(job, Sex::Man, 1));
        self.place.pops[pop].employment[0] = entry.clone();
    }

    /// The jobs of the labourers and of the monks.
    fn jobs(&self) -> [Vec<&str>; 2] {
        [LABOURER, MONK].map(|pop| {
            let entry = &self.place.buildings[0].employment[pop];
            let rows = entry.jobs.iter();
            rows.flat_map(|(job, &count)| vec![job.as_str(); usize::try_from(count).unwrap()])
                .collect()
        })
    }

    /// Offer the building's jobs to these people, freed from these jobs in this order.
    fn offer(mut self, freed: &[(usize, Option<&str>)]) -> Self {
        let freed = freed.iter().map(|&(pop, job)| Freed {
            pop,
            sex: Sex::Man,
            job: job.map(str::to_owned),
        });
        offer_released(
            &self.rules,
            &self.place.prices_milli,
            &self.place.pops,
            &mut self.place.buildings,
            0,
            &self.def,
            1,
            31,
            &crate::FarmlandQuality::uniform(1000),
            freed.collect(),
            &[false; 2],
            None,
            &self.place.waters,
        )
        .unwrap();
        self
    }

    /// Trim the building's jobs with these people in them, most of which have no level any more.
    fn trim(mut self, at_work: &[(usize, &str)]) -> Self {
        for &(pop, job) in at_work {
            self.employ(pop, job);
        }
        trim_and_rank_jobs(
            &self.rules,
            &self.place.prices_milli,
            &mut self.place.pops,
            &mut self.place.buildings,
            &self.def,
            0,
            1,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap();
        self
    }

    /// Settle the building with these people still in the jobs whose last levels went.
    fn settle(mut self, at_work: &[(usize, &str)]) -> Self {
        for &(pop, job) in at_work {
            self.employ(pop, job);
        }
        let when = ck_sim::GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        })
        .unwrap();
        let place = &mut self.place;
        let emptied = settle_sex_jobs(
            &self.rules,
            &place.prices_milli,
            &mut place.pops,
            &mut place.buildings,
            &mut place.trade,
            &self.def,
            0,
            &place.id,
            when,
            42,
            1,
            &crate::FarmlandQuality::uniform(1000),
            None,
            &place.waters,
        )
        .unwrap();
        let day = Day {
            year: 768,
            month: 1,
            quality: None,
        };
        let prices = place.prices_milli.clone();
        fill_emptied(&self.rules, place, 0, &prices, &day, emptied).unwrap();
        self
    }

    /// The month's ordinary hiring.
    fn month(mut self) -> Self {
        (self.rules.hire_pm, self.rules.leave_pm) = (1000, 1000);
        let nobody = vec![Population::default(); self.place.pops.len()];
        let named = BTreeMap::from([(self.place.id.clone(), nobody)]);
        let mut economy = EconomyState {
            places: vec![self.place],
            ..EconomyState::default()
        };
        let input = place_hiring::FillInputs {
            named: &named,
            nearby: &BTreeMap::new(),
            degree_hours: &BTreeMap::new(),
            placement: None,
        };
        place_hiring::fill_places(&self.rules, &mut economy, &input).unwrap();
        self.place = economy.places.remove(0);
        self
    }
}

const MIXED: &[&str] = &["labourer", "clergy"];
const NOBODY: &[&str] = &["peasant"];

#[test]
fn ck818_a_monk_who_did_labourers_work_goes_on_with_it_after_the_labourers() {
    let house = || House::new([MIXED, NOBODY, NOBODY]);
    let none: Vec<&str> = Vec::new();
    // The level of the job they had is gone, so only the definition still says what it was.
    let alone = [none.clone(), vec!["high"]];
    assert_eq!(house().offer(&[(MONK, Some("closed"))]).jobs(), alone);
    assert_eq!(house().trim(&[(MONK, "closed")]).jobs(), alone);
    assert_eq!(house().settle(&[(MONK, "closed")]).jobs(), alone);
    let both = [vec!["high"], none.clone()];
    let freed = [(MONK, Some("closed")), (LABOURER, Some("closed"))];
    assert_eq!(house().offer(&freed).jobs(), both);
    let at_work = [(MONK, "closed"), (LABOURER, "closed")];
    assert_eq!(house().trim(&at_work).jobs(), both);
    assert_eq!(house().settle(&at_work).jobs(), both);
    // A brewer, or somebody of whom nothing is known, waits for the month's hiring.
    let waits = [none.clone(), none.clone()];
    assert_eq!(house().offer(&[(MONK, Some("shut"))]).jobs(), waits);
    assert_eq!(house().offer(&[(MONK, None)]).jobs(), waits);
    assert_eq!(house().trim(&[(MONK, "shut")]).jobs(), waits);
    let settled = house().settle(&[(MONK, "shut")]);
    assert_eq!(settled.jobs(), waits);
    // There a labourer without work takes the place before any monk.
    assert_eq!(settled.month().jobs(), [vec!["high"], none]);
}

#[test]
fn ck818_the_brewer_goes_before_the_field_monk_to_a_monks_place() {
    let house = || House::new([&["clergy"], MIXED, NOBODY]);
    let placed = [Vec::new(), vec!["high", "middle"]];
    let freed = [(MONK, Some("closed")), (MONK, Some("shut"))];
    assert_eq!(house().offer(&freed).jobs(), placed);
    let at_work = [(MONK, "closed"), (MONK, "shut")];
    assert_eq!(house().trim(&at_work).jobs(), placed);
    assert_eq!(house().settle(&at_work).jobs(), placed);
}

#[test]
fn ck818_only_the_first_kind_moves_up_within_a_building() {
    let moved = |labourer: bool| {
        let mut house = House::new([MIXED, &["labourer"], &["clergy"]]);
        house.employ(MONK, "low");
        if labourer {
            house.employ(LABOURER, "middle");
        }
        place_internal(
            &house.rules,
            &house.place.prices_milli,
            &mut house.place.pops,
            &mut house.place.buildings,
            &house.def,
            0,
            1,
            &crate::FarmlandQuality::uniform(1000),
            &[],
        )
        .unwrap();
        house.jobs().map(|jobs| jobs.join(" "))
    };
    assert_eq!(moved(true), ["high", "low"]);
    assert_eq!(moved(false), ["", "low"]);
}

#[test]
fn ck818_a_monk_who_comes_home_goes_back_only_to_work_he_had() {
    let back = |job: &str| {
        let mut house = House::new([MIXED, NOBODY, NOBODY]);
        let row = AwayRow {
            building: Some(0),
            job: Some(job.into()),
            sex: Sex::Man,
            count: 1,
            flagged: 1,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        };
        let quality = crate::FarmlandQuality::uniform(1000);
        let place = &mut house.place;
        offer_flagged_returns(&house.rules, place, MONK, &[row], 1, &quality, 0).unwrap();
        assert_eq!(
            place.pops[MONK].employment[0],
            place.buildings[0].employment[MONK]
        );
        house.jobs().map(|jobs| jobs.join(" "))
    };
    assert_eq!(back("closed"), ["", "high"]);
    assert_eq!(back("shut"), ["", ""]);
}

/// Name the kinds of the two jobs without a level: the monks' own work, and that of a garden (CK-821).
#[test]
fn ck821_a_brewer_has_no_claim_on_the_fields_and_a_gardener_keeps_one() {
    let house = |jobs| {
        let mut house = House::new(jobs);
        let mut buildings = house.rules.buildings.iter_mut();
        let shipped = buildings.find(|item| item.id == house.def.id).unwrap();
        for def in [&mut house.def, shipped] {
            for method in &mut def.methods[3..] {
                method.jobs[0].pop_types = vec!["clergy".into(), "labourer".into()];
            }
        }
        house
    };
    let none: Vec<&str> = Vec::new();
    // A monk freed from monks' work waits, and a free labourer takes the field.
    let brewer = house([MIXED, NOBODY, NOBODY]).settle(&[(MONK, "shut")]);
    assert_eq!(brewer.jobs(), [none.clone(), none.clone()]);
    assert_eq!(brewer.month().jobs(), [vec!["high"], none.clone()]);
    // A labourer freed from it goes on in other work that takes labourers second, after a monk.
    let other: &[&str] = &["clergy", "labourer"];
    let gardener = house([other, NOBODY, NOBODY]).settle(&[(LABOURER, "shut")]);
    assert_eq!(gardener.jobs(), [vec!["high"], none.clone()]);
    let both = house([other, NOBODY, NOBODY]).settle(&[(LABOURER, "shut"), (MONK, "shut")]);
    assert_eq!(both.jobs(), [none, vec!["high"]]);
}

#[test]
fn ck873_a_monk_is_not_moved_into_labourers_work_that_lost_its_last_worker() {
    let lose = |kinds: &[&str]| {
        let mut house = House::new([kinds, NOBODY, &["clergy"]]);
        house.employ(MONK, "low");
        let mut lost = LostJobs::default();
        lost.add(0, "high".into());
        let day = Day {
            year: 768,
            month: 1,
            quality: None,
        };
        fill_vacated_jobs(&house.rules, &mut house.place, &lost, &day, |_, _, _, _| 0).unwrap();
        house.jobs()[MONK].join(",")
    };
    assert_eq!(lose(MIXED), "low");
    assert_eq!(lose(&["clergy"]), "high");
}

#[test]
fn ck873_a_job_emptied_by_its_limit_on_a_sex_takes_a_worker_from_a_lower_one() {
    let mut house = House::new([&["labourer"]; 3]);
    house.def.methods[0].jobs[0].sex_max = Some(crate::SexShares {
        women: 1000,
        men: 0,
    });
    let mut buildings = house.rules.buildings.iter_mut();
    *buildings.find(|item| item.id == house.def.id).unwrap() = house.def.clone();
    house.place.pops[LABOURER].cells.men.adults = 2;
    house.place.pops[LABOURER].cells.women.adults = 2;
    let entry = &mut house.place.buildings[0].employment[LABOURER];
    assert!(entry.add_sex_job("low", Sex::Woman, 1));
    // The man must leave the best job. He is offered the next, and the woman of the lowest follows him.
    let house = house.settle(&[(LABOURER, "high")]);
    let entry = &house.place.buildings[0].employment[LABOURER];
    let rows = entry.sex_jobs.iter();
    let rows = rows.map(|(job, count)| (job.as_str(), count.women, count.men));
    assert_eq!(rows.collect::<Vec<_>>(), [("high", 1, 0), ("middle", 0, 1)]);
    assert_eq!(entry.workers, 2);
    assert_eq!(house.place.pops[LABOURER].employment[0], *entry);
}

/// Two levels of the best job, of which a pause closes one: the other then has no place for its man any more. The month's forecast
/// puts the lower jobs above it, which the building's own month does not.
#[test]
fn ck873_after_a_pause_the_emptied_job_is_weighed_without_the_old_forecast() {
    let mut house = House::new([&["labourer"], &["labourer"], &["labourer", "clergy"]]);
    let maximum = crate::SexShares {
        women: 1000,
        men: 500,
    };
    let mut buildings = house.rules.buildings.iter_mut();
    let shipped = buildings.find(|item| item.id == house.def.id).unwrap();
    for def in [&mut house.def, shipped] {
        def.methods[0].jobs[0].sex_max = Some(maximum.clone());
        // Another labourers' job, whose only level the pause closes too. Its woman may go on in `low` alone.
        def.methods[3].jobs[0].pop_types = vec!["labourer".into()];
    }
    let place = &mut house.place;
    let building = &mut place.buildings[0];
    for method in [0, 3] {
        let mut record = building.level_records[0].clone();
        record.method = method;
        building.level_records.push(record);
    }
    building.level_records.sort_by_key(|record| record.method);
    for (number, record) in (0..).zip(&mut building.level_records) {
        record.number = number;
    }
    building.method_levels = vec![2, 1, 1, 1, 0];
    building.levels = 5;
    building.wage_offers.insert("closed".into(), 1_000_000);
    place.pops[LABOURER].cells.men.adults = 2;
    place.pops[LABOURER].cells.women.adults = 2;
    let entry = &mut building.employment[LABOURER];
    for (job, sex) in [
        ("high", Sex::Man),
        ("middle", Sex::Woman),
        ("closed", Sex::Woman),
    ] {
        assert!(entry.add_sex_job(job, sex, 1));
    }
    place.pops[LABOURER].employment[0] = entry.clone();
    let people = place.pops.iter().map(|pop| pop.cells.clone());
    let diseases = crate::disease::seed_place(
        &house.rules.diseases.disease,
        &people.collect::<Vec<_>>(),
        &mut ck_sim::Stream::new(42, "ck873", ck_sim::GameTime::from_hours(0)),
        false,
    );
    for (pop, disease) in place.pops.iter_mut().zip(diseases.unwrap()) {
        pop.disease_state = disease;
    }
    let much = |sign: i128, times: i128| ExactRatio::from_signed(sign * times * 1_000_000_000, 1);
    let forecast = [much(0, 1), much(-1, 1), much(1, 2), much(1, 1), much(-1, 1)];
    let day = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    monthly_pause_seeded(
        &house.rules,
        place,
        day,
        &crate::FarmlandQuality::uniform(1000),
        42,
        Some(&[forecast.to_vec()]),
        None,
    )
    .unwrap();
    let building = &place.buildings[0];
    let paused = building.level_records.iter().map(|record| record.paused);
    assert_eq!(
        paused.collect::<Vec<_>>(),
        [false, true, false, false, true]
    );
    // The woman of `middle` goes up. The one just placed in `low` stays there, though it is the lowest.
    let entry = &building.employment[LABOURER];
    let rows = entry.sex_jobs.iter();
    let rows = rows.map(|(job, count)| (job.as_str(), count.women, count.men));
    assert_eq!(rows.collect::<Vec<_>>(), [("high", 1, 0), ("low", 1, 0)]);
    assert_eq!(entry.workers, 2);
    assert_eq!(place.pops[LABOURER].employment[0], *entry);
}
