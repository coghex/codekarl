//! The economy view the core publishes (milestone 9, slice 3): when it is built, the revision it carries and what a load does.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::{Harness, World};
use crate::game::controls::Control;
use crate::game::core::{SaveCall, SaveReply};
use crate::game::view::{EconomyView, PlaceView};
use ck_sim::{Date, GameTime};

/// The builder, and the folds it was asked to build from.
type Recording = (
    Box<dyn Fn(&World, Date) -> EconomyView + Send>,
    Arc<Mutex<Vec<(u64, Date)>>>,
);

/// A view builder that puts the state's hourly fold in a place's `workers`, and notes each fold it was asked to build from.
fn recording_views() -> Recording {
    let built = Arc::new(Mutex::new(Vec::new()));
    let noting = Arc::clone(&built);
    let views = Box::new(move |world: &World, date: Date| {
        noting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((world.hourly, date));
        EconomyView {
            places: vec![PlaceView {
                id: "fixture".to_owned(),
                workers: world.hourly,
                ..PlaceView::default()
            }],
            ..EconomyView::default()
        }
    });
    (views, built)
}

fn folds(built: &Mutex<Vec<(u64, Date)>>) -> Vec<u64> {
    built
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|(hourly, _)| *hourly)
        .collect()
}

fn dates(built: &Mutex<Vec<(u64, Date)>>) -> Vec<Date> {
    built
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|(_, date)| *date)
        .collect()
}

fn workers_of(snapshot: &crate::game::slot::SimSnapshot) -> u64 {
    snapshot
        .economy
        .as_ref()
        .expect("the snapshot carries a view")
        .place("fixture")
        .expect("the place is in the view")
        .workers
}

#[test]
fn the_first_snapshot_carries_the_starting_view_as_revision_one() {
    let (views, built) = recording_views();
    let start = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 0,
    };
    let time = GameTime::from_date(start).expect("the fixture date is valid");
    let harness = Harness::with_views_starting_at(42, time, views);
    let published = harness.published();
    assert_eq!(published.len(), 1, "one snapshot at the start");
    assert_eq!(published[0].economy_revision, 1);
    assert_eq!(
        workers_of(&published[0]),
        0,
        "built from the starting state"
    );
    assert_eq!(folds(&built), [0]);
    assert_eq!(dates(&built), [published[0].date]);
    assert_eq!(published[0].date, start);
}

#[test]
fn a_core_without_a_view_builder_publishes_revision_zero_and_no_view() {
    let harness = Harness::new(42);
    let snapshot = harness.published().remove(0);
    assert_eq!((snapshot.economy_revision, snapshot.economy), (0, None));
}

#[test]
fn the_view_is_rebuilt_after_each_noon_and_supper_tick() {
    let (views, built) = recording_views();
    let start = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 0,
    };
    let time = GameTime::from_date(start).expect("the fixture date is valid");
    let mut harness = Harness::with_views_starting_at(42, time, views);
    harness.run_at(1);
    // Hours 0 to 11 of the first day run: no noon yet, so still the starting view.
    for _ in 0..12 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(harness.core.snapshot().economy_revision, 1);
    assert_eq!(folds(&built).len(), 1);
    // The noon tick runs: all of the day's systems have run, and the view is built from what they left.
    harness.wake(Duration::from_secs(1));
    let noon = harness.core.snapshot();
    assert_eq!(noon.date.hour, 13, "the hour that runs next");
    assert_eq!(
        noon.date,
        Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 13
        }
    );
    assert_eq!(noon.economy_revision, 2);
    assert_eq!(folds(&built).len(), 2);
    assert_eq!(dates(&built)[1], noon.date);
    assert_ne!(
        workers_of(&noon),
        0,
        "the hourly fold has moved since the start"
    );
    assert_eq!(workers_of(&noon), folds(&built)[1]);
    // The view holds through 18:00, then includes the settled supper at 19:00.
    for _ in 0..5 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(harness.core.snapshot().economy_revision, 2);
    harness.wake(Duration::from_secs(1));
    let supper = harness.core.snapshot();
    assert_eq!(supper.date.hour, 19);
    assert_eq!(supper.economy_revision, 3);
    assert_eq!(supper.history_revision, noon.history_revision);
    assert_eq!(dates(&built)[2], supper.date);
    for _ in 0..5 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(harness.core.snapshot().economy_revision, 3);
    for _ in 0..12 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(
        harness.core.snapshot().economy_revision,
        3,
        "hours 0 to 11 build nothing"
    );
    harness.wake(Duration::from_secs(1));
    assert_eq!(harness.core.snapshot().economy_revision, 4);
    // Every revision published rose by one and was published with its view, whatever the hours in between published.
    let mut last = 0;
    for snapshot in harness.published() {
        assert!(snapshot.economy_revision >= last);
        assert!(
            snapshot.economy_revision <= last + 1,
            "revisions never skip"
        );
        last = snapshot.economy_revision;
        assert!(snapshot.economy.is_some());
    }
    assert_eq!(last, 4);
}

#[test]
fn a_load_builds_a_new_revision_from_the_loaded_state_and_revisions_never_go_back() {
    let (views, built) = recording_views();
    let mut harness = Harness::with_views(42, views);
    harness.run_at(1);
    // Past the first noon, so the saved state is not the starting one.
    for _ in 0..13 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(harness.core.snapshot().economy_revision, 2);
    let saved_fold = folds(&built)[1];
    harness.control(Control::Quicksave);
    // Later days run and move the revision on; then the load replaces the state with the saved one.
    for _ in 0..(24 * 2) {
        harness.wake(Duration::from_secs(1));
    }
    let before_load = harness.core.snapshot();
    assert!(before_load.economy_revision >= 4);
    harness.control(Control::Quickload);
    let loaded = harness.core.snapshot();
    assert_eq!(
        loaded.economy_revision,
        before_load.economy_revision + 1,
        "a load is a new view under the next revision"
    );
    // The loaded state is the one saved straight after the first noon tick, which the second view was built from: the load's view
    // is newer and equal in content to it.
    assert_eq!(workers_of(&loaded), saved_fold);
    assert_ne!(workers_of(&loaded), workers_of(&before_load));
    assert_eq!(
        harness.published().last().map(|s| s.economy_revision),
        Some(loaded.economy_revision),
        "the load's view is published"
    );
    assert_eq!(dates(&built).last(), Some(&loaded.date));
}

#[test]
fn a_quickload_before_noon_rebuilds_the_view_with_the_unrun_payday_date() {
    let (views, built) = recording_views();
    let date = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    };
    let time = GameTime::from_date(date).expect("the fixture date is valid");
    let mut harness = Harness::with_views_starting_at(42, time, views);
    harness.control(Control::Quicksave);
    harness.control(Control::Quickload);
    assert_eq!(dates(&built).last(), Some(&date));
}

#[test]
fn the_world_number_starts_at_zero_and_rises_with_every_load_and_never_falls() {
    let (views, _) = recording_views();
    let mut harness = Harness::with_views(42, views);
    assert_eq!(
        harness.core.snapshot().world,
        0,
        "the session's first world"
    );
    assert_eq!(harness.published()[0].world, 0);
    // A quickload with no quicksave is refused: nothing is replaced, so the world stands.
    harness.control(Control::Quickload);
    assert_eq!(harness.core.snapshot().world, 0);
    harness.control(Control::Quicksave);
    harness.control(Control::Quickload);
    assert_eq!(harness.core.snapshot().world, 1, "a quickload");
    assert!(matches!(
        harness.save_call(SaveCall::New("Named".to_owned())),
        SaveReply::Finished(Ok(()))
    ));
    assert!(matches!(
        harness.save_call(SaveCall::Load("named.cksave".to_owned())),
        SaveReply::Finished(Ok(()))
    ));
    assert_eq!(harness.core.snapshot().world, 2, "a named load");
    assert_eq!(
        super::storage::guarded_load(&mut harness, "named.cksave"),
        Ok(())
    );
    assert_eq!(harness.core.snapshot().world, 3, "a guarded load");
    // A refused guarded load replaces nothing.
    assert!(super::storage::guarded_load(&mut harness, "missing.cksave").is_err());
    assert_eq!(harness.core.snapshot().world, 3);
    // Days that run change no world; every published snapshot carries a world no lower than the one before.
    harness.run_at(1);
    for _ in 0..30 {
        harness.wake(Duration::from_secs(1));
    }
    assert_eq!(harness.core.snapshot().world, 3);
    let worlds: Vec<u64> = harness.published().iter().map(|s| s.world).collect();
    assert!(
        worlds.windows(2).all(|pair| pair[0] <= pair[1]),
        "{worlds:?}"
    );
    assert_eq!(worlds.last(), Some(&3));
}

#[test]
fn a_quickload_then_a_resume_before_the_ui_reads_still_shows_the_risen_world_number() {
    let (views, _) = recording_views();
    let mut harness = Harness::with_views(42, views);
    harness.control(Control::Quicksave);
    harness.control(Control::Quickload);
    let after_load = harness.core.snapshot();
    assert_eq!(
        after_load.paused,
        Some(crate::game::slot::PauseReason::Load)
    );
    // The player resumes at once: latest wins, so the snapshot of the load is replaced by one that is unpaused.
    harness.run_at(1);
    let latest = harness.published().last().cloned().expect("a snapshot");
    assert_eq!(latest.paused, None, "the pause reason has changed again");
    assert_eq!(latest.world, 1, "the risen number is still carried");
    assert!(latest.differs_from(&{
        let mut before = latest.clone();
        before.world = 0;
        before
    }));
}

fn food_month_sample(year: u16, month: u8, pm: u64) -> crate::game::history::MonthRecord {
    crate::game::history::MonthRecord {
        year,
        month,
        places: vec![crate::game::history::PlaceRecord {
            id: "fixture".to_owned(),
            tag: None,
            people: 10,
            workers: 6,
            dependents: 4,
            food_year_pm: Some(pm),
            births: 0,
            deaths: 0,
            goods: Vec::new(),
            pops: Vec::new(),
        }],
    }
}

fn food_summary_of(
    snapshot: &crate::game::slot::SimSnapshot,
) -> &crate::game::view::PlaceFoodSummaryView {
    &snapshot
        .economy
        .as_ref()
        .unwrap()
        .place("fixture")
        .unwrap()
        .food_summary
}

#[test]
fn history_attachment_advances_revision_and_day_two_midnight_transitions_anchor() {
    use crate::game::history::Recorder;
    let _quiet = crate::boundary::supervisor::spawn_guard();
    let start = Date {
        year: 768,
        month: 12,
        day: 1,
        hour: 23,
    };
    let (views, _) = recording_views();
    let mut harness =
        Harness::with_views_starting_at(42, GameTime::from_date(start).unwrap(), views);
    let mut rec = Recorder::new(&harness.saves, 55, (768, 10));
    rec.record(food_month_sample(768, 10, 910));
    rec.record(food_month_sample(768, 11, 1080));

    // Start at Dec 1 23:00 (after Nov 768 closed): attaching history must advance economy_revision
    // and publish the Oct 768 (back=2) anchor under the new revision rather than mutating rev 1.
    let rev_before = harness.core.snapshot().economy_revision;
    harness.core = harness
        .core
        .with_history(rec, Box::new(|_, y, m| food_month_sample(y, m, 1150)));
    let after_attach = harness.core.snapshot();
    assert_eq!(after_attach.economy_revision, rev_before + 1);
    let day1 = food_summary_of(&after_attach);
    assert_eq!(day1.previous_sustainability_pm, Some(910));
    assert_eq!(day1.previous_month, Some((768, 10)));

    // Stepping 23:00 -> Dec 2 00:00 refreshes economy_revision and switches anchor to Nov 768.
    harness.core.step_for_tests();
    let at_day2 = harness.core.snapshot();
    assert_eq!(
        at_day2.date,
        Date {
            year: 768,
            month: 12,
            day: 2,
            hour: 0
        }
    );
    assert_eq!(at_day2.economy_revision, after_attach.economy_revision + 1);
    let day2 = food_summary_of(&at_day2);
    assert_eq!(day2.previous_sustainability_pm, Some(1080));
    assert_eq!(day2.previous_month, Some((768, 11)));
}
