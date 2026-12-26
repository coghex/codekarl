//! Slots, generated marriage candidates and real households (CK-369 §4, §6, §7).
//!
//! The people are built as records and loaded through the canonical encoding, so that a case controls exactly who exists; what the generator
//! makes is then read back. Every refusal is checked to leave the store, the archive and the pops as they were.

#[path = "../support/mod.rs"]
mod support;

use ck_characters::{
    CharacterStore, Error, EventError, Office, Populations, Sex, UNKNOWN,
    generator::{Birth, GenerateRequest, SlotAges, SlotRequest},
};

use ck_economy::LifeCycle;

use ck_sim::GameTime;

use support::*;

/// These cases are slice 7's own: the generator's rules with the relatives' death curve **off** (CK-370 §5), whose conditioned ancestors keep
/// CK-369's streams. The shipped data (curve on) is exercised by the start's tests.
fn shipped() -> &'static LifeCycle {
    without_relative_deaths()
}

const PPB: u64 = 1_000_000_000;

fn today() -> GameTime {
    date(768, 10, 9)
}

fn pops() -> Pops {
    Pops::new()
        .pop("tara", 0, "noble", "ulaid", 1_000_000)
        .pop("tara", 1, "peasant", "ulaid", 1_000_000)
        .pop("emain", 0, "noble", "ulaid", 1_000_000)
        .pop("far", 0, "noble", "ulaid", 1_000_000)
        .pop("york", 0, "noble", "northumbrian", 1_000_000)
        .apart("tara", "emain", 30_000)
        .apart("tara", "far", 200_000)
        .apart("tara", "york", 40_000)
        .apart("emain", "york", 60_000)
        .apart("emain", "far", 170_000)
}

/// A person of `age` whole years on 9 October 768 (born 3 March).
fn aged(
    id: u64,
    sex: Sex,
    age: u16,
    place: &str,
    slot: u32,
    house: &str,
) -> ck_characters::Character {
    person(id, sex, date(768 - age, 3, 3), locator(place, slot), house)
}

fn ruler(mut c: ck_characters::Character) -> ck_characters::Character {
    c.office = Some(Office::Ruler);
    c
}

fn slot(key: &str, kind: &str, house: &str, count: u32) -> SlotRequest {
    SlotRequest {
        key: key.to_owned(),
        kind: kind.to_owned(),
        court: locator("tara", 0),
        house: house.to_owned(),
        count,
        ages: None,
        today: today(),
        sex: None,
        slot: String::new(),
        noble_families_only: false,
    }
}

fn fill(
    store: &mut CharacterStore,
    env: &mut Env,
    pops: &Pops,
    asked: &SlotRequest,
) -> Result<ck_characters::generator::SlotOutcome, EventError> {
    store.fill_slot(&mut world(shipped(), env, pops, 5), asked)
}

/// The store after a save and a reload.
fn reloaded(store: &CharacterStore) -> CharacterStore {
    <CharacterStore as ck_sim::Canonical>::from_bytes(
        &ck_sim::Canonical::to_bytes(store).expect("encodes"),
    )
    .expect("decodes")
}

mod households;
mod marriage_candidates;
mod slots;
