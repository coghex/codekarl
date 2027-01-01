//! Local market snapshots, cached forecasts, and expected trading days.

use super::{
    BTreeMap, DataError, EconomyState, LookTaste, Phase, PlaceState, PlaceStockPreview,
    PlaceSupply, Rules, look_taste, missing_data, swap, trade,
};
use std::sync::OnceLock;

/// What the markets and the pop look like at the look, and what the trips under way have spoken for.
pub(super) struct Forecasts {
    /// Goods the plans under way are to take from each place, `[place][good]`.
    pub(super) spoken: Vec<Vec<u64>>,
    /// Goods the plans under way are to bring to each pop, by `(place, pop)`.
    pub(super) expected: BTreeMap<(usize, u32), Vec<u64>>,
}

impl Forecasts {
    /// A plan gives way to what happened (r5 3.5 item 9): a trip that has traded counts what it has aboard as what home is to expect and
    /// takes nothing more from the place; a given-up job counts for nothing.
    fn new(rules: &Rules, state: &EconomyState) -> Self {
        let goods = rules.goods.len();
        let mut spoken = vec![vec![0_u64; goods]; state.places.len()];
        let mut expected: BTreeMap<(usize, u32), Vec<u64>> = BTreeMap::new();
        let mut add = |home: usize,
                       pop: u32,
                       destination: Option<usize>,
                       wanted: &[u64],
                       received: &[u64]| {
            let row = expected
                .entry((home, pop))
                .or_insert_with(|| vec![0; goods]);
            for (slot, units) in row.iter_mut().zip(wanted) {
                *slot = slot.saturating_add(*units);
            }
            if let Some(destination) = destination {
                for (index, (slot, units)) in spoken[destination].iter_mut().zip(wanted).enumerate()
                {
                    *slot = slot.saturating_add(
                        units.saturating_sub(received.get(index).copied().unwrap_or(0)),
                    );
                }
            }
        };
        for (home, place) in state.places.iter().enumerate() {
            for job in &place.trade.jobs {
                if job.given_up.is_some() {
                    continue;
                }
                match &job.kind {
                    trade::JobKind::Trade { plan } => {
                        add(
                            home,
                            job.pop,
                            Some(plan.destination as usize),
                            &plan.wanted,
                            &[],
                        );
                    }
                    trade::JobKind::Build {
                        trip: Some(trip), ..
                    } => add(
                        home,
                        job.pop,
                        Some(trip.destination as usize),
                        &trip.wanted,
                        &[],
                    ),
                    _ => {}
                }
            }
            for expedition in &place.trade.expeditions {
                if expedition.traded || expedition.phase == Phase::Homeward {
                    // Home is to expect what is aboard, less its supplies.
                    let aboard: Vec<u64> = expedition.cargo.clone();
                    add(home, expedition.trader, None, &aboard, &[]);
                } else {
                    add(
                        home,
                        expedition.trader,
                        Some(expedition.plan.destination as usize),
                        &expedition.plan.wanted,
                        &expedition.received,
                    );
                }
            }
        }
        Self { spoken, expected }
    }
}

/// What the looks of one hour have worked out of a place.
pub struct CachedPlace {
    pub(super) locks: crate::contracts::PlaceEstateLocks,
    /// The place as its market sees it.
    pub snapshot: swap::PlaceMarketSnapshot,
    /// Locked supply view retained from `PlaceMarketSnapshot::new_with_supply_view` when `locks` is non-empty.
    locked_view: Option<PlaceState>,
    /// Read-only building sells and contract ownership shares shared by outbound previews and vehicle makeability.
    stock_preview: OnceLock<Result<PlaceStockPreview, DataError>>,
    /// What vehicles can be made of here, reckoned when a trader of the place first asks.
    supply: OnceLock<Result<PlaceSupply, DataError>>,
}

impl CachedPlace {
    #[cfg(test)]
    pub(super) fn build(
        rules: &Rules,
        state: &EconomyState,
        place_index: usize,
    ) -> Result<Self, DataError> {
        Self::build_at(rules, state, place_index, None)
    }

    /// The market of a place, with its homes' orders for the sun of a latitude, or as the opening makes them.
    pub(super) fn build_at(
        rules: &Rules,
        state: &EconomyState,
        place_index: usize,
        latitude_e4: Option<i32>,
    ) -> Result<Self, DataError> {
        let place = &state.places[place_index];
        // Exact validation precedence: look_taste (`market.presence`) ->
        // PlaceEstateLocks::snapshot (`trade.look`) -> PlaceMarketSnapshot::new (`swap.estate`).
        let day = look_taste(rules, state, place, latitude_e4)?;
        let taste = day.as_ref().map(LookTaste::snapshot);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
            .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
        let (snapshot, locked_view) =
            swap::PlaceMarketSnapshot::new_with_supply_view(rules, place, taste.as_ref(), &locks)?;
        Ok(Self {
            locks,
            snapshot,
            locked_view,
            stock_preview: OnceLock::new(),
            supply: OnceLock::new(),
        })
    }

    /// Borrowed locked supply view (or `place` directly when estate locks are empty).
    pub(super) fn supply_view<'a>(&'a self, place: &'a PlaceState) -> &'a PlaceState {
        self.locked_view.as_ref().unwrap_or(place)
    }

    /// Building sells and contract ownership shares needed by outbound spoilage previews and vehicle makeability.
    /// Does not run vehicle-specific validation (`most_needed`) and is single-initialized under contention.
    pub(super) fn stock_preview(
        &self,
        rules: &Rules,
        place: &PlaceState,
    ) -> Result<&PlaceStockPreview, DataError> {
        self.stock_preview
            .get_or_init(|| {
                PlaceStockPreview::new(rules, place, &self.locks, self.supply_view(place))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// What vehicles can be made of at this place, whose state in this hour `place` is.
    pub(super) fn supply(
        &self,
        rules: &Rules,
        place: &PlaceState,
    ) -> Result<&PlaceSupply, DataError> {
        self.supply
            .get_or_init(|| {
                PlaceSupply::new_with_view(rules, place, &self.locks, self.supply_view(place))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    #[cfg(test)]
    pub(super) fn supply_initialized(&self) -> bool {
        self.supply.get().is_some()
    }
}

/// Per-hour look cache across `run_looks` and `run_first_looks` (CK-532).
/// Invalidated for `place` (and `forecasts`) whenever a look commits a decision.
pub struct LookCache {
    pub(super) enabled: bool,
    /// What a look has worked out of each place.
    pub places: Vec<Option<CachedPlace>>,
    pub(super) forecasts: Option<Forecasts>,
    /// The places' latitudes. None in the opening's looks.
    pub(super) latitudes: Vec<Option<i32>>,
    #[cfg(test)]
    pub(super) place_builds: usize,
    #[cfg(test)]
    pub(super) forecast_builds: usize,
}

impl LookCache {
    /// A cache for so many places, with nothing in it.
    #[must_use]
    pub fn new(place_count: usize) -> Self {
        Self {
            enabled: true,
            places: (0..place_count).map(|_| None).collect(),
            forecasts: None,
            latitudes: vec![None; place_count],
            #[cfg(test)]
            place_builds: 0,
            #[cfg(test)]
            forecast_builds: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn disabled(place_count: usize) -> Self {
        Self {
            enabled: false,
            places: (0..place_count).map(|_| None).collect(),
            forecasts: None,
            latitudes: vec![None; place_count],
            place_builds: 0,
            forecast_builds: 0,
        }
    }

    pub(super) fn invalidate_place(&mut self, place: usize) {
        if let Some(slot) = self.places.get_mut(place) {
            *slot = None;
        }
        self.forecasts = None;
    }

    pub(super) fn place_entry(
        &mut self,
        rules: &Rules,
        state: &EconomyState,
        place_index: usize,
    ) -> Result<&CachedPlace, DataError> {
        if !self.enabled || self.places[place_index].is_none() {
            let latitude = self.latitudes[place_index];
            let entry = CachedPlace::build_at(rules, state, place_index, latitude)?;
            self.insert(place_index, entry);
        }
        Ok(self.places[place_index]
            .as_ref()
            .expect("place cache entry populated above"))
    }

    pub(super) fn insert(&mut self, place_index: usize, entry: CachedPlace) {
        #[cfg(test)]
        {
            self.place_builds += 1;
        }
        self.places[place_index] = Some(entry);
    }

    pub(super) fn forecasts(&mut self, rules: &Rules, state: &EconomyState) -> &Forecasts {
        if !self.enabled || self.forecasts.is_none() {
            #[cfg(test)]
            {
                self.forecast_builds += 1;
            }
            self.forecasts = Some(Forecasts::new(rules, state));
        }
        self.forecasts
            .as_ref()
            .expect("forecasts cache populated above")
    }
}

/// Count the expected trading days from the goods that actually change hands.
pub(super) fn expected_market_days(
    rules: &Rules,
    pool: crate::market::PlacePool,
    given: &[u64],
    received: &[u64],
) -> Option<u64> {
    if given.len() != rules.goods.len() || received.len() != rules.goods.len() {
        return None;
    }
    let (mut volume, mut weight) = (0_u128, 0_u128);
    for ((good, &out), &incoming) in rules.goods.iter().zip(given).zip(received) {
        let units = u128::from(out).checked_add(u128::from(incoming))?;
        volume = volume.checked_add(units.checked_mul(u128::from(good.volume_ml))?)?;
        weight = weight.checked_add(units.checked_mul(u128::from(good.weight_g))?)?;
    }
    let axis = |amount: u128, capacity: u128| {
        if capacity == 0 {
            0
        } else {
            amount.div_ceil(capacity)
        }
    };
    let days = 1_u128
        .max(axis(volume, pool.volume_ml))
        .max(axis(weight, pool.weight_g));
    if days > u128::from(rules.expedition.most_market_days) {
        return None;
    }
    u64::try_from(days).ok()
}
