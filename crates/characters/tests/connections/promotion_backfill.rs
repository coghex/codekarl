//! Tier promotion, missed-year backfill and commit boundaries.

use super::*;

// --- Review 4 ----------------------------------------------------------------------------------------------------------------------

// --- Promotion without a strand replay, and the passion backfill (spec r9) ---------------------------------------------------------

#[test]
fn a_promoted_character_keeps_its_strands_and_rolls_as_full_tier_from_its_next_birthday() {
    let lifecycle = certain(&["friend"]);
    let pops = Pops::new();
    let mut env = Env::new("r9-promotion");
    // Three coarse years (last full roll 765), a friendship at 2 with a full partner, then a ruler's office in 768.
    let mut promoted = coarse(housed(man(1, 30, "h"), "ui_neill"));
    promoted.ties.last_full = 765;
    let mut characters = vec![promoted, born_on(housed(man(2, 30, "h"), "ui_neill"), 6, 6)];
    bond(&mut characters, 1, 2, "friend", 2, 760);
    let mut store = store_of(characters);
    store
        .set_office(1, Some(Office::Ruler), date(768, 2, 1))
        .expect("office");
    let before = (
        get(&store, 1).ties.links.clone(),
        get(&store, 2).ties.links.clone(),
    );
    // The first daily pass after the promotion (no birthday that day): no strand is rolled, faded or resolved for 765-767.
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(768, 2, 2))
        .expect("backfilled");
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 2, 2));
    assert_eq!(
        (
            get(&store, 1).ties.links.clone(),
            get(&store, 2).ties.links.clone()
        ),
        before
    );
    assert_eq!(get(&store, 1).ties.last_full, 767);
    // Also across a reload; the partner's strands and markers are untouched.
    let mut store = reloaded(&store);
    assert_eq!(get(&store, 2).ties.links, before.1);
    // Its first full-tier roll is its next birthday, a single one for 768.
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(strength(&store, 1, 2, "friend"), 3);
    assert_eq!(get(&store, 1).ties.links[&2].mutual_roll, 768);
    assert_eq!(get(&store, 1).ties.last_full, 768);
}

#[test]
fn the_top_up_chance_makes_the_coarse_roll_and_one_more_the_full_tiers_exactly() {
    let data = &rules().lifecycle.connections.passions;
    let (full, coarse_tier) = (data.full_ppb, data.coarse_ppb);
    // p = 0.2, full 1, coarse 0.1: 0.2 x 0.9 / (1 - 0.02) = 0.18367346938...
    assert_eq!(
        ck_characters::top_up_chance_ppb(200_000_000, full, coarse_tier),
        183_673_469
    );
    // A certain moment is topped up to certain; a chance of 0 stays 0; a certain coarse roll leaves nothing to add.
    assert_eq!(
        ck_characters::top_up_chance_ppb(PPB, full, coarse_tier),
        PPB
    );
    assert_eq!(ck_characters::top_up_chance_ppb(0, full, coarse_tier), 0);
    assert_eq!(ck_characters::top_up_chance_ppb(PPB, PPB, PPB), 0);
    // The year's total chance is the full tier's, to within the rounding down of one ppb.
    for p in [30_000_000_u32, 50_000_000, 200_000_000, 700_000_000] {
        let q = u128::from(ck_characters::top_up_chance_ppb(p, full, coarse_tier));
        let scale = u128::from(PPB);
        let miss = u128::from(p) * u128::from(coarse_tier) / scale;
        let total = scale - (scale - miss) * (scale - q) / scale;
        let want = u128::from(p) * u128::from(full) / scale;
        assert!(total.abs_diff(want) <= 2, "p {p}: {total} vs {want}");
    }
}

/// A ruler of long standing (office and location since 750) at its own place, so each passion is its own.
fn old_ruler(id: u64) -> Character {
    let mut c = ruler(man(id, 40, "h"));
    c.ties.office_since = Some(date(750, 1, 1));
    c.ties.location_since = date(750, 1, 1);
    c
}

fn long_rule_with(lifecycle: &mut LifeCycle, chance: u32) {
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "long_rule" {
            moment.chance_ppb = chance;
        }
    }
}

#[test]
fn the_backfill_rate_of_a_missed_year_is_the_top_up_chance() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, 500_000_000);
    let pops = Pops::new();
    let mut env = Env::new("r9-rate");
    let count = 800_u64;
    let mut store = store_of((1..=count).map(old_ruler).collect());
    store.fix_seed(99);
    for id in 1..=count {
        store
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                766,
                date(768, 1, 1),
            )
            .expect("settled in");
    }
    let gained = store.iter().filter(|c| !c.ties.passions.is_empty()).count();
    // One missed year (767) at q = 0.5 x 0.9 / (1 - 0.05) = 0.4737: 379 of 800, with a sampling spread of about 14.
    assert!(gained.abs_diff(379) <= 45, "{gained}");
}

#[test]
fn the_backfill_gives_a_year_only_what_its_conditions_allowed_that_year() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r9-conditions");
    // 767: ten years of the marker needed at the birthday (3 March 767). A marker begun in 762 gives five by then; one in 750, seventeen;
    // one begun after the birthday (in 768) gives nothing.
    let mut store = store_of(vec![
        {
            let mut c = old_ruler(1);
            c.ties.office_since = Some(date(762, 1, 1));
            c
        },
        old_ruler(2),
        {
            let mut c = old_ruler(3);
            c.ties.office_since = Some(date(768, 1, 1));
            c
        },
    ]);
    for id in 1..=3 {
        store
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                766,
                date(768, 3, 5),
            )
            .expect("settled in");
    }
    assert!(get(&store, 1).ties.passions.is_empty());
    assert_eq!(get(&store, 2).ties.passions.len(), 1);
    assert!(get(&store, 3).ties.passions.is_empty());
    // The gain is dated that year's birthday, and nothing is faded.
    let passion = &get(&store, 2).ties.passions[0];
    assert_eq!(
        (passion.renewed, passion.last_fade),
        (date(767, 3, 3), date(767, 3, 3))
    );
    assert_eq!(passion.strength, 3);
    assert_eq!(env.lines(2), vec!["c2 came to love h."]);
}

#[test]
fn a_backfill_renewal_never_moves_renewed_earlier_and_the_lookback_bounds_the_years() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r9-renewal");
    let love = Passion {
        kind: 1,
        target: PassionTarget {
            kind: 0,
            key: "h".into(),
        },
        strength: 3,
        renewed: date(768, 1, 1),
        last_fade: date(768, 1, 1),
    };
    let mut held = old_ruler(1);
    held.ties.passions.push(love);
    let mut store = store_of(vec![held]);
    // Two missed years (766, 767): +1 each, and `renewed` stays at the later date.
    store
        .settle_in(
            &mut world(&lifecycle, &mut env, &pops, 7),
            1,
            765,
            date(768, 3, 5),
        )
        .expect("settled in");
    let passion = &get(&store, 1).ties.passions[0];
    assert_eq!((passion.strength, passion.renewed), (5, date(768, 1, 1)));
    // `max_years` of 1 bounds the years: only 767.
    let mut short = lifecycle.clone();
    short.connections.max_years = 1;
    let mut store = store_of(vec![old_ruler(1)]);
    store
        .settle_in(
            &mut world(&short, &mut env, &pops, 7),
            1,
            700,
            date(768, 3, 5),
        )
        .expect("settled in");
    assert_eq!(get(&store, 1).ties.passions[0].strength, 3);
}

#[test]
fn kin_killed_is_not_backfilled_and_a_failed_backfill_grants_nothing_keeps_its_window_and_repeats()
{
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, 500_000_000);
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "kin_killed" {
            moment.chance_ppb = PPB;
        }
    }
    let pops = Pops::new();
    let mut env = Env::new("r9-atomic");
    let mut store = store_of((1..=60).map(old_ruler).collect());
    store.fix_seed(99);
    for id in 1..=60 {
        store
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                764,
                date(768, 1, 1),
            )
            .expect("settled in");
    }
    // Only long_rule's hatred-free love: no passion toward a house, so kin_killed acted on nobody.
    assert!(
        store
            .iter()
            .all(|c| c.ties.passions.iter().all(|p| p.kind == 1))
    );
    // A failure (a pop the engine cannot resolve) changes nothing, and the retry gives what an undisturbed run gives.
    let build = || {
        let mut s = store_of((1..=60).map(old_ruler).collect());
        s.fix_seed(99);
        s
    };
    let mut disturbed = build();
    let blind = Blind(Pops::new());
    let error = disturbed.settle_in(
        &mut world(&lifecycle, &mut env, &blind, 7),
        1,
        764,
        date(768, 1, 1),
    );
    assert!(error.is_err());
    // Nothing was granted; the window fixed on the first attempt stays saved (765 to 767) and the last full year is untouched.
    let held = get(&disturbed, 1);
    assert!(held.ties.passions.is_empty());
    assert_eq!((held.ties.backfill, held.ties.last_full), ((765, 767), 0));
    for id in 1..=60 {
        disturbed
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                764,
                date(768, 1, 1),
            )
            .expect("settled in");
    }
    assert_eq!(
        disturbed.to_bytes().expect("encode"),
        store.to_bytes().expect("encode")
    );
    // And across a reload before the run.
    let mut reloaded_first = reloaded(&build());
    for id in 1..=60 {
        reloaded_first
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                764,
                date(768, 1, 1),
            )
            .expect("settled in");
    }
    assert_eq!(
        reloaded_first.to_bytes().expect("encode"),
        store.to_bytes().expect("encode")
    );
}

/// The harness's pops with the type of a pop unknown, so the engine cannot resolve a character's conditions.
struct Blind(Pops);

impl Populations for Blind {
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        self.0.heads(locator)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        self.0.culture(locator)
    }
    fn kind(&self, _: &PopLocator) -> Option<String> {
        None
    }
    fn luxuries_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.0.luxuries_pm(locator)
    }
    fn religion(&self, locator: &PopLocator) -> Option<String> {
        self.0.religion(locator)
    }
    fn necessities_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.0.necessities_pm(locator)
    }
    fn genetics(&self, locator: &PopLocator) -> Option<PopGenetics> {
        self.0.genetics(locator)
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        self.0.distance_m(a, b)
    }
    fn move_head(
        &self,
        from: &PopLocator,
        to: &PopLocator,
        minor: bool,
    ) -> Result<ck_economy::MoveUndo, ck_characters::Error> {
        self.0.move_head(from, to, minor)
    }
    fn restore_move(&self, undo: &ck_economy::MoveUndo) {
        self.0.restore_move(undo);
    }
}

#[test]
fn a_pair_that_grew_its_friendship_in_the_closed_year_keeps_it_while_the_rivalry_fades_in_january()
{
    // Two characters at one place in different pops (contact 0.1): the friendship grew in 767, the rivalry last in 760; saved in December.
    let lifecycle = rules().lifecycle.clone();
    let pops = Pops::new();
    let mut env = Env::new("r9-january");
    let mut characters = vec![man(1, 30, "h"), in_slot(man(2, 30, "h"), 1)];
    bond(&mut characters, 1, 2, "friend", 2, 767);
    bond(&mut characters, 1, 2, "rival", 2, 760);
    let mut store = reloaded(&store_of(characters));
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "friend"), 2);
    assert_eq!(strength(&store, 1, 2, "rival"), 1);
    assert_eq!(get(&store, 1).ties.links[&2].resolved, 767);
    // 767 is resolved once.
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "rival"), 1);
}

// --- Spec r10: the saved window, the edges and the output after the commit --------------------------------------------------------

#[test]
fn the_top_up_is_zero_at_its_edges() {
    let data = &rules().lifecycle.connections.passions;
    assert_eq!(
        ck_characters::top_up_chance_ppb(200_000_000, data.full_ppb, data.coarse_ppb),
        183_673_469
    );
    // The coarse tier is no weaker than the full one: nothing to add.
    assert_eq!(
        ck_characters::top_up_chance_ppb(200_000_000, 100_000_000, 100_000_000),
        0
    );
    assert_eq!(
        ck_characters::top_up_chance_ppb(200_000_000, 50_000_000, 100_000_000),
        0
    );
    // A certain coarse roll leaves nothing to add; a certain full tier over a partial coarse one is certain.
    assert_eq!(ck_characters::top_up_chance_ppb(PPB, PPB, PPB), 0);
    assert_eq!(ck_characters::top_up_chance_ppb(PPB, PPB, 500_000_000), PPB);
}

#[test]
fn a_young_character_never_full_gets_a_window_that_starts_after_its_birth_year() {
    let mut lifecycle = certain(&[]);
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "house_glory" {
            moment.chance_ppb = PPB;
        }
    }
    let pops = Pops::new();
    let mut env = Env::new("r10-young");
    // Born in 766, never full (last full roll 0), in a house with a living ruler and famous: promoted in 768, only 767 is its to backfill.
    let mut young = housed(person(1, 2, "h", Sex::Male), "ui_neill");
    young.personality.fame = 20_000;
    let mut store = store_of(vec![young, housed(ruler(man(2, 50, "h")), "ui_neill")]);
    store
        .settle_in(
            &mut world(&lifecycle, &mut env, &pops, 7),
            1,
            0,
            date(768, 3, 5),
        )
        .expect("settled in");
    let passion = &get(&store, 1).ties.passions[0];
    assert_eq!(
        passion.target,
        PassionTarget {
            kind: 2,
            key: "ui_neill".into()
        }
    );
    assert_eq!((passion.strength, passion.renewed), (3, date(767, 3, 3)));
    assert_eq!(get(&store, 1).ties.backfill, (0, 0));
    assert_eq!(get(&store, 1).ties.last_full, 767);
}

#[test]
fn a_backfill_that_fails_on_new_years_eve_uses_the_window_it_saved_then() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r10-window");
    let mut promoted = old_ruler(1);
    promoted.ties.last_full = 765;
    promoted.ties.promoted = Some(765);
    let mut store = store_of(vec![promoted]);
    store.fix_seed(99);
    // 31 December 768: the engine cannot resolve the pop, so nothing is granted; the window 766 to 767 is saved.
    let blind = Blind(Pops::new());
    assert!(
        store
            .backfill_promotions(
                &mut world(&lifecycle, &mut env, &blind, 7),
                date(768, 12, 31)
            )
            .is_err()
    );
    assert_eq!(get(&store, 1).ties.backfill, (766, 767));
    assert!(get(&store, 1).ties.passions.is_empty());
    // A save and reload, then 1 January 769: the saved window defines the years (766 and 767), not the new date (which would add 768).
    let mut store = reloaded(&store);
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(769, 1, 1))
        .expect("backfilled");
    let held = get(&store, 1);
    assert_eq!(held.ties.passions[0].strength, 4);
    assert_eq!((held.ties.backfill, held.ties.last_full), ((0, 0), 767));
}

/// A life log that fails its next append.
struct FlakyLog {
    inner: LifeLog,
    fail: std::cell::Cell<u32>,
}

impl ck_characters::LogSink for FlakyLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> std::io::Result<()> {
        if self.fail.get() > 0 {
            self.fail.set(self.fail.get() - 1);
            return Err(std::io::Error::other("the log is unavailable"));
        }
        self.inner.append(id, date, text)
    }
}

#[test]
fn a_log_failure_after_the_backfill_commit_keeps_the_grants_once_and_is_not_retried() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r10-log");
    let mut promoted = old_ruler(1);
    promoted.ties.last_full = 765;
    promoted.ties.promoted = Some(765);
    let mut store = store_of(vec![promoted]);
    store.fix_seed(99);
    let mut logs = FlakyLog {
        inner: LifeLog::open(path("r10-log-logs")).expect("logs"),
        fail: std::cell::Cell::new(1),
    };
    let mut run = |store: &mut CharacterStore| {
        store.backfill_promotions(
            &mut World {
                rules: quiet(),
                personality: &rules().personality,
                genetics: &rules().genetics,
                lifecycle: &lifecycle,
                seed: 7,
                populations: &pops,
                archive: &mut env.archive,
                logs: &mut logs,
            },
            date(768, 6, 1),
        )
    };
    let result = run(&mut store);
    assert!(
        matches!(result, Err(ck_characters::EventError::Log(_))),
        "{result:?}"
    );
    // The grants stand once (766 and 767: 3 then 4) and the window is cleared.
    let held = get(&store, 1);
    assert_eq!(held.ties.passions[0].strength, 4);
    assert_eq!((held.ties.backfill, held.ties.last_full), ((0, 0), 767));
    // The next pass does not retry: nothing more is granted.
    run(&mut store).expect("nothing to backfill");
    assert_eq!(get(&store, 1).ties.passions[0].strength, 4);
}

#[test]
fn coarse_monks_then_promoted_meet_the_full_tiers_yearly_incidence() {
    // cleric_fervour at p = 0.5: a coarse year hits at 0.05, the backfill tops it up at 0.4737, and the incidence of at least one hit is 0.5.
    let mut lifecycle = certain(&[]);
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "cleric_fervour" {
            moment.chance_ppb = 500_000_000;
        }
    }
    let pops = Pops::new().kind("h", 0, "clergy");
    let mut env = Env::new("r10-monks");
    let count = 800_u64;
    let monk = |id: u64| {
        let mut c = coarse(man(id, 40, "h"));
        c.life.skills.insert("theology".into(), 12_000);
        c.ties.in_pop_since = date(750, 1, 1);
        c.ties.last_full = 766;
        c
    };
    let mut store = store_of((1..=count).map(monk).collect());
    store.fix_seed(99);
    // The coarse year 767: every monk's birthday as a coarse character.
    store
        .run_birthdays(&mut world(&lifecycle, &mut env, &pops, 7), date(767, 3, 3))
        .expect("the coarse birthdays");
    // Promoted in 768, each is settled in for 767.
    for id in 1..=count {
        store
            .set_office(id, Some(Office::Heir), date(768, 1, 1))
            .expect("office");
        store
            .settle_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                id,
                766,
                date(768, 1, 1),
            )
            .expect("settled in");
    }
    let hit = store.iter().filter(|c| !c.ties.passions.is_empty()).count();
    assert!(hit.abs_diff(400) <= 45, "{hit}");
}

#[test]
fn the_backfill_commit_never_lowers_the_last_full_year_a_live_birthday_set() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r11-never-lowers");
    // A window of 766 to 767 saved by a failed December-style attempt, and a live full-tier birthday in 768 that ran while it was pending
    // (its last full-tier year is 768).
    let mut pending = old_ruler(1);
    pending.ties.last_full = 768;
    pending.ties.backfill = (766, 767);
    let mut store = store_of(vec![pending]);
    store.fix_seed(99);
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(769, 1, 1))
        .expect("backfilled");
    let held = get(&store, 1);
    // The window's two years are granted (3 then 4), 768 is never topped up, and the last full-tier year stays at 768.
    assert_eq!(held.ties.passions[0].strength, 4);
    assert_eq!((held.ties.backfill, held.ties.last_full), ((0, 0), 768));
    // The next pass finds nothing owed for 768.
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(769, 1, 2))
        .expect("nothing to do");
    assert_eq!(get(&store, 1).ties.passions[0].strength, 4);
}

// --- Review 11: the promotion is tracked, not inferred; a completed request is not repeated ----------------------------------------

fn house_glory_certain() -> LifeCycle {
    let mut lifecycle = certain(&[]);
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "house_glory" {
            moment.chance_ppb = PPB;
        }
    }
    lifecycle
}

fn famous_child(last_full: u16) -> CharacterStore {
    let mut young = coarse(housed(person(1, 2, "h", Sex::Male), "ui_neill"));
    young.personality.fame = 20_000;
    young.ties.last_full = last_full;
    let mut store = store_of(vec![young, housed(ruler(man(2, 50, "h")), "ui_neill")]);
    store.fix_seed(99);
    store
}

#[test]
fn a_never_full_character_promoted_by_an_office_is_found_by_the_first_daily_pass() {
    let lifecycle = house_glory_certain();
    let pops = Pops::new();
    let mut env = Env::new("r11-never-full");
    let mut store = famous_child(0);
    assert_eq!(get(&store, 1).ties.promoted, None);
    store
        .set_office(1, Some(Office::Heir), date(768, 2, 1))
        .expect("office");
    assert_eq!(
        get(&store, 1).ties.promoted,
        Some(0),
        "the promotion is recorded with its baseline"
    );
    let mut store = reloaded(&store);
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(768, 2, 2))
        .expect("backfilled");
    let held = get(&store, 1);
    assert_eq!(held.ties.passions.len(), 1, "the 767 award is owed");
    assert_eq!(
        (held.ties.promoted, held.ties.backfill, held.ties.last_full),
        (None, (0, 0), 767)
    );
}

#[test]
fn a_character_that_stays_full_is_backfilled_once_for_its_one_promotion() {
    let lifecycle = house_glory_certain();
    let pops = Pops::new();
    let mut env = Env::new("r11-stays-full");
    // Prior progress 766; promoted on 1 April 768, after its March birthday.
    let mut store = famous_child(766);
    store
        .set_office(1, Some(Office::Heir), date(768, 4, 1))
        .expect("office");
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(768, 4, 2))
        .expect("backfilled");
    let strength = get(&store, 1).ties.passions[0].strength;
    // Neither a later daily pass nor a reload, nor the next 1 January's, opens another window for the year in progress.
    for day in [date(768, 4, 3), date(768, 9, 9), date(769, 1, 1)] {
        let mut again = reloaded(&store);
        again
            .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), day)
            .expect("nothing due");
        assert_eq!(
            get(&again, 1).ties.passions[0].strength,
            strength,
            "{day:?}"
        );
        assert_eq!(get(&again, 1).ties.last_full, 767);
    }
}

#[test]
fn a_completed_settle_in_request_issued_again_awards_nothing() {
    let mut lifecycle = certain(&[]);
    long_rule_with(&mut lifecycle, PPB);
    let pops = Pops::new();
    let mut env = Env::new("r11-twice");
    let mut store = store_of(vec![old_ruler(1)]);
    store.fix_seed(99);
    store
        .settle_in(
            &mut world(&lifecycle, &mut env, &pops, 7),
            1,
            766,
            date(768, 6, 1),
        )
        .expect("settled in");
    assert_eq!(get(&store, 1).ties.passions[0].strength, 3);
    assert_eq!(get(&store, 1).ties.last_full, 767);
    let mut store = reloaded(&store);
    store
        .settle_in(
            &mut world(&lifecycle, &mut env, &pops, 7),
            1,
            766,
            date(768, 6, 1),
        )
        .expect("the same request again");
    assert_eq!(
        get(&store, 1).ties.passions[0].strength,
        3,
        "not awarded twice"
    );
}

// --- Review 12: the real transition, and the daily start owns the backfill --------------------------------------------------------

#[test]
fn regaining_a_qualification_during_grace_is_no_promotion() {
    let lifecycle = house_glory_certain();
    let pops = Pops::new();
    let mut env = Env::new("r12-grace");
    // Full by grace (it lost an office earlier), progress 766; a new ruler's office on 1 February 768 changes no tier.
    let store = famous_child(766);
    let mut graced = store.get(1).expect("live").clone();
    graced.full_until = Some(date(900, 1, 1));
    let mut store = {
        let mut keep = vec![graced];
        keep.push(get(&store, 2).clone());
        let mut s = store_of(keep);
        s.fix_seed(99);
        s
    };
    store
        .set_office(1, Some(Office::Ruler), date(768, 2, 1))
        .expect("office");
    assert_eq!(
        get(&store, 1).ties.promoted,
        None,
        "full on both sides of the change"
    );
    let mut store = reloaded(&store);
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(768, 2, 2))
        .expect("nothing due");
    assert!(get(&store, 1).ties.passions.is_empty());
    assert_eq!(get(&store, 1).ties.last_full, 766);
}

#[test]
fn the_birthday_phase_neither_retries_a_pending_window_nor_backfills_a_promotion() {
    let lifecycle = house_glory_certain();
    let pops = Pops::new();
    let mut env = Env::new("r12-birthday-phase");
    // A window saved by a failed attempt earlier that day stays pending through the birthday phase of the same day.
    let mut pending = old_ruler(1);
    pending.ties.last_full = 766;
    pending.ties.backfill = (767, 767);
    let mut store = store_of(vec![pending]);
    store.fix_seed(99);
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 12, 31));
    assert_eq!(get(&store, 1).ties.backfill, (767, 767));
    assert!(get(&store, 1).ties.passions.is_empty());
    // A promotion that falls on the character's own birthday gives that birthday's live grant only; the older years wait for the next daily
    // pass, which then raises the passion and keeps the date and the progress of the live birthday.
    let mut store = famous_child(0);
    store
        .set_office(1, Some(Office::Heir), date(768, 3, 3))
        .expect("office");
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 3, 3));
    let held = get(&store, 1);
    assert_eq!(held.ties.passions[0].strength, 3, "the live birthday only");
    assert_eq!((held.ties.promoted, held.ties.last_full), (Some(0), 768));
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(768, 3, 4))
        .expect("backfilled");
    let held = get(&store, 1);
    assert_eq!(
        held.ties.passions[0].strength, 4,
        "767 is topped up the next day"
    );
    assert_eq!(held.ties.passions[0].renewed, date(768, 3, 3));
    assert_eq!((held.ties.promoted, held.ties.last_full), (None, 768));
}

#[test]
fn a_promotion_on_new_years_eve_is_not_topped_up_for_the_year_its_live_birthday_rolled() {
    let lifecycle = house_glory_certain();
    let pops = Pops::new();
    let mut env = Env::new("r13-new-years-eve");
    // Born on 31 December: promoted that day by an office, its 768 birthday that day is a full-tier one (strength 3), and the first daily pass
    // is 1 January 769, whose last completed year is 768 again.
    let mut store = {
        let base = famous_child(0);
        let mut c = born_on(get(&base, 1).clone(), 12, 31);
        c.ties.last_full = 0;
        let mut s = store_of(vec![c, get(&base, 2).clone()]);
        s.fix_seed(99);
        s
    };
    store
        .set_office(1, Some(Office::Heir), date(768, 12, 31))
        .expect("office");
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 12, 31));
    assert_eq!(get(&store, 1).ties.passions[0].strength, 3);
    assert_eq!(
        (get(&store, 1).ties.promoted, get(&store, 1).ties.last_full),
        (Some(0), 768)
    );
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(769, 1, 1))
        .expect("backfilled");
    let held = get(&store, 1);
    assert_eq!(
        held.ties.passions[0].strength, 4,
        "767 only; 768 was rolled live"
    );
    assert_eq!((held.ties.promoted, held.ties.last_full), (None, 768));
}

#[test]
fn the_lookback_counts_back_from_the_calendars_last_year_not_from_the_cropped_window() {
    let mut lifecycle = house_glory_certain();
    // One year of lookback: on 1 January 769 only 768 is in reach, and 768 was rolled live by the 31 December birthday, so nothing is owed.
    lifecycle.connections.max_years = 1;
    let pops = Pops::new();
    let mut env = Env::new("r14-lookback");
    let mut store = {
        let base = famous_child(0);
        let mut c = born_on(get(&base, 1).clone(), 12, 31);
        c.ties.last_full = 0;
        let mut s = store_of(vec![c, get(&base, 2).clone()]);
        s.fix_seed(99);
        s
    };
    store
        .set_office(1, Some(Office::Heir), date(768, 12, 31))
        .expect("office");
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 12, 31));
    store
        .backfill_promotions(&mut world(&lifecycle, &mut env, &pops, 7), date(769, 1, 1))
        .expect("backfilled");
    let held = get(&store, 1);
    assert_eq!(held.ties.passions[0].strength, 3, "767 is out of reach");
    assert_eq!((held.ties.promoted, held.ties.last_full), (None, 768));
}
