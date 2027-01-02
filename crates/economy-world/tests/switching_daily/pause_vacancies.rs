//! A job that the month's pause empties (CK-873).

use super::*;
use crate::{
    fixtures::mixed_house::{House, LABOURER},
    population::Sex,
};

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
