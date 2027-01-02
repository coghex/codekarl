//! Recipes of a method that can take the place of each other.

use crate::state_records::supply::Requirement;
use ck_sim::exact_ratio::ExactRatio;

/// One recipe of a group that can take the place of the others.
#[derive(Clone, Debug)]
pub struct Alternative {
    /// What a batch needs.
    pub requirements: Vec<Requirement>,
    /// Whether each need is brought in.
    pub procured: Vec<bool>,
    /// The batches of the year.
    pub batches: ExactRatio,
    /// What a batch needs of a container.
    pub container_per_batch: ExactRatio,
    /// The work of a batch, in thousandths of a day.
    pub work_milli: u64,
    /// Whether the recipe runs on every day of the year.
    pub all_year: bool,
    /// Its place in the order in which the group's materials are bought (CK-813), from 0.
    pub rank: usize,
    /// The goods that the recipe makes, by-products too.
    pub makes: Vec<usize>,
}

/// The recipes of a method that can take each other's place.
#[derive(Clone, Debug)]
pub struct Group {
    /// The first of them among the method's recipes.
    pub start: usize,
    /// The one after the last.
    pub end: usize,
    /// The recipes.
    pub recipes: Vec<Alternative>,
    /// The one that the building prefers.
    pub preferred: usize,
    /// The containers that a full year needs.
    pub full_containers: ExactRatio,
}
