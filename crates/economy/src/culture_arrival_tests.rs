//! CK-463: the arrival of a culture's goods, the saved learning sample and the last January comparison.

use std::path::Path;

use super::culture_goods::{
    Arrival, ArrivalSource, ArrivalTime, Comparison, CultureGood, CultureSample, Defaults, Outcome,
    advance,
};
use super::*;

fn shipped() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

fn good(known: bool, factor_pm: u16) -> CultureGood {
    CultureGood {
        known,
        factor_pm,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    }
}

fn year(year: u16, source: ArrivalSource) -> Arrival {
    Arrival {
        time: ArrivalTime::Year(year),
        source,
    }
}

/// One good learned at 50 per mille (one unit for each 20 people), priced 10.
fn month(entries: &mut [CultureGood], sample: &mut CultureSample, people: u64, date: (u16, u8)) {
    let rates = vec![50; entries.len()];
    let prices = vec![10; entries.len()];
    advance(
        entries, sample, people, date, &rates, &prices, 100, 250, 2000,
    )
    .unwrap();
}

/// The opening dates every good the culture knows at the start: prehistoric, or an AD year from the data (the isles' wine, 450),
/// and gives the rest none.
#[test]
fn the_opening_dates_known_goods_prehistoric_or_by_data_and_gives_the_rest_none() {
    let rules = shipped();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let isles = &rules.culture_goods["isles"];
    let entries = culture_goods::opening(&ids, isles, &Defaults::default());
    let at = |id: &str| &entries[ids.iter().position(|item| item == id).unwrap()];
    assert_eq!(
        at("oats").arrival,
        Some(Arrival {
            time: ArrivalTime::Prehistoric,
            source: ArrivalSource::Start
        })
    );
    assert_eq!(
        at("wine").arrival,
        Some(year(450, ArrivalSource::StartByData))
    );
    // A culture that knows nothing at the start has no arrival for anything.
    let bare = culture_goods::opening(&ids, &Defaults::default(), &Defaults::default());
    assert!(
        bare.iter()
            .all(|entry| !entry.known && entry.arrival.is_none())
    );
    // A culture's own year beats its superculture's.
    let local = Defaults {
        arrival: BTreeMap::from([("wine".to_owned(), 600)]),
        ..Defaults::default()
    };
    let entries = culture_goods::opening(&ids, isles, &local);
    assert_eq!(
        at_of(&entries, &ids, "wine"),
        Some(year(600, ArrivalSource::StartByData))
    );
}

fn at_of(entries: &[CultureGood], ids: &[String], id: &str) -> Option<Arrival> {
    entries[ids.iter().position(|item| item == id).unwrap()].arrival
}

/// An arrival year is a whole number above 0 for a good the level knows at the start; anything else is refused at load, naming it.
#[test]
fn an_arrival_year_of_zero_or_for_a_good_not_known_is_refused_at_load() {
    let rules = shipped();
    rules.validate("economy.toml").unwrap();
    let mut zero = rules.clone();
    zero.culture_goods
        .get_mut("isles")
        .unwrap()
        .arrival
        .insert("wine".to_owned(), 0);
    let error = zero.validate("economy.toml").unwrap_err();
    assert!(error.entry.contains("arrival.wine"), "{error:?}");
    // A year for a good the culture does not know at the start is refused too.
    let mut unknown_good = rules.clone();
    let isles = unknown_good.culture_goods.get_mut("isles").unwrap();
    isles.known.retain(|id| id != "wine");
    let error = unknown_good.validate("economy.toml").unwrap_err();
    assert!(error.entry.contains("arrival.wine"), "{error:?}");
}

/// First contact is one transition (introduction); adoption overwrites its date (owner r172); an event adopts with its own source and
/// never moves a good already adopted.
#[test]
fn contact_introduces_once_adoption_overwrites_and_an_event_never_moves_an_adopted_date() {
    // Any use is contact, functional use included; later contact leaves the date alone.
    let mut met = good(false, 1000);
    met.add_used(0, 700).unwrap();
    assert_eq!(met.arrival, None, "no use, no contact");
    met.add_used(5_000, 700).unwrap();
    assert_eq!(met.arrival, Some(year(700, ArrivalSource::Introduced)));
    met.add_used(5_000, 701).unwrap();
    met.contact(702);
    assert_eq!(met.arrival, Some(year(700, ArrivalSource::Introduced)));
    // Adoption by use overwrites the introduction's date, and the source follows.
    let mut entries = [met];
    let mut sample = CultureSample::default();
    entries[0].used_year = 100_000;
    month(&mut entries, &mut sample, 2000, (710, 3));
    assert!(entries[0].known);
    assert_eq!(
        entries[0].arrival,
        Some(year(710, ArrivalSource::AdoptedByUse))
    );
    // An event adopts a good not yet adopted, with its own source; a second event leaves it, and so does one on a good adopted at the
    // start.
    let mut event = good(false, 1000);
    event.introduce(800);
    assert!(event.known);
    assert_eq!(
        event.arrival,
        Some(year(800, ArrivalSource::AdoptedByEvent))
    );
    event.introduce(900);
    assert_eq!(
        event.arrival,
        Some(year(800, ArrivalSource::AdoptedByEvent))
    );
    let mut start = culture_goods::opening(
        &["a".to_owned()],
        &Defaults {
            known: vec!["a".to_owned()],
            ..Defaults::default()
        },
        &Defaults::default(),
    );
    let before = start[0].arrival;
    start[0].introduce(900);
    assert_eq!(start[0].arrival, before);
    // An event adding use introduces a good the culture has not met.
    let mut visited = good(false, 1000);
    visited.add_used(1_000, 750).unwrap();
    assert_eq!(visited.arrival, Some(year(750, ArrivalSource::Introduced)));
    // The same year, by use and by event: the two sources differ, and survive a save and reload.
    let mut by_use = [good(false, 1000)];
    by_use[0].used_year = 100_000;
    month(&mut by_use, &mut CultureSample::default(), 2000, (800, 3));
    let mut by_event = good(false, 1000);
    by_event.introduce(800);
    for entry in [by_use[0].clone(), by_event] {
        assert_eq!(
            CultureGood::from_bytes(&entry.to_bytes().unwrap()).unwrap(),
            entry
        );
    }
    assert_eq!(
        by_use[0].arrival.unwrap().source,
        ArrivalSource::AdoptedByUse
    );
    assert_ne!(by_use[0].arrival, event.arrival);
}

/// The sample is saved on each 1st and the bar reads it; the check of the same 1st uses the new one. In August 2,000 people make a
/// target of 100 for a 5% good, and the people falling to 1,600 mid-month leave the sample (and the target) as it was; on 1 September
/// the new sample of 1,600 replaces it first, the target is 80 and the 90 units adopt the good that September.
#[test]
fn the_sample_is_saved_and_replaced_before_the_check_of_the_same_first() {
    let mut entries = [good(false, 1000)];
    let mut sample = CultureSample::default();
    entries[0].used_year = 90_000;
    month(&mut entries, &mut sample, 2000, (768, 8));
    assert_eq!(
        sample,
        CultureSample {
            people: 2000,
            year: 768,
            month: 8
        }
    );
    assert!(!entries[0].known, "90 against a target of 100");
    // Nothing runs mid-month: the saved sample, and a save and reload of it, keep 2,000.
    let reloaded = CultureSample::from_bytes(&sample.to_bytes().unwrap()).unwrap();
    assert_eq!(reloaded, sample);
    assert_eq!((u128::from(reloaded.people) * 50).div_ceil(1000), 100);
    month(&mut entries, &mut sample, 1600, (768, 9));
    assert_eq!(
        sample.people, 1600,
        "the new sample replaced the old one first"
    );
    assert!(entries[0].known, "90 against a target of 80");
    assert_eq!(
        entries[0].arrival,
        Some(year(768, ArrivalSource::AdoptedByUse))
    );
}

/// The same fixture with the fall in people landing on 1 January: the new sample, then the check (adopted, the date overwritten with
/// the new year), then the reset. A sample of 0 adopts nothing.
#[test]
fn on_the_first_of_january_the_new_sample_comes_first_then_the_check_then_the_reset() {
    let mut entries = [good(false, 1000)];
    let mut sample = CultureSample::default();
    entries[0].used_year = 90_000;
    entries[0].contact(768);
    month(&mut entries, &mut sample, 2000, (768, 12));
    assert!(!entries[0].known);
    assert_eq!(
        entries[0].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
    month(&mut entries, &mut sample, 1600, (769, 1));
    assert_eq!(sample.people, 1600);
    assert!(entries[0].known);
    assert_eq!(
        entries[0].arrival,
        Some(year(769, ArrivalSource::AdoptedByUse))
    );
    assert_eq!(
        entries[0].used_year, 0,
        "the yearly reset follows the check"
    );
    // No people, no adoption, however much was used.
    let mut empty = [good(false, 1000)];
    empty[0].used_year = 500_000;
    month(&mut empty, &mut CultureSample::default(), 0, (768, 5));
    assert!(!empty[0].known);
}

/// A good at the ceiling with use shares of 30% and 40% in two runs shows each share after 1 January, in ppm, against its share of the
/// want; the comparison survives a save and reload while the new year's amounts grow.
#[test]
fn the_january_comparison_saves_the_use_and_want_shares_and_survives_a_reload() {
    let run = |used: [u128; 3]| {
        let mut entries = [good(true, 2000), good(true, 1000), good(true, 1000)];
        for (entry, used) in entries.iter_mut().zip(used) {
            entry.used_year = used;
            entry.wanted_year = 1000;
        }
        let mut sample = CultureSample::default();
        month(&mut entries, &mut sample, 2000, (769, 1));
        entries
    };
    let low = run([300, 300, 400]);
    assert_eq!(
        low[0].comparison,
        Some(Comparison {
            use_ppm: 300_000,
            want_ppm: 333_333,
            year: 769,
            outcome: Outcome::Fell
        })
    );
    assert_eq!(
        low[0].factor_pm, 1980,
        "a tenth of the way from 2000 towards nine tenths of it"
    );
    let high = run([400, 300, 300]);
    assert_eq!(
        high[0].comparison,
        Some(Comparison {
            use_ppm: 400_000,
            want_ppm: 333_333,
            year: 769,
            outcome: Outcome::Unchanged
        }),
        "at the ceiling, after clamping"
    );
    assert_eq!(high[0].skipped_year, None);
    // The new year's amounts grow; the comparison does not move, and survives a reload.
    let mut next = high[0].clone();
    next.used_year = 9_000;
    next.wanted_year = 7_000;
    let reloaded = CultureGood::from_bytes(&next.to_bytes().unwrap()).unwrap();
    assert_eq!(reloaded.comparison, high[0].comparison);
    // Before any January there is no comparison and no skipped year.
    let fresh = good(true, 1000);
    assert_eq!((fresh.comparison, fresh.skipped_year), (None, None));
}

/// A good that could not be compared keeps its last comparison, if any, and saves the skipped year: one adopted on 1 January has no
/// earlier comparison, and one compared before and then wanted by nobody keeps its comparison and names the skipped year. A new
/// comparison clears a skipped year.
#[test]
fn a_good_not_compared_keeps_its_last_comparison_and_saves_the_skipped_year() {
    let mut sample = CultureSample::default();
    // Learned on 1 January 769: no earlier comparison, the skipped year is saved, also after a reload.
    let mut entries = [good(false, 1000), good(true, 1000), good(true, 1000)];
    entries[0].used_year = 100_000;
    for entry in &mut entries[1..] {
        entry.used_year = 1_000;
        entry.wanted_year = 1_000;
    }
    month(&mut entries, &mut sample, 2000, (769, 1));
    assert!(entries[0].known);
    assert_eq!(
        (entries[0].comparison, entries[0].skipped_year),
        (None, Some(769))
    );
    let reloaded = CultureGood::from_bytes(&entries[0].to_bytes().unwrap()).unwrap();
    assert_eq!(
        (reloaded.comparison, reloaded.skipped_year),
        (None, Some(769))
    );
    // A good compared in 769 and wanted by nobody in 770 keeps the 769 comparison and names 770.
    let compared = entries[1].comparison;
    assert!(compared.is_some());
    entries[1].used_year = 0;
    entries[1].wanted_year = 0;
    entries[2].used_year = 1_000;
    entries[2].wanted_year = 1_000;
    month(&mut entries, &mut sample, 2000, (770, 1));
    assert_eq!(entries[1].comparison, compared);
    assert_eq!(entries[1].skipped_year, Some(770));
    // The next year it is wanted again: a fresh comparison, and the skipped year is cleared.
    for entry in &mut entries[1..] {
        entry.used_year = 1_000;
        entry.wanted_year = 1_000;
    }
    month(&mut entries, &mut sample, 2000, (771, 1));
    assert_eq!(entries[1].comparison.unwrap().year, 771);
    assert_eq!(entries[1].skipped_year, None);
    // A culture with no use at all compares nothing.
    let mut idle = [good(true, 1000), good(true, 1000)];
    for entry in &mut idle {
        entry.wanted_year = 1_000;
    }
    month(&mut idle, &mut CultureSample::default(), 2000, (769, 1));
    assert!(
        idle.iter()
            .all(|entry| entry.comparison.is_none() && entry.skipped_year == Some(769))
    );
}

/// First contact by trial demand is a positive trial target at the day's snapshot for a pop of the culture, funded or not: a good the
/// culture does not know, present at the place and listed in the pop's profile. Nothing present, or a good the culture knows, is not.
#[test]
fn a_present_unknown_good_in_a_profile_has_a_trial_target_and_is_met_once() {
    let mut rules = fixtures::rules();
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("dairy") {
            profile.insert("cow_milk".into(), share);
        }
        if let Some(share) = profile.remove("fish") {
            profile.insert("white_fish".into(), share);
        }
    }
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture =
        culture_goods::opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    let fish = fixtures::good(&rules, "white_fish");
    let mut present = vec![false; rules.goods.len()];
    // Known and present: no trial. Unknown and absent: no trial. Unknown and present: a trial.
    present[fish] = true;
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .is_empty()
    );
    culture[fish].known = false;
    culture[fish].arrival = None;
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &vec![false; rules.goods.len()])
            .unwrap()
            .contains(&fish)
            .not()
    );
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish)
    );
    // The day's snapshot makes it present at the market; the first contact is that day's year, and no later day moves it.
    let culture_id = place.pops[0].culture.clone();
    let wanted = vec![false; rules.goods.len()];
    let base: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place
        .market
        .snapshot(&present, &wanted, &base, 365)
        .unwrap();
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture_id.clone(), culture)]),
        ..EconomyState::default()
    };
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
    record_trial_contacts(&rules, &mut state, 769).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}

trait Not {
    fn not(self) -> bool;
}
impl Not for bool {
    fn not(self) -> bool {
        !self
    }
}

#[test]
fn ck518_opening_cured_fish_is_known_and_unknown_culture_trials_it() {
    let mut rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    rules.diet_profiles.insert(
        place.pops[0].kind.clone(),
        BTreeMap::from([("fish".into(), 1000)]),
    );
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let cured = fixtures::good(&rules, "cured_fish");
    let salted = fixtures::good(&rules, "salted_meat");
    let isles = culture_goods::opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    assert!(isles[cured].known && isles[salted].known);
    let mut present = vec![false; rules.goods.len()];
    present[cured] = true;
    assert!(live_food_targets_cultured(&rules, &place, 0, &isles, &present).unwrap()[cured] > 0);
    assert!(
        !trial_target_goods(&rules, &place, 0, &isles, &present)
            .unwrap()
            .contains(&cured)
    );
    let mut unknown = isles.clone();
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category == "fish" || good.category == "meat" || index == cured || index == salted {
            unknown[index].known = false;
            unknown[index].arrival = None;
        }
    }
    assert!(!unknown[cured].known && !unknown[salted].known);
    assert!(
        trial_target_goods(&rules, &place, 0, &unknown, &present)
            .unwrap()
            .contains(&cured)
    );
}

/// The shipped diet profiles hold class entries (dairy, fish): the trial target of an unknown present good under a class is found by the
/// accepted class calculation, so the good is met, and the place is named among those trying it (the progress tooltip's places).
#[test]
fn a_class_based_diet_profile_gives_an_unknown_present_good_its_trial_and_its_places() {
    // The fixture's diet profiles list goods; the shipped ones list the classes dairy and fish. Give the pop's profile the fish class.
    let mut rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    {
        let profile = rules.diet_profiles.get_mut(&place.pops[0].kind).unwrap();
        profile.remove("white_fish");
        profile.insert("fish".to_owned(), 100);
    }
    let profile = &rules.diet_profiles[&place.pops[0].kind];
    assert!(
        profile
            .keys()
            .any(|id| !rules.goods.iter().any(|good| &good.id == id)),
        "the fixture's diet profile has class entries"
    );
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture =
        culture_goods::opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    let fish = rules
        .goods
        .iter()
        .position(|good| good.id == "white_fish")
        .unwrap();
    culture[fish].known = false;
    culture[fish].arrival = None;
    let mut present = vec![false; rules.goods.len()];
    assert!(
        !trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish),
        "absent, no trial"
    );
    // A waiting visitor's cargo makes the fish present at the day's snapshot.
    present[fish] = true;
    let (total, _) = food_total(&rules, &place, 0).unwrap();
    assert!(
        total > 0,
        "a resident household has a food target to carve a trial from"
    );
    assert!(
        trial_target_goods(&rules, &place, 0, &culture, &present)
            .unwrap()
            .contains(&fish)
    );
    let culture_id = place.pops[0].culture.clone();
    let wanted = vec![false; rules.goods.len()];
    let base: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place
        .market
        .snapshot(&present, &wanted, &base, 365)
        .unwrap();
    let place_id = place.id.clone();
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture_id.clone(), culture)]),
        ..EconomyState::default()
    };
    let places = culture_trial_places(&rules, &state).unwrap();
    assert_eq!(places[&(culture_id.clone(), fish)], [place_id]);
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}

/// A fuel no profile lists, held and burned by a household, is introduced by its first use and adopted by use at a later 1st: the whole
/// path from the hearth's ledger through the saved arrival (CK-463 section 5).
#[test]
fn an_unfamiliar_fuel_burned_by_a_household_is_introduced_by_its_use_then_adopted() {
    let mut rules = shipped();
    tests::flatten_pasture(&mut rules);
    let mut state = tests::shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    place.pops[0].workers = 15;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[wood] = 1;
    place.pops[0].consumption.hearth_milli = 0;
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries =
        culture_goods::opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    entries[wood].known = false;
    entries[wood].arrival = None;
    state.culture_goods.insert(culture.clone(), entries);
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, &mut state.places[0], 0, &prices, &mut ledger).unwrap();
    credit_culture_use(&mut state, &ledger.culture_used, 770).unwrap();
    let met = &state.culture_goods[&culture][wood];
    assert_eq!(met.arrival, Some(year(770, ArrivalSource::Introduced)));
    assert_eq!(met.used_year, 1000, "one load used");
    assert!(!met.known);
    // The next 1st checks it against the saved sample: 15 people at the good's rate need one unit, and one was used.
    let rates: Vec<u16> = rules.goods.iter().map(|good| good.learn_pm).collect();
    let costs: Vec<u64> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut sample = CultureSample::default();
    advance(
        state.culture_goods.get_mut(&culture).unwrap(),
        &mut sample,
        15,
        (771, 2),
        &rates,
        &costs,
        100,
        250,
        2000,
    )
    .unwrap();
    let adopted = &state.culture_goods[&culture][wood];
    assert!(adopted.known);
    assert_eq!(
        adopted.arrival,
        Some(year(771, ArrivalSource::AdoptedByUse))
    );
    assert_eq!(sample.people, 15);
}

/// A visitor-only witness through the daily snapshot (CK-463 section 5): the unknown fish is only in the cargo of an expedition waiting
/// at the place. The snapshot before the noon exchange leaves it out, the eligible one makes it present, and the class trial of the
/// resident pop then introduces it and names the place.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows one saved visitor through the daily snapshot. "
)]
fn a_waiting_visitors_cargo_alone_makes_an_unknown_class_good_present_in_the_daily_snapshot() {
    let mut rules = fixtures::rules();
    let mut home = fixtures::place(&rules, 1);
    home.id = "home".to_owned();
    let mut resident = fixtures::place(&rules, 1);
    resident.id = "resident".to_owned();
    resident.buildings.clear();
    resident.pops[0].employment.clear();
    resident.pops[0].stock.fill(0);
    resident.pops[0].consumption.pantry_kcal.fill(0);
    {
        let profile = rules.diet_profiles.get_mut(&resident.pops[0].kind).unwrap();
        profile.remove("white_fish");
        profile.insert("fish".to_owned(), 100);
    }
    let fish = fixtures::good(&rules, "white_fish");
    let culture_id = resident.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries =
        culture_goods::opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    entries[fish].known = false;
    entries[fish].arrival = None;
    let mut state = fixtures::world(vec![home, resident]);
    state.culture_goods.insert(culture_id.clone(), entries);
    // The cargo is fish and nothing else; nothing resident holds or makes fish.
    let mut plan = expedition_tests::the_plan(&rules, 4, 4);
    plan.cargo = vec![0; rules.goods.len()];
    plan.cargo[fish] = 5;
    state.places[0].trade.expeditions.push(Expedition {
        number: 1,
        trader: 0,
        food: plan.planning_food.clone(),
        cargo: plan.cargo.clone(),
        supplies: plan.supplies.clone(),
        plan,
        groups: vec![],
        vehicles: vec![],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        gone: false,
        fed: None,
        phase: Phase::Waiting,
        traded: false,
        received: vec![0; rules.goods.len()],
        received_live: vec![0; rules.goods.len()],
        received_spoilage: spoilage::Ages::default(),
        sold: vec![0; rules.goods.len()],
        homeward_load: vec![0; rules.goods.len()],
        market_packed_cargo: vec![0; rules.goods.len()],
        market_packed_supplies: vec![0; rules.goods.len()],
        market_appended: vec![0; rules.goods.len()],
        market_departure_bought: vec![0; rules.goods.len()],
        market_departure_supplies: vec![0; rules.goods.len()],
        received_fleece: BTreeMap::new(),
        received_conditions: herd_condition::Conditions::default(),
        cargo_spoilage: spoilage::Ages::default(),
        leg: 0,
        done: ck_sim::exact_ratio::ExactRatio::default(),
        pace_pm: 1000,
        limiter: Limiter::Nothing,
        reckoned: vec![],
        reckoned_cargo: vec![],
        reckoned_mode: Mode::Land,
        left: 0,
        arrived: Some(11),
        daily: false,
        loaded: vec![],
    });
    let snapshot = |state: &mut EconomyState, now: u64| {
        let mut markets = vec![good_market::Market::default(); state.places.len()];
        good_market::advance_markets(&rules, state, &mut markets, now).unwrap();
        for (place, market) in state.places.iter_mut().zip(markets) {
            place.market = market;
        }
    };
    // Before the visitor is eligible for the noon exchange: not present, so no trial and no contact.
    snapshot(&mut state, 11);
    assert!(
        !state.places[1]
            .market
            .day_presence(rules.goods.len())
            .unwrap()[fish]
    );
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(state.culture_goods[&culture_id][fish].arrival, None);
    assert!(
        !culture_trial_places(&rules, &state)
            .unwrap()
            .contains_key(&(culture_id.clone(), fish))
    );
    // Eligible: the cargo makes the fish present at the resident place, the class trial is met, and the place is named.
    snapshot(&mut state, 12);
    assert!(
        state.places[1]
            .market
            .day_presence(rules.goods.len())
            .unwrap()[fish]
    );
    assert_eq!(
        culture_trial_places(&rules, &state).unwrap()[&(culture_id.clone(), fish)],
        ["resident".to_owned()]
    );
    record_trial_contacts(&rules, &mut state, 768).unwrap();
    assert_eq!(
        state.culture_goods[&culture_id][fish].arrival,
        Some(year(768, ArrivalSource::Introduced))
    );
}
