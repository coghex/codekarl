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
        settle_sex_jobs(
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
