//! A pause of a growing field, and the records a load refuses.

use ck_economy::bigint::Big;
use ck_economy::{
    EconomyState, Employment, FarmlandQuality, level_job_pools, rehydrate_market_prices,
};
use ck_economy_production::internal::production_validation::check_level_records;
use ck_economy_production::validate_switch_years;
use ck_economy_switching::internal::monthly_pause_seeded;
use ck_economy_world::fixtures::shipped_production_fixture;
use ck_sim::{Canonical, Date};

#[test]
fn growing_field_restores_saved_maturity_only_for_a_pause_shorter_than_a_year() {
    for (saved, reopen_year, reopen_month, expected) in [
        (13, 768, 8, 13),
        (5, 768, 8, 5),
        (13, 769, 4, 13),
        (13, 769, 5, 0),
        (5, 769, 6, 0),
    ] {
        let (rules, mut place) = ck_economy_world::fixtures::two_producers(100, "oats");
        place.prices_milli.fill(1000);
        place.buildings.truncate(1);
        for pop in &mut place.pops {
            pop.employment.truncate(1);
        }
        place.pops[0].workers = 10;
        place.pops[1].workers = 1;
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let job = def.methods[0].jobs[0].id.clone();
        let building = &mut place.buildings[0];
        building.abandoned = false;
        building.heir = Some(1);
        building.level_records[0].paydays = saved;
        building.wage_offers = level_job_pools(def, &vec![1; def.methods.len()])
            .unwrap()
            .into_iter()
            .map(|p| (p.job.id, u64::MAX / 100))
            .collect();
        building.employment.fill(Employment::default());
        building.employment[0].jobs.insert(job, 1);
        building.employment[0].workers = 1;
        place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
        let pause_date = Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(
            &rules,
            &mut place,
            pause_date,
            &FarmlandQuality::uniform(1000),
            0,
            None,
            None,
        )
        .unwrap();
        let record = &place.buildings[0].level_records[0];
        assert!(record.paused);
        assert_eq!(record.paydays_at_pause, Some(saved));
        assert_eq!(record.paused_month, Some((768, 5)));
        assert!(record.unpaid_work.values().all(|v| *v == Big::default()));
        let mut state = shipped_production_fixture(&rules);
        state.places = vec![place];
        assert!(validate_switch_years(&state, 768, 4).is_err());
        assert!(validate_switch_years(&state, 768, 5).is_ok());
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let mut corrupt = state.places[0].buildings[0].clone();
        corrupt.level_records[0].paused_month = None;
        assert!(check_level_records(&rules, def, &corrupt, "farm").is_err());
        let mut restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        rehydrate_market_prices(&rules, &mut restored).unwrap();
        let mut place = restored.places.into_iter().next().unwrap();
        assert_eq!(
            place.buildings[0].level_records[0].paused_month,
            Some((768, 5))
        );
        assert_eq!(
            place.buildings[0].level_records[0].paydays_at_pause,
            Some(saved)
        );
        place.buildings[0]
            .wage_offers
            .values_mut()
            .for_each(|offer| *offer = 0);
        let date = Date {
            year: reopen_year,
            month: reopen_month,
            day: 1,
            hour: 12,
        };
        monthly_pause_seeded(
            &rules,
            &mut place,
            date,
            &FarmlandQuality::uniform(1000),
            0,
            None,
            None,
        )
        .unwrap();
        let record = &place.buildings[0].level_records[0];
        assert!(!record.paused);
        assert_eq!(record.paydays, expected);
        assert_eq!(record.paydays_at_pause, None);
        assert_eq!(record.paused_month, None);
    }
}
