//! CK-493 (rules 5 and 8): a party waits at a tidal stretch for the tide, on the way in and on the way out, and a party that stands at
//! a shut strand is a valid saved state.
//!
//! The tide is a fixture's: one daily wave at 45 degrees north (so it is shut for about half of every day), and the cases search the
//! hours for the ones they need (a shut hour after the party reaches the strand, an open one, the pair at the boundary) rather than
//! fixing a calendar, so what they check is the rule and not the wave. Each trip is walked by the economy's own hourly and daily steps.

use super::expedition::{Delays, ratio};
use super::expedition_tests::{at, date_of, hours, the_plan, tick, trip_expedition, two_places};
use super::fixtures::clipped_way;
use super::fixtures::{PEASANT, herd_rules};
use super::*;
use ck_sim::tide::{Tide, TideComponent, TideKind, TideRules};
use ck_sim::{Canonical, Reader};

/// The place whose tide gates the fixture's strand, in ten-thousandths of a degree.
const STRAND: [i32; 2] = [450_000, 0];

fn tide(level: i64) -> Tide {
    Tide::shipped(TideRules {
        twice_daily_gain_thousandths: 0,
        open_thousandths: level,
        components: vec![TideComponent {
            name: "K1".into(),
            kind: TideKind::Daily,
            speed_millionths: 15_041_069,
            strength: 1000,
        }],
    })
    .unwrap()
}

fn open(tide: &Tide, hour: u64) -> bool {
    tide.is_open(&tide.place(STRAND[0], STRAND[1]), hour)
}

/// A leg of land that takes `hours` whatever the pace.
fn walk(hours: u64) -> Leg {
    Leg {
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(u128::from(hours), 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
        tide: None,
    }
}

/// A tidal stretch of no length whose planned wait (the worst the tide can give) is `wait` hours.
fn strand(wait: u64) -> Leg {
    Leg {
        fixed: ratio(u128::from(wait), 1),
        delays: Delays::AtStart,
        key: [1, 0, 0, 0],
        tide: Some(STRAND),
        ..walk(0)
    }
}

/// A tidal stretch with a length: `work` over a speed of 1,500 metres an hour, after its planned wait.
fn long_strand(wait: u64, work: u128) -> Leg {
    Leg {
        terms: vec![Term {
            work: ratio(work, 1),
            speed: Speed::Plain(1500),
        }],
        path: vec![[0, 0], [200, 0]],
        ..strand(wait)
    }
}

/// The rules at a level of the tide, and a place with a trade ready to order.
fn world(level: i64) -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    fixtures::save_fixture_prices(&mut state);
    rules.tide = Some(tide(level));
    (rules, state)
}

/// What a trip is at the end of each of its ticks: the leg it is on, how far along it and its phase.
type Seen = (u64, u32, Hours, Phase);

/// Orders `plan` at hour `left` and runs `count` ticks from it, the job starting in the hour's step (so it moves from the next), checking
/// at every clock that the state is valid live and after a save, and that a loaded state goes on as the live one does.
fn run(rules: &Rules, state: &mut EconomyState, plan: Plan, left: u64, count: u64) -> Vec<Seen> {
    state.order_trade(rules, 0, PEASANT, plan, left).unwrap();
    let mut seen = Vec::new();
    for hour in left..left + count {
        let mut loaded = roundtrip(rules, state);
        tick(rules, state, date_of(hour));
        tick(rules, &mut loaded, date_of(hour));
        assert_eq!(&loaded, state, "a loaded game goes on as the live one does");
        validate_trade_state_at(rules, state, hour + 1).unwrap();
        validate_trade_state_at(rules, &roundtrip(rules, state), hour + 1).unwrap();
        // A trip that is home is gone from the place.
        let Some(trip) = state.places[0].trade.expeditions.first() else {
            break;
        };
        seen.push((hour, trip.leg, trip.done.clone(), trip.phase));
    }
    seen
}

fn roundtrip(rules: &Rules, state: &EconomyState) -> EconomyState {
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(rules, &mut loaded).unwrap();
    loaded
}

/// The first tick after which the trip is past leg `leg` (it is on a later one, or has arrived).
fn passed(seen: &[Seen], leg: u32) -> Option<u64> {
    seen.iter()
        .find(|(_, on, _, phase)| *on > leg || *phase != Phase::Outbound)
        .map(|(hour, ..)| *hour)
}

/// The first hour of a day, searched from the calendar's March 10, at which `wanted` holds of the hours around it.
fn find(wanted: impl Fn(u64) -> bool) -> u64 {
    let from = hours(at(10, 13));
    (from..from + 400)
        .find(|hour| hour % 24 != 12 && wanted(*hour))
        .expect("an hour of that kind in the fixture's tide")
}

/// A walk of two hours to a strand and the leg after it: the party leaves in hour `left`, moves in `left + 1` and `left + 2`, and stands
/// at the strand (its travel used up) when the tick of `left + 2` has run.
fn out_plan(rules: &Rules, stretch: Leg) -> Plan {
    let mut plan = the_plan(rules, 1, 5);
    plan.out = vec![walk(2), stretch, walk(1)];
    plan
}

#[test]
fn a_party_reaching_the_strand_in_a_shut_hour_stands_there_until_the_first_open_hour_and_crosses_then()
 {
    let tide = tide(0);
    // Shut when it first has travel left at the strand (left + 3), and for at least one more hour.
    let left = find(|hour| !open(&tide, hour + 3) && !open(&tide, hour + 4));
    let (rules, mut state) = world(0);
    let plan = out_plan(&rules, strand(5));
    let seen = run(&rules, &mut state, plan, left, 40);
    let first_open = (left + 3..left + 400)
        .find(|hour| open(&tide, *hour))
        .unwrap();
    assert!(first_open > left + 3, "it waited");
    for (hour, leg, done, phase) in &seen {
        if (left + 2..first_open).contains(hour) {
            assert_eq!(
                (*leg, done, *phase),
                (1, &ratio(0, 1), Phase::Outbound),
                "standing at the strand after the tick of {hour}"
            );
        }
    }
    assert_eq!(
        passed(&seen, 1),
        Some(first_open),
        "it crosses in the first open hour"
    );
}

#[test]
fn a_party_reaching_the_strand_in_an_open_hour_with_travel_left_crosses_in_that_hour() {
    let tide = tide(0);
    let left = find(|hour| open(&tide, hour + 3));
    let (rules, mut state) = world(0);
    let plan = out_plan(&rules, strand(5));
    let seen = run(&rules, &mut state, plan, left, 12);
    assert_eq!(passed(&seen, 1), Some(left + 3), "no wait at all");
}

#[test]
fn the_forecast_names_at_every_clock_the_hour_the_way_over_a_strand_then_ends_in() {
    let tide = tide(0);
    for shut in [true, false] {
        let left = find(|hour| open(&tide, hour + 3) != shut && open(&tide, hour + 4) != shut);
        let (rules, mut state) = world(0);
        let plan = out_plan(&rules, strand(5));
        state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
        tick(&rules, &mut state, date_of(left));
        let (mut clock, mut ends) = (left + 1, Vec::new());
        while trip_expedition(&state).phase == Phase::Outbound {
            let trip = trip_expedition(&state);
            let steps = trip.remaining_steps(&rules, clock).unwrap();
            ends.push(clock + steps - 1 - left);
            tick(&rules, &mut state, date_of(clock));
            clock += 1;
        }
        let arrived = trip_expedition(&state).arrived.unwrap() - left;
        assert_eq!(
            arrived > 4,
            shut,
            "it stood at the strand only when it was shut"
        );
        assert_eq!(ends, vec![arrived; ends.len()], "shut on arrival: {shut}");
    }
}

#[test]
fn a_way_longer_than_the_forecast_walks_is_given_the_hours_planning_counts() {
    let tide = tide(0);
    // The strand is open when it is reached, so the way would really end sooner than planned.
    let left = find(|hour| open(&tide, hour + 1001));
    let (rules, mut state) = world(0);
    let mut plan = out_plan(&rules, strand(5));
    plan.out[0] = walk(1000);
    state.order_trade(&rules, 0, PEASANT, plan, left).unwrap();
    tick(&rules, &mut state, date_of(left));
    let trip = trip_expedition(&state);
    assert_eq!(trip.remaining_hours(&rules), Some(ratio(1006, 1)));
    assert_eq!(trip.remaining_steps(&rules, left + 1), Some(1006));
}

#[test]
fn a_party_that_reaches_a_strand_of_no_length_at_the_end_of_an_open_tick_does_not_cross_on_that_hours_tide()
 {
    let tide = tide(0);
    // Open in the tick it uses its travel up at the strand, shut in the next.
    let left = find(|hour| open(&tide, hour + 2) && !open(&tide, hour + 3));
    let (rules, mut state) = world(0);
    let plan = out_plan(&rules, strand(5));
    let seen = run(&rules, &mut state, plan, left, 40);
    let after_arrival = seen.iter().find(|(hour, ..)| *hour == left + 2).unwrap();
    assert_eq!(
        (after_arrival.1, &after_arrival.2),
        (1, &ratio(0, 1)),
        "it stands at the strand though the hour was open: the tick's travel was used up"
    );
    let first_open = (left + 3..left + 400)
        .find(|hour| open(&tide, *hour))
        .unwrap();
    assert!(first_open > left + 3);
    assert_eq!(passed(&seen, 1), Some(first_open));
}

#[test]
fn a_party_on_a_stretch_that_has_length_goes_on_to_its_end_when_the_stretch_shuts() {
    let tide = tide(0);
    // Open when it enters (left + 3), then shut for the next three hours.
    let left =
        find(|hour| open(&tide, hour + 3) && (4..=6).all(|after| !open(&tide, hour + after)));
    let (rules, mut state) = world(0);
    let stretch = long_strand(5, 4500);
    let plan = out_plan(&rules, stretch.clone());
    let seen = run(&rules, &mut state, plan, left, 12);
    let pace = trip_expedition(&state).pace_pm;
    // The planned wait is not walked: the stretch takes its own length's hours.
    let needed = Leg {
        fixed: ratio(0, 1),
        ..stretch
    }
    .hours(pace);
    // The entry costs no travel: from the tick it enters in, every hour is an hour of walking, shut or open.
    let ticks = u64::try_from(needed.ceil().to_integer()).unwrap();
    assert!(ticks >= 3, "the walk outlasts the open hour");
    assert_eq!(passed(&seen, 1), Some(left + 3 + ticks - 1));
    let mut last = ratio(0, 1);
    for (hour, leg, done, _) in &seen {
        if (left + 3..left + 3 + ticks - 1).contains(hour) {
            assert_eq!(*leg, 1);
            assert!(*done > last, "it walks on in hour {hour}");
            last = done.clone();
        }
    }
}

/// A noon at which the strand is shut and stays shut for the next hour, from the March 10 of the calendar.
fn shut_noon(tide: &Tide) -> u64 {
    (hours(at(10, 12))..)
        .step_by(24)
        .find(|noon| !open(tide, *noon) && !open(tide, noon + 1))
        .unwrap()
}

/// A trip to the destination, 7 hours before `noon`, that waits there for the noon's exchange and starts back over the strand.
fn homeward_over_the_strand(rules: &Rules, noon: u64) -> Plan {
    let mut plan = the_plan(rules, 1, 5);
    // Four fish complete the first market exchange, so the return starts at this noon.
    plan.wanted[fixtures::good(rules, "white_fish")] = 4;
    plan.out = vec![walk(2)];
    plan.back = vec![strand(5), walk(3)];
    assert_eq!(noon % 24, 12);
    plan
}

#[test]
fn a_party_leaving_a_tidal_place_waits_for_the_tide_the_same_way() {
    let tide = tide(0);
    let noon = shut_noon(&tide);
    let (rules, mut state) = world(0);
    let plan = homeward_over_the_strand(&rules, noon);
    // It arrives at 07:00 and leaves in the noon's exchange, in a shut hour.
    let left = noon - 7;
    let seen = run(&rules, &mut state, plan, left, 7 + 30);
    let first_open = (noon..noon + 400).find(|hour| open(&tide, *hour)).unwrap();
    assert!(first_open > noon + 1, "the strand was shut when it set out");
    let homeward: Vec<_> = seen
        .iter()
        .filter(|(.., phase)| *phase == Phase::Homeward)
        .collect();
    assert!(
        homeward.iter().any(|(hour, ..)| *hour == noon),
        "it was homeward in the noon it left"
    );
    for (hour, leg, done, _) in &homeward {
        if *hour < first_open {
            assert_eq!(
                (*leg, done),
                (0, &ratio(0, 1)),
                "standing at the strand in hour {hour}"
            );
        }
    }
    // It crossed the strand and walked home in the first open hour.
    let last = seen.last().map(|(hour, ..)| *hour).unwrap();
    assert!(
        last >= first_open,
        "it is still on the way after the tide opened: {seen:?}"
    );
    assert!(
        seen.iter()
            .any(|(hour, leg, _, _)| *hour >= first_open && *leg == 1),
        "it crossed in the first open hour"
    );
}

/// What the trip holds that waiting changes: the supplies it has eaten and the wear its vehicles have taken.
fn held(state: &EconomyState) -> (Vec<u64>, Vec<Hours>, Option<u64>, bool) {
    let trip = trip_expedition(state);
    (
        trip.supplies.clone(),
        trip.vehicles
            .iter()
            .map(|vehicle| vehicle.worn_hours.clone())
            .collect(),
        trip.fed,
        trip.gone,
    )
}

#[test]
fn a_shut_run_that_spans_a_noon_is_that_many_hours_of_the_trip_spent_standing() {
    let tide = tide(0);
    // A shut run that holds a noon: the party reaches the strand at 10:00 and waits through noon until the tide opens.
    let noon = (hours(at(10, 12))..)
        .step_by(24)
        .find(|noon| (noon - 2..=noon + 1).all(|hour| !open(&tide, hour)))
        .unwrap();
    let left = noon - 5;
    let (rules, mut standing) = world(0);
    let mut plan = out_plan(&rules, strand(12));
    plan.out = vec![walk(2), strand(12), walk(30)];
    // The twin waits the same hours as a leg of its own, with no tide.
    let first_open = (left + 3..left + 400)
        .find(|hour| open(&tide, *hour))
        .unwrap();
    let waited = first_open - (left + 3);
    assert!(waited >= 4 && (left + 3..first_open).any(|hour| hour % 24 == 12));
    let (twin_rules, mut twin) = world(0);
    let mut twin_plan = plan.clone();
    twin_plan.out = vec![walk(2), walk(waited), walk(30)];
    run(&rules, &mut standing, plan, left, 3 + waited + 8);
    run(&twin_rules, &mut twin, twin_plan, left, 3 + waited + 8);
    assert_eq!(
        held(&standing),
        held(&twin),
        "the meals and the wear of {waited} hours standing are those of {waited} hours of walking"
    );
    assert!(
        held(&standing).2.is_some(),
        "the noon's meal was eaten while it stood"
    );
}

#[test]
fn a_noon_departure_that_waits_at_a_shut_strand_is_a_valid_saved_state_and_goes_on_as_the_unbroken_game_does()
 {
    let tide = tide(0);
    // Set out at a noon whose hour is shut, from a home whose way starts at the strand.
    let noon = (hours(at(10, 12))..)
        .step_by(24)
        .find(|noon| !open(&tide, *noon) && !open(&tide, noon + 1))
        .unwrap();
    let (rules, mut state) = world(0);
    let mut plan = the_plan(&rules, 1, 5);
    plan.out = vec![strand(5), walk(4)];
    state.order_trade(&rules, 0, PEASANT, plan, noon).unwrap();
    tick(&rules, &mut state, date_of(noon));
    let trip = trip_expedition(&state);
    assert!(trip.daily, "it left in the noon's daily step");
    assert_eq!(
        (trip.leg, &trip.done),
        (0, &ratio(0, 1)),
        "and has not moved: the strand was shut"
    );
    validate_trade_state_at(&rules, &state, noon + 1).unwrap();
    let mut loaded = roundtrip(&rules, &state);
    validate_trade_state_at(&rules, &loaded, noon + 1).unwrap();
    // It is on its way, and not waiting for the market at its destination.
    assert_eq!(trip_expedition(&loaded).phase, Phase::Outbound);
    let first_open = (noon..noon + 400).find(|hour| open(&tide, *hour)).unwrap();
    for hour in noon + 1..first_open {
        tick(&rules, &mut state, date_of(hour));
        tick(&rules, &mut loaded, date_of(hour));
        assert_eq!(trip_expedition(&state).leg, 0, "still at the strand");
        validate_trade_state_at(&rules, &state, hour + 1).unwrap();
        validate_trade_state_at(&rules, &loaded, hour + 1).unwrap();
    }
    tick(&rules, &mut state, date_of(first_open));
    tick(&rules, &mut loaded, date_of(first_open));
    assert_eq!(
        loaded, state,
        "the loaded game crossed when the unbroken one did"
    );
    assert!(
        trip_expedition(&state).leg >= 1,
        "it crossed in the first open hour"
    );

    // The same unmoved state under a tide that was open at the noon it left is refused: it would have moved.
    let (open_rules, _) = world(1000);
    let mut forged = roundtrip(&rules, &state);
    {
        let trip = &mut forged.places[0].trade.expeditions[0];
        trip.leg = 0;
        trip.done = ratio(0, 1);
        trip.left = noon;
        trip.daily = true;
    }
    assert!(validate_trade_state_at(&open_rules, &forged, noon + 1).is_err());
}

#[test]
fn a_game_saved_while_a_party_waits_homeward_and_loaded_goes_on_as_the_unbroken_game_does() {
    // The way back over the strand, shut at the noon it sets out, with each hour saved and loaded (the checks of `run`).
    let tide = tide(0);
    let noon = shut_noon(&tide);
    let (rules, mut state) = world(0);
    let plan = homeward_over_the_strand(&rules, noon);
    let seen = run(&rules, &mut state, plan, noon - 7, 7 + 30);
    assert!(
        seen.iter()
            .any(|(hour, _, _, phase)| *hour == noon + 1 && *phase == Phase::Homeward),
        "it is waiting homeward on the island side an hour after it set out: {seen:?}"
    );
    // And over the strand both ways in one trip.
    let left = find(|hour| !open(&tide, hour + 3) && !open(&tide, hour + 4));
    let (rules, mut state) = world(0);
    let mut plan = the_plan(&rules, 1, 5);
    plan.out = vec![walk(2), strand(5), walk(1)];
    plan.back = vec![strand(5), walk(3)];
    let seen = run(&rules, &mut state, plan, left, 24 * 4);
    assert!(
        seen.iter().any(|(.., phase)| *phase == Phase::Homeward),
        "it turned for home"
    );
}

#[test]
fn the_opening_plays_each_hour_before_the_first_tick_once_and_the_first_tick_reads_its_own() {
    let tide = tide(0);
    // The trip is staged 11 hours out: it walks to the strand in its first three hours (the ticks after the one it started in), stands
    // there through eight shut hours up to `now`, the hour before the first tick, and the first tick's own hour, `now + 1`, is open.
    let now = find(|hour| (hour - 7..=hour).all(|at| !open(&tide, at)) && open(&tide, hour + 1));
    let (rules, mut state) = world(0);
    let mut plan = the_plan(&rules, 1, 5);
    plan.out = vec![walk(3), strand(24), walk(2)];
    plan.back = vec![walk(60)];
    state
        .order_trade(&rules, 0, PEASANT, plan.clone(), now)
        .unwrap();
    tick(&rules, &mut state, date_of(now));
    let number = trip_expedition(&state).number;
    // The plan holds 3 + 24 + 2 = 29 hours: a draw of 400 per mille is 11 of them.
    let staged = expedition::hourly_travel_and_noon::advance_opening(
        &rules,
        &mut state.places[0],
        number,
        400,
        now,
    )
    .unwrap();
    assert_eq!(staged, 11);
    let there = trip_expedition(&state);
    assert_eq!(
        (there.leg, &there.done),
        (1, &ratio(0, 1)),
        "it stands at the strand: the hours it was staged through were shut, and the open hour after them was not played"
    );
    // The same trip left `staged` hours earlier and was ticked through every hour up to `now`, the last of them the hour before the
    // first tick.
    let (twin_rules, mut twin) = world(0);
    let departure = now - staged;
    twin.order_trade(&twin_rules, 0, PEASANT, plan, departure)
        .unwrap();
    for hour in departure..=now {
        tick(&twin_rules, &mut twin, date_of(hour));
    }
    let (a, b) = (trip_expedition(&state), trip_expedition(&twin));
    assert_eq!((a.leg, &a.done), (b.leg, &b.done), "the same place");
    assert_eq!(held(&state), held(&twin), "the same meals and wear");
    // The first live tick reads its own hour, which is open: it crosses in it, as the twin does.
    tick(&rules, &mut state, date_of(now + 1));
    tick(&twin_rules, &mut twin, date_of(now + 1));
    let (a, b) = (trip_expedition(&state), trip_expedition(&twin));
    assert!(a.leg >= 2, "it crossed in the first live tick");
    assert_eq!((a.leg, &a.done), (b.leg, &b.done), "hour {}", now + 1);
    assert_eq!(held(&state), held(&twin));
}

// ---- The rules the game loads (CK-493 rules 3 and 7) ----

/// A copy of the shipped `assets/game` in a directory of its own, removed when it is dropped.
struct Assets(std::path::PathBuf);

impl Assets {
    fn new(name: &str) -> Self {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game");
        let to = std::env::temp_dir().join(format!("ck-tide-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        Self::copy(&from, &to);
        Self(to)
    }

    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                Self::copy(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn economy(&self) -> std::path::PathBuf {
        self.0.join("economy.toml")
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_rules_refuse_the_removed_key_by_name_on_a_normal_load_and_an_unreadable_file_is_no_open_strand()
 {
    // Whatever the game's trade settings, the rules load refuses the old fixed wait.
    let assets = Assets::new("legacy");
    let travel = assets.read("travel.toml");
    assets.write(
        "travel.toml",
        &travel.replace(
            "transfer_thousandths = 2000",
            "transfer_thousandths = 2000\ntide_thousandths = 6000",
        ),
    );
    let error = Rules::load(assets.economy()).unwrap_err();
    assert!(error.to_string().contains("tide_thousandths"), "{error}");
    // A legacy file has the key and no [tide] table: refused by the key, not as a missing table.
    let legacy = travel.split("\n[tide]").next().unwrap().replace(
        "transfer_thousandths = 2000",
        "transfer_thousandths = 2000\ntide_thousandths = 6000",
    );
    let profiles = travel.split("\n[ground]").nth(1).unwrap();
    assets.write("travel.toml", &format!("{legacy}\n[ground]{profiles}"));
    let error = Rules::load(assets.economy()).unwrap_err();
    assert!(error.to_string().contains("tide_thousandths"), "{error}");
    // An absent file means no tide; one that cannot be read is an error, never gates that are open.
    assets.write("travel.toml", &travel);
    assert!(Rules::load(assets.economy()).unwrap().tide.is_some());
    fs::remove_file(assets.0.join("travel.toml")).unwrap();
    assert!(Rules::load(assets.economy()).unwrap().tide.is_none());
    fs::create_dir(assets.0.join("travel.toml")).unwrap();
    assert!(
        Rules::load(assets.economy()).is_err(),
        "unreadable travel rules"
    );
    fs::remove_dir(assets.0.join("travel.toml")).unwrap();
    // A game with no weather rules has no cosine table: its economy loads, validated all the same, with no tide.
    assets.write("travel.toml", &travel);
    fs::remove_file(assets.0.join("weather.toml")).unwrap();
    assert!(Rules::load(assets.economy()).unwrap().tide.is_none());
    assets.write(
        "travel.toml",
        &travel.replace(
            "transfer_thousandths = 2000",
            "transfer_thousandths = 2000\ntide_thousandths = 6000",
        ),
    );
    let error = Rules::load(assets.economy()).unwrap_err();
    assert!(
        error.to_string().contains("tide_thousandths"),
        "the removed key is refused with no weather rules too: {error}"
    );
}

/// The cosine table of a weather rules text, and the text with one entry changed.
fn with_changed_cosine(text: &str, index: usize, to: i64) -> (String, Vec<i64>) {
    let start = text.find("cosine = [").unwrap() + "cosine = [".len();
    let end = start + text[start..].find(']').unwrap();
    let mut table: Vec<i64> = text[start..end]
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| entry.trim().parse().unwrap())
        .collect();
    table[index] = to;
    let body: Vec<String> = table.iter().map(ToString::to_string).collect();
    (
        format!("{}\n{}\n{}", &text[..start], body.join(",\n"), &text[end..]),
        table,
    )
}

#[test]
fn the_tide_the_party_waits_on_is_computed_over_the_asset_roots_weather_table() {
    let assets = Assets::new("cosine");
    let shipped = Rules::load(assets.economy()).unwrap().tide.unwrap();
    // A distinct value of the table's own range for the entry M2's angle at hour 1 falls in.
    let (text, table) = with_changed_cosine(&assets.read("weather.toml"), 289, 975_000);
    assert_ne!(table[289], 0);
    assets.write("weather.toml", &text);
    let loaded = Rules::load(assets.economy()).unwrap().tide.unwrap();
    let expected =
        ck_sim::travel::TravelRules::parse_with_cosine(&assets.read("travel.toml"), &table)
            .unwrap()
            .tide();
    assert_eq!(
        loaded, expected,
        "the rules' tide is computed over the asset root's table"
    );
    let (here, there) = (loaded.place(0, 0), shipped.place(0, 0));
    assert_ne!(
        loaded.height(&here, 1),
        shipped.height(&there, 1),
        "not the embedded table"
    );
}

/// CK-494 rule 6, with the tides: one approach to one tidal crossing, trimmed by the exact clipper and in whole numbers, with the same cut
/// and the same crossing, on the real ways the two clippers make (`fixtures::clipped_way`, which the application's tests hold are what the
/// clippers make): the way to the fixture network's tidal place, its approach legs and the tidal stretch they end at, with that
/// stretch's own gate. The exact approach ends just before a tick's end and the whole-number approach, made longer by its rounding, ends
/// on it or after. The hour of that tick is open and the next is shut: the party on the exact way enters in the first tick; the party on
/// the whole-number way has no travel left, waits, and enters at the next opening.
#[test]
fn an_approach_made_longer_by_its_rounding_reaches_the_strand_with_no_travel_left_and_waits_for_the_next_opening()
 {
    let tide = tide(0);
    let (exact, whole) = (
        clipped_way("tide_approach", "exact"),
        clipped_way("tide_approach", "whole"),
    );
    let ticks = exact.target;
    // The two ways end at the same crossing, which is gated by the tide of the same place.
    let crossing = |way: &fixtures::ClippedWay| way.legs.last().unwrap().clone();
    let gate = crossing(&exact)
        .tide
        .expect("the crossing is gated by the tide");
    assert_eq!(crossing(&exact).tide, crossing(&whole).tide);
    assert_eq!(crossing(&exact).key, crossing(&whole).key);
    let open_at = |hour: u64| tide.is_open(&tide.place(gate[0], gate[1]), hour);
    // The first tick it moves in, `moving`, is open and the next is shut. It leaves `ticks` hours before, which starts it.
    let moving = find(|hour| open_at(hour) && !open_at(hour + 1));
    let left = moving - ticks;
    let crossing_tick = |way: &fixtures::ClippedWay| {
        let (mut rules, mut state) = world(0);
        // On foot, at the pace the ways were searched at (their hours are the hours of that pace).
        rules.expedition.walking_pace_pm = way.pace;
        let mut plan = the_plan(&rules, 1, 5);
        // On foot: a party that carries little.
        plan.vehicles = Vec::new();
        plan.cargo.iter_mut().for_each(|units| *units = 0);
        plan.wanted.iter_mut().for_each(|units| *units = 0);
        plan.supplies.iter_mut().for_each(|units| *units = 0);
        plan.supplies[fixtures::good(&rules, "oats")] = 2;
        plan.out = way.legs.clone();
        plan.out.push(walk(1));
        let seen = run(&rules, &mut state, plan, left, 40);
        passed(&seen, u32::try_from(way.legs.len() - 1).unwrap()).expect("it crosses")
    };
    let first_open_after = (moving + 1..moving + 400)
        .find(|hour| open_at(*hour))
        .unwrap();
    assert_eq!(
        crossing_tick(&exact),
        moving,
        "the exact approach leaves travel in the tick, and the tick's hour is open"
    );
    assert_eq!(
        crossing_tick(&whole),
        first_open_after,
        "the whole-number approach ends on the tick's end, waits, and enters at the next opening"
    );
}
