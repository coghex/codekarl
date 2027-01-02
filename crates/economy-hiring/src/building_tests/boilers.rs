//! One who comes back to a farm with a boiler of bones.

use super::*;
use crate::fixtures::{good as named, level_farms::boiler_farm as farm};

#[test]
fn ck809_one_who_comes_back_is_offered_the_boiler_by_its_spare_fuel() {
    let (mut rules, place) = farm(&["beekeeping", "bone_boiling"], 1000);
    // The boiler gets a job of its own, and tallow so dear that its work earns the most.
    let mut kinds = rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "farm").unwrap();
    let mut methods = kind.methods.iter_mut();
    let boiler = methods.find(|method| method.id == "bone_boiling").unwrap();
    boiler.jobs[0].id = "boiler".into();
    boiler.producer = Some("boiler".into());
    // The owner works with the bees already, and there is room for one more.
    let mut methods = kind.methods.iter_mut();
    let bees = methods.find(|method| method.id == "beekeeping").unwrap();
    bees.jobs[0].places = 2;
    let tallow = named(&rules, "tallow");
    let job_taken = |hearth: u64| {
        let mut place = place.clone();
        place.prices_milli[tallow] *= 1000;
        let offers = &mut place.buildings[0].wage_offers;
        offers.extend(["boiler", "peasant_labour"].map(|job| (job.to_owned(), 0)));
        place.pops[0].consumption.hearth_milli = hearth;
        place.pops[0].stock.fill(0);
        let row = away::AwayRow {
            building: Some(0),
            job: Some("peasant_labour".into()),
            sex: population::Sex::Man,
            count: 1,
            flagged: 1,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        };
        let noon = Date {
            year: 768,
            month: 3,
            day: 5,
            hour: 12,
        };
        let now = ck_sim::GameTime::from_date(noon).unwrap().hours();
        let quality = FarmlandQuality::uniform(1000);
        offer_flagged_returns(&rules, &mut place, 0, &[row], 3, &quality, now).unwrap();
        assert!(place.buildings[0].recipe_state.spare_fuel.is_none());
        let jobs = &place.buildings[0].employment[0].sex_jobs;
        jobs.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(job_taken(1_000_000_000), ["boiler", "peasant_labour"]);
    // A cold home's boiler stands still, so other work comes first.
    assert_eq!(job_taken(0), ["peasant_labour"]);
}
