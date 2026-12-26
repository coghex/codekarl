//! Hourly death hit and cause selection.

use super::super::*;
#[test]
fn hit_and_cause_draws_use_the_combined_chance_and_weighted_shares() {
    let odds = vec![
        ("cold".into(), ExactRatio::from_signed(1, 8)),
        ("age".into(), ExactRatio::from_signed(3, 8)),
    ];
    assert_eq!(hourly_death_cause(&odds, u64::MAX, 0).unwrap(), None);
    assert_eq!(hourly_death_cause(&odds, 0, 0).unwrap(), Some("cold"));
    assert_eq!(hourly_death_cause(&odds, 0, u64::MAX).unwrap(), Some("age"));
    assert!(hourly_death_cause(&[("bad".into(), ExactRatio::from(-1))], 0, 0).is_err());
}

#[test]
fn rounded_up_hit_bound_falls_back_to_exact_chance_at_the_boundary() {
    let denominator = BigInt::from(1_u8) << 66_usize;
    let odds = vec![
        (
            "cold".into(),
            ExactRatio::new(1.into(), denominator.clone()),
        ),
        ("age".into(), ExactRatio::new(1.into(), denominator)),
    ];
    assert_eq!(hourly_death_cause(&odds, 0, 0).unwrap(), Some("cold"));
    assert_eq!(hourly_death_cause(&odds, 1, 0).unwrap(), None);
    assert_eq!(hourly_death_cause(&odds, 2, 0).unwrap(), None);
}

#[test]
fn empty_live_store_ignores_out_of_calendar_game_time() {
    struct NoPop;
    impl Populations for NoPop {
        fn heads(&self, _: &PopLocator) -> Option<u64> {
            None
        }
        fn culture(&self, _: &PopLocator) -> Option<String> {
            None
        }
        fn distance_m(&self, _: &PopLocator, _: &PopLocator) -> Option<u64> {
            None
        }
        fn move_head(
            &self,
            _: &PopLocator,
            _: &PopLocator,
            _: bool,
        ) -> Result<ck_economy::MoveUndo, Error> {
            Err(Error::MissingPop)
        }
        fn restore_move(&self, _: &ck_economy::MoveUndo) {}
    }
    struct NoArchive;
    impl ArchiveSink for NoArchive {
        fn append(&mut self, _: &Character) -> std::io::Result<()> {
            Ok(())
        }
        fn children_of(&self, _: u64) -> std::io::Result<Vec<u64>> {
            Ok(Vec::new())
        }
    }
    struct NoLog;
    impl LogSink for NoLog {
        fn append(&mut self, _: u64, _: GameTime, _: &str) -> std::io::Result<()> {
            Ok(())
        }
    }
    let rules = ck_economy::fixtures::shipped();
    let events = ck_economy::EventRules::default();
    let mut store = CharacterStore::default();
    let mut archive = NoArchive;
    let mut logs = NoLog;
    let mut world = World {
        rules: &events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed: 0,
        populations: &NoPop,
        archive: &mut archive,
        logs: &mut logs,
    };
    store
        .run_hourly_deaths(&mut world, GameTime::from_hours(u64::MAX), &BTreeMap::new())
        .unwrap();
}
