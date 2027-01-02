//! CK-818: who of a building's own people may take a job of several kinds before the month's hiring.

use super::*;
use crate::fixtures::mixed_house::{House, LABOURER, MONK};
use crate::{
    EconomyState,
    away::AwayRow,
    place_hiring,
    population::{Population, Sex},
};

/// What hiring does in the house.
trait Hires {
    fn offer(self, freed: &[(usize, Option<&str>)]) -> Self;
    fn trim(self, at_work: &[(usize, &str)]) -> Self;
    fn settle(self, at_work: &[(usize, &str)]) -> Self;
    fn month(self) -> Self;
}

impl Hires for House {
    /// Offer the building's jobs to these people, freed from these jobs in this order.
    fn offer(mut self, freed: &[(usize, Option<&str>)]) -> Self {
        let freed = freed
            .iter()
            .map(|&(pop, job)| Freed::worker(pop, Sex::Man, job.map(str::to_owned)));
        offer_released(
            &self.rules,
            &self.place.prices_milli,
            &self.place.pops,
            &mut self.place.buildings,
            0,
            &self.def,
            1,
            31,
            &FarmlandQuality::uniform(1000),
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
            &FarmlandQuality::uniform(1000),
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
            &FarmlandQuality::uniform(1000),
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
            &FarmlandQuality::uniform(1000),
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
        let quality = FarmlandQuality::uniform(1000);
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
    house.def.methods[0].jobs[0].sex_max = Some(SexShares {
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
