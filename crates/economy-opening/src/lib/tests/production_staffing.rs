//! Tests for production staffing.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The split's staffing and its opening are witnessed on one nunnery."
)]
fn nunnery_split_keeps_flax_on_nuns_and_offers_no_water_method() {
    let rules = shipped_rules();
    let nunnery = rules.buildings.iter().find(|b| b.id == "nunnery").unwrap();
    let farm = nunnery
        .methods
        .iter()
        .find(|m| m.id == "nunnery_farming")
        .unwrap();
    for good in ["honey", "beeswax", "ale", "mead", "vegetables", "herbs"] {
        assert!(!farm.annual_output.contains_key(good), "{good}");
    }
    assert_eq!(farm.annual_output["flax"], 300);
    assert_eq!(farm.made_by["flax"], "nuns");
    assert_eq!(
        (
            farm.annual_output["oats"],
            farm.annual_output["barley"],
            farm.annual_output["peas_beans"],
            farm.annual_output["apples"]
        ),
        (777, 129, 15, 78)
    );
    for id in ["monastic_garden", "beekeeping", "brewing", "mead_making"] {
        let method = nunnery.methods.iter().find(|m| m.id == id).unwrap();
        let job = method.jobs.iter().find(|j| j.id == "nuns").unwrap();
        assert_eq!(job.places, 1);
        let max = job.sex_max.as_ref().unwrap();
        assert_eq!((max.women, max.men), (1000, 0), "{id}");
    }
    let mut counts = vec![0; nunnery.methods.len()];
    counts[0] = 1;
    let pools = level_job_pools(nunnery, &counts).unwrap();
    for (nuns, expected) in [(0, (0, 2)), (2, (2, 2))] {
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("field_hands".into(), 5), ("nuns".into(), nuns)]),
            workers: 5 + nuns,
            labour: BTreeMap::new(),
        };
        let staffed = pool_staffing(&pools, &[entry], &[0], 1).unwrap();
        assert_eq!(
            good_staffing(farm, "flax", &pools, &staffed, 1, 1000).unwrap(),
            expected
        );
    }
    let land = LandCounts {
        sea: 5,
        lake: 5,
        shore: 5,
        cliff: 5,
        river: true,
        marine_island: true,
        land_cells: BTreeMap::from([("pasture".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
        ..LandCounts::default()
    };
    let choices = level_candidates(
        &rules,
        nunnery,
        &land,
        5,
        &FarmlandQuality::uniform(550),
        &vec![0; nunnery.methods.len()],
        None,
        5,
        &[],
        None,
        (768, 10),
        None,
    )
    .unwrap();
    assert!(
        choices
            .iter()
            .all(|c| spread(&nunnery.methods[c.index].id).is_none())
    );
    let mut opening_land = land.clone();
    let mut budget = land_claims::LandBudget::new(&opening_land);
    let mut demand = StartDemand::fixture(&rules, 1_000_000, 0);
    let site = Site {
        rules: &rules,
        building: nunnery,
        quality_pm: &FarmlandQuality::uniform(550),
        culture: None,
        calendar: (768, 10),
    };
    let mut ground = Ground {
        land: &mut opening_land,
        sea: 5,
        budget: Some(&mut budget),
        free: None,
        hands: None,
    };
    let mut placing = Placing::new(&site, 3, &mut ground, None).unwrap();
    placing
        .fill(&site, 3, &mut ground, &mut demand, None)
        .unwrap();
    let assignment = placing.finish(&site).unwrap();
    assert!(!assignment.level_records.is_empty());
    assert!(
        assignment
            .level_records
            .iter()
            .all(|record| spread(&nunnery.methods[record.method as usize].id).is_none())
    );
}
