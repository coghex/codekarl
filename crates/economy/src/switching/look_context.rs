//! What a look knows of its place.

use super::{
    BTreeMap, DataError, LandCounts, PlaceState, Rules, Usage, WantedBase, wanted_base_under,
};

/// A read-only place snapshot shared only until a switch changes that place.
pub(super) struct PlaceLookContext {
    pub(super) quality: crate::FarmlandQuality,
    pub(super) base: WantedBase,
    pub(super) usage: Usage,
    pub(super) eligibility: Option<(u16, u8)>,
    /// Keep the state each candidate would leave in the look (CK-541 §3.3).
    pub(super) collect_after: bool,
}

impl PlaceLookContext {
    /// In play, with the place's latitude, the households' wants begin with what their bodies are short of.
    #[expect(
        clippy::too_many_arguments,
        reason = "The wants rest on the place, its ground, its day and its sky."
    )]
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        jobs: &BTreeMap<String, u64>,
        month: u8,
        year: Option<u16>,
        prices: &[u64],
        latitude_e4: Option<i32>,
    ) -> Result<Self, DataError> {
        let book = crate::contracts::ContractBook::default();
        Self::under(
            rules,
            place,
            land,
            jobs,
            month,
            year,
            prices,
            latitude_e4,
            &book,
        )
    }

    /// The same for a place whose estates hold what `book` says.
    #[expect(
        clippy::too_many_arguments,
        reason = "The wants rest on the place, its ground, its day and its sky."
    )]
    pub(super) fn under(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        jobs: &BTreeMap<String, u64>,
        month: u8,
        year: Option<u16>,
        prices: &[u64],
        latitude_e4: Option<i32>,
        book: &crate::contracts::ContractBook,
    ) -> Result<Self, DataError> {
        let quality = crate::FarmlandQuality::of(land)?;
        let base = wanted_base_under(
            rules,
            place,
            jobs,
            month,
            &quality,
            year.unwrap_or(1).max(1),
            prices,
            latitude_e4,
            book,
        )?;
        let usage = Usage::new(rules, place)?;
        Ok(Self {
            quality,
            base,
            usage,
            eligibility: year.map(|year| (year, month)),
            collect_after: false,
        })
    }
}
