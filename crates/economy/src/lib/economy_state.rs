//! Economy state.

use crate::{
    BTreeMap, BuildingState, Canonical, CanonicalError, CounterBuckets, DailyMarketOrders,
    DataError, PlaceTrade, PopState, Reader, TradeCounters, contracts, fmt, market_data,
    missing_data, population, security,
};

/// A location's economy state and saved local prices.
#[derive(Clone, PartialEq, Eq)]
pub struct PlaceState {
    /// Saved cheapest food reference from this month's opening price step.
    pub month_food_reference: Option<contracts::FoodReference>,
    /// Saved members of this place's sparse goods market.
    pub market: market_data::Market,
    /// Derived current-month opening prices in good order, rebuilt from the market and rules.
    pub month_opening_prices_milli: Vec<u64>,
    /// Derived supply plans, excluded from saves and state equality.
    pub supply_cache: crate::state_records::supply::Cache,
    /// Calendar year used by annual building supply targets.
    pub supply_year: u16,
    /// The game hour the place is at. Households count the days ahead of them from it (CK-786).
    pub now: ck_sim::GameTime,
    /// Scenario-local location key.
    pub id: String,
    /// Pop slots are append-only: existing indices never move or disappear.
    pub pops: Vec<PopState>,
    /// Buildings in authored order.
    pub buildings: Vec<BuildingState>,
    /// Derived local prices in good order, represented in thousandths.
    pub prices_milli: Vec<u64>,
    /// Saved area prepared for construction, in square metres.
    pub prepared_m2: u64,
    /// Saved development in thousandths.
    pub development_pm: u32,
    /// Derived daily price-drift carries in good order, with denominator 1000.
    pub price_drift_carries: Vec<i64>,
    /// Degree-hours for the twelve completed months, oldest first.
    pub dh_months: Vec<u64>,
    /// Number of days represented by each completed month.
    pub dh_month_days: Vec<u8>,
    /// Degree-hours accumulated in the current calendar month.
    pub dh_month_now: u64,
    /// Counted days in the current month.
    pub dh_days_now: u8,
    /// Orders from the latest daily price step; derived for display and excluded from saved state.
    pub last_market_orders: Option<DailyMarketOrders>,
    /// Saved place-specific water conditions.
    pub waters: PlaceWaters,
    /// Display-only monthly event counters.
    pub counters: CounterBuckets,
    /// The place's vehicles and jobs, and the days its buildings' workers were away on them (CK-431). Saved.
    pub trade: PlaceTrade,
    /// Saved per-place homicide record and latest security snapshot headcount (CK-471).
    pub security: security::PlaceRecord,
    /// Units dug from the place's own ground in a year, in the order of the rules' dug goods; empty until something is dug (CK-680).
    pub dug_ground: Vec<crate::DugGround>,
    /// The pounds of salted meat that the homes order for a year after their fresh food, as the start or the place's last look reckoned them
    /// (CK-835). Saved.
    pub salted_meat_orders: u128,
    /// What each food building, by index, is forecast to make in a year with the people the start counted for it: from the builder until the
    /// opening's last hiring has shared it out among the final owners (CK-775). Empty after that, and never saved.
    #[doc(hidden)]
    pub opening_food: Vec<(usize, BTreeMap<String, u64>)>,
    /// The supper already eaten today and the flour on its way, as a view of other records. Never saved (CK-894).
    pub food_day: crate::food_plan::FoodDay,
}

// The trace digest uses this stable representation; derived memoization is not state.
#[expect(
    clippy::missing_fields_in_debug,
    reason = "The derived cache and the builder's forecasts are excluded to preserve the state trace digest."
)]
impl fmt::Debug for PlaceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaceState")
            .field("month_food_reference", &self.month_food_reference)
            .field("market", &self.market)
            .field(
                "month_opening_prices_milli",
                &self.month_opening_prices_milli,
            )
            .field("supply_year", &self.supply_year)
            .field("now", &self.now)
            .field("id", &self.id)
            .field("pops", &self.pops)
            .field("buildings", &self.buildings)
            .field("prices_milli", &self.prices_milli)
            .field("prepared_m2", &self.prepared_m2)
            .field("development_pm", &self.development_pm)
            .field("price_drift_carries", &self.price_drift_carries)
            .field("dh_months", &self.dh_months)
            .field("dh_month_days", &self.dh_month_days)
            .field("dh_month_now", &self.dh_month_now)
            .field("dh_days_now", &self.dh_days_now)
            .field("last_market_orders", &self.last_market_orders)
            .field("waters", &self.waters)
            .field("counters", &self.counters)
            .field("trade", &self.trade)
            .field("security", &self.security)
            .field("dug_ground", &self.dug_ground)
            .field("salted_meat_orders", &self.salted_meat_orders)
            .finish()
    }
}

/// Saved water conditions for one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceWaters {
    /// Mean oily-fish share, per thousand.
    pub oily_share_pm: u16,
    /// Monthly rough-water chances, per thousand.
    pub rough_pm: Vec<u16>,
    /// Saved oily-fish abundance, per thousand.
    pub abundance_pm: u16,
}

impl Default for PlaceWaters {
    fn default() -> Self {
        Self {
            oily_share_pm: 300,
            rough_pm: vec![300, 300, 200, 200, 100, 100, 100, 100, 100, 200, 300, 300],
            abundance_pm: 1000,
        }
    }
}

impl Canonical for PlaceWaters {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.oily_share_pm.encode(out)?;
        self.rough_pm.encode(out)?;
        self.abundance_pm.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            oily_share_pm: u16::decode(input)?,
            rough_pm: Vec::<u16>::decode(input)?,
            abundance_pm: u16::decode(input)?,
        })
    }
}

/// Saved game seed for water draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waters {
    /// Seed for reproducible play draws.
    pub seed: u64,
}

impl Canonical for Waters {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.seed.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            seed: u64::decode(input)?,
        })
    }
}

/// A peasant without work whom the start keeps for a place of a workshop or camp (CK-821). In the opening's last turn of hiring, once the
/// named people are known, the peasant becomes a labourer and takes it.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPeasant {
    pub building: usize,
    pub job: String,
    pub giver_slot: usize,
    pub sex: population::Sex,
}

/// The peasants whom the start keeps for the places of workshops and camps, by place, until the opening's last turn of hiring (CK-821).
/// Never saved, and no part of what makes two states equal.
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct OpeningPeasantReservations(pub Vec<Vec<HeldPeasant>>);

impl PartialEq for OpeningPeasantReservations {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for OpeningPeasantReservations {}

/// Canonical saved economy state; all lookup maps are represented in stable vectors.
#[derive(Clone, PartialEq, Eq)]
pub struct EconomyState {
    /// Saved meal boundary and noon allowances awaiting supper.
    pub supper: crate::SupperState,
    /// Shared contract records, credit and unsettled estate holds.
    pub contracts: contracts::ContractBook,
    /// Saved knowledge, taste and annual counters by culture and good order.
    pub culture_goods: BTreeMap<String, Vec<crate::state_records::culture::CultureGood>>,
    /// The population each culture's learning checks count, saved on each 1st of a month (CK-463).
    pub culture_samples: BTreeMap<String, crate::state_records::culture::CultureSample>,
    /// Places in scenario-file order.
    pub places: Vec<PlaceState>,
    /// How many vehicles and jobs have been numbered (CK-431). Saved.
    pub trade: TradeCounters,
    /// Saved seed for water draws.
    pub waters: Waters,
    /// Serial to assign to the next committed population.
    pub next_pop_serial: u64,
    /// True only while the opening builder is working with unsplit totals; never saved.
    #[doc(hidden)]
    pub provisional_opening: bool,
    /// Held only between the building of the start and the opening's last turn of hiring; never saved.
    #[doc(hidden)]
    pub opening_peasant_reservations: OpeningPeasantReservations,
}

// Keep the transient builder flag and reservations out of the canonical-state diagnostic form.
#[expect(
    clippy::missing_fields_in_debug,
    reason = "The unsaved builder flag and reservations are not canonical state."
)]
impl fmt::Debug for EconomyState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EconomyState")
            .field("supper", &self.supper)
            .field("contracts", &self.contracts)
            .field("culture_goods", &self.culture_goods)
            .field("culture_samples", &self.culture_samples)
            .field("places", &self.places)
            .field("trade", &self.trade)
            .field("next_pop_serial", &self.next_pop_serial)
            .finish()
    }
}

impl Default for EconomyState {
    fn default() -> Self {
        Self {
            supper: crate::SupperState::default(),
            contracts: contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            places: Vec::new(),
            trade: TradeCounters::default(),
            waters: Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: OpeningPeasantReservations::default(),
        }
    }
}

/// Take the next number of a pop and give its identity.
///
/// # Errors
/// Returns an error when no number is left.
pub fn allocate_pop_id(next: &mut u64) -> Result<u64, DataError> {
    let serial = *next;
    *next = serial
        .checked_add(1)
        .ok_or_else(|| missing_data("pop.id".to_owned(), "population serial exhausted"))?;
    Ok(ck_sim::pop_id(serial))
}

/// Set the place's clock. A date outside the calendar has no hour. The day's own steps refuse it.
#[inline]
pub fn set_clock(place: &mut PlaceState, date: ck_sim::Date) {
    if let Ok(now) = ck_sim::GameTime::from_date(date) {
        place.now = now;
    }
}
