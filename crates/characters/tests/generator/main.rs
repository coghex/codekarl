//! The generator (CK-369, characters slice 7): the recipe, the generated past, heads, languages and the transaction.
//!
//! Characters are made through `generate` on the shipped rules and events: a fixed seed makes every outcome exact, a rule is checked on every
//! seed of a range, and a rate is held to its reference band over a large sample.

#[path = "../support/mod.rs"]
mod support;

use ck_characters::{
    CharacterStore, Error, EventError, Sex, UNKNOWN,
    generator::{Birth, GenerateRequest, Member},
};

use ck_economy::{events::ROLES, genetics::PPB};

use ck_sim::Canonical;

use support::*;

fn tara() -> Pops {
    Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000)
}

fn today() -> ck_sim::GameTime {
    date(768, 10, 9)
}

fn request(sex: Sex, from: ck_sim::GameTime, to: ck_sim::GameTime, key: &str) -> GenerateRequest {
    GenerateRequest::new(
        locator("tara", 0),
        sex,
        Birth::Between(from, to),
        key,
        today(),
    )
}

mod archive;
mod creation;
mod past;
