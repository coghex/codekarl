//! Fuel that homes leave.

pub mod after_homes;

pub(crate) use ck_economy::internal::production::fuel::{
    cheapest_class_member, class_ranking_with_effective, compare_effective_rate,
};
