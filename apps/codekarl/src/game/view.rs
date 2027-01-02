//! The economy view (milestone 9, slice 3; design §6): an immutable, plain-data picture of every place's economy that the
//! simulation builds and the UI reads. The UI never reads the live state.
//!
//! A view is built from the state at the start, after a load, and after the daily noon and supper ticks.
//! Each carries a revision that rises with every new view, including a load. Monthly births, deaths and overflow losses come
//! from the saved `last` counter buckets; the view does not advance the economy.
//!
//! Everything here is simulation-side code: it lives in `game/` so that the build id covers it (a change to the display rules
//! is a change to what a save means to the UI, and the numbers it derives are checked by tests).

use ck_economy::{BuildingState, EconomyState, LandCounts, PlaceState, PopState, Rules};
use ck_sim::Date;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// A pop's store, in millilitres per person (design §3.15: 720 L).
const POP_STORE_ML_PER_PERSON: u64 = 720_000;
/// A storehouse level's store, in millilitres: 50 people's worth of a pop store (design §3.18).
const STOREHOUSE_STORE_ML_PER_LEVEL: u64 = 50 * POP_STORE_ML_PER_PERSON;
/// One good's price at a place against its base price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PriceView {
    /// The good's key.
    pub(crate) good: String,
    /// Display categories from root to this good's category.
    pub(crate) category_path: Vec<String>,
    /// Open-vocabulary data tags from the good definition, in authored order.
    pub(crate) tags: Vec<String>,
    /// The local price in thousandths of a value unit.
    pub(crate) price_milli: u64,
    /// The base price in whole value units.
    pub(crate) base: u64,
    /// Units bought in the latest daily price step, absent before the first step.
    pub(crate) bought: Option<u128>,
    /// Units offered in the latest daily price step, absent before the first step.
    pub(crate) offered: Option<u128>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StockView {
    pub(crate) good: String,
    pub(crate) amount: u64,
    pub(crate) charged_ml: u64,
    pub(crate) outside: bool,
}

/// The body of a pop as the health tab shows it (CK-459 §5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "One flag per condition the health tab lists"
)]
pub(crate) struct BodyView {
    /// Mean mass per cell in grams.
    pub(crate) mass_g: [i64; 10],
    /// Mean height per cell in millimetres (0 for cells that keep none).
    pub(crate) height_mm: [i64; 10],
    /// Mean strength per cell in thousandths of a point (0 for cells that keep none).
    pub(crate) strength_milli: [i64; 10],
    /// The effective baseline strength, men then women, in thousandths of a point.
    pub(crate) strength_base_milli: [i64; 2],
    /// The genetic height, men then women, in millimetres.
    pub(crate) height_base_mm: [i64; 2],
    /// Any adult cell is obese (the heavy figure).
    pub(crate) obese: bool,
    /// The heaviest obese adult cell's weight in per-mille of its baseline, or 0 when none is obese (§5.1: the icon says why).
    pub(crate) obese_pm: i64,
    /// An adult cell is tall and strong.
    pub(crate) tall_and_strong: bool,
    /// Gout among the men reaches the display share.
    pub(crate) gout_men: bool,
    /// The childhood record's height offset is stunted.
    pub(crate) stunted: bool,
    /// The childhood record's height offset in thousandths of a centimetre.
    pub(crate) height_offset_milli_cm: i64,
}

/// Demographic state captured at the same revision as the rest of a pop view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DemographyView {
    pub(crate) cells: ck_economy::population::Population,
    pub(crate) weights: [i64; 10],
    /// Each cell's mean body (CK-459 §5): mass in grams, height in millimetres, strength in thousandths of a point.
    pub(crate) body: BodyView,
    pub(crate) employed: ck_economy::SexCounts,
    pub(crate) free: ck_economy::SexCounts,
    pub(crate) clothing_pm: u16,
    pub(crate) clothing_tenths: u64,
    pub(crate) clothing_days: Option<u64>,
    pub(crate) fuel_days: Option<u64>,
    pub(crate) diseases: Vec<DiseaseView>,
    pub(crate) open_month: Option<u64>,
    pub(crate) current: ck_economy::deaths::DemographyMonth,
    pub(crate) months: Vec<ck_economy::deaths::DemographyMonth>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiseaseView {
    pub(crate) id: String,
    pub(crate) sick: u64,
    pub(crate) immune: u64,
    pub(crate) introduction_ppm: u32,
    pub(crate) work_penalty_pm: u16,
}

/// One pop, as the Pops tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopView {
    /// Stable economy pop identifier (0 only in synthetic view fixtures).
    pub(crate) id: u64,
    /// Monthly status snapshot and its latest live funded herd rows.
    pub(crate) status: Option<StatusView>,
    /// Monthly/opening security snapshot and resolved modifier breakdown (CK-476).
    pub(crate) security: Option<SecurityView>,
    /// Pop credit score and structurally seekable contract minimums (CK-476).
    pub(crate) credit: CreditView,
    /// Active contracts involving this pop, in creation order (CK-476).
    pub(crate) contracts: Vec<PopContractView>,
    pub(crate) demography: DemographyView,
    pub(crate) stock: Vec<StockView>,
    pub(crate) room_ml: u64,
    pub(crate) kind: String,
    pub(crate) culture: String,
    pub(crate) religion: String,
    pub(crate) workers: u64,
    pub(crate) dependents: u64,
    /// Workers holding a job in a building.
    pub(crate) employed: u64,
    pub(crate) jobs: Vec<(String, String, u64)>,
    /// Workers with no place.
    pub(crate) unemployed: u64,
    /// Named able adults, whom `employed` and `unemployed` leave out.
    pub(crate) characters: u64,
    /// Workers away on trade jobs and expeditions.
    pub(crate) away: u64,
    /// Food and nutrition measurements at the most recent noon.
    pub(crate) food_energy: FoodEnergyView,
    /// Foods held by this pop, apportioned by their share of daily hunger.
    pub(crate) food: Vec<FoodView>,
    /// The three needs, in ‰.
    pub(crate) necessities: u64,
    pub(crate) niceties: u64,
    pub(crate) luxuries: u64,
    /// Satisfaction, −100 to +100.
    pub(crate) satisfaction: i64,
    /// The satisfaction the pop drifts toward on its present needs met (the economy's baseline for it; CK-378), −100 to +100.
    pub(crate) equilibrium: i64,
    /// Births and deaths in the month completed by the last counter rollover.
    pub(crate) births: u64,
    pub(crate) deaths: u64,
    /// People assigned to basic building housing by the pure housing fill.
    pub(crate) basic_housing: u64,
    /// People assigned to makeshift natural shelter by the pure housing fill.
    pub(crate) makeshift_housing: u64,
    /// Crowding in per-mille, absent for an empty pop.
    pub(crate) crowding_pm: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatusView {
    pub(crate) sample: ck_economy::status::Snapshot,
    pub(crate) cost: u64,
    /// None until the first market read after opening or loading.
    pub(crate) orders: Option<Vec<(String, String, u64)>>,
    pub(crate) room: Option<[bool; 2]>,
    pub(crate) unmet: Option<[bool; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SecurityModifierView {
    pub(crate) source: &'static str,
    pub(crate) amount_pm: i32,
    pub(crate) contract_number: Option<u64>,
    pub(crate) contract_kind: Option<String>,
    pub(crate) protector_kind: Option<String>,
    pub(crate) protector_place: Option<String>,
    pub(crate) protector_status_pm: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SecurityView {
    pub(crate) value_pm: u16,
    pub(crate) wanted_pm: u16,
    pub(crate) base_pm: u16,
    pub(crate) modifiers: Vec<SecurityModifierView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CreditMinimumView {
    pub(crate) kind: String,
    pub(crate) minimum_pm: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CreditView {
    pub(crate) value_pm: u16,
    pub(crate) minimums: Vec<CreditMinimumView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContractConsequenceView {
    pub(crate) kind: &'static str,
    pub(crate) triggers: Vec<&'static str>,
    pub(crate) active_limit_group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContractPartyView {
    pub(crate) pop_id: u64,
    pub(crate) side: String,
    pub(crate) pop_kind: String,
    pub(crate) place: String,
    pub(crate) credit_pm: u16,
    pub(crate) protection_pm: Option<u16>,
    pub(crate) forced_end: Option<ContractConsequenceView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContractResourceAmountView {
    pub(crate) resource_kind: &'static str,
    pub(crate) id: String,
    pub(crate) unit: String,
    pub(crate) millionths: u128,
    pub(crate) rounded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContractDirectionView {
    pub(crate) payer: u8,
    pub(crate) given_value_billionths: u128,
    pub(crate) initial: Vec<ContractResourceAmountView>,
    pub(crate) final_payment: Vec<ContractResourceAmountView>,
    pub(crate) term: Vec<ContractResourceAmountView>,
    pub(crate) arrears: Vec<ContractResourceAmountView>,
    pub(crate) principal: Vec<ContractResourceAmountView>,
    pub(crate) rate_pm: u16,
    pub(crate) term_due_once: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeeperDebtView {
    pub(crate) principal_milli: u128,
    pub(crate) given_value_billionths: u128,
}

/// What becomes of a kind's fief when the full term is served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FiefEndView {
    /// The client gives it back, but for what a new contract keeps on the farm.
    GivenBack,
    /// It is the client's for good.
    Kept,
    /// The kind has no fief.
    NoFief,
}

impl FiefEndView {
    fn of(kind: &ck_economy::contracts::ContractKind) -> Self {
        match kind.fief_returned {
            Some(true) => Self::GivenBack,
            Some(false) => Self::Kept,
            None => Self::NoFief,
        }
    }

    /// The name the screens read.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::GivenBack => "given_back",
            Self::Kept => "kept",
            Self::NoFief => "no_fief",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopContractView {
    pub(crate) fief_end: FiefEndView,
    pub(crate) number: u64,
    pub(crate) kind: String,
    pub(crate) icon: String,
    pub(crate) culture: Option<String>,
    pub(crate) pop_side: u8,
    pub(crate) parties: [ContractPartyView; 2],
    pub(crate) made: Date,
    pub(crate) end: Option<Date>,
    pub(crate) period_kind: &'static str,
    pub(crate) period_days: Option<u16>,
    pub(crate) duration_periods: Option<u32>,
    pub(crate) elapsed_periods: u32,
    pub(crate) periods_paid: u32,
    pub(crate) open_ended: bool,
    pub(crate) in_arrears: bool,
    pub(crate) winter_hospitality_days: Option<u64>,
    pub(crate) harvest_labour_days: Option<u64>,
    pub(crate) debt: Option<KeeperDebtView>,
    pub(crate) directions: Vec<ContractDirectionView>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "Each flag says whether one kind of figure exists or which month it covers."
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoodEnergyView {
    /// The headline: the last supper's score, or without one the live estimate.
    pub(crate) sustainability_pm: Option<u128>,
    /// The last supper's figures exist. It can turn false again: it does not say the household has ever eaten.
    pub(crate) meal_recorded: bool,
    pub(crate) no_meal_reason: Option<&'static str>,
    /// Some part of the needs below is above zero: a noon has measured this household at home.
    pub(crate) needs_recorded: bool,
    pub(crate) no_needs_reason: Option<&'static str>,
    pub(crate) eaten_kcal: u64,
    /// The last supper's burn, or without one what the household needs today.
    pub(crate) burn_kcal: u64,
    pub(crate) meal_burn_kcal: u64,
    pub(crate) live: LiveFoodView,
    pub(crate) supper_at: Option<Date>,
    pub(crate) counted_at: Option<Date>,
    pub(crate) last_month_in_kcal: u64,
    pub(crate) last_month_out_kcal: u64,
    pub(crate) month_closed: bool,
    pub(crate) month_includes_seed: bool,
    pub(crate) month_date: Option<(u16, u8)>,
    pub(crate) previous_sustainability_pm: Option<u64>,
    pub(crate) previous_month: Option<(u16, u8)>,
    pub(crate) protein_pm: u16,
    pub(crate) nutrients_pm: [u16; 5],
    pub(crate) necessity_parts_pm: [u16; 4],
    pub(crate) necessity_weights_pm: [u16; 4],
    pub(crate) nicety_parts_pm: [u16; 2],
    pub(crate) status_thresholds_pm: [u16; 9],
    pub(crate) nutrient_thresholds_pm: [u16; 5],
    pub(crate) cold_pm: Option<u64>,
    pub(crate) adult_weight_pm: Option<u64>,
    pub(crate) year: Vec<(u16, u8, u64)>,
}

impl Default for FoodEnergyView {
    fn default() -> Self {
        Self {
            sustainability_pm: None,
            meal_recorded: false,
            no_meal_reason: None,
            needs_recorded: false,
            no_needs_reason: None,
            eaten_kcal: 0,
            burn_kcal: 0,
            meal_burn_kcal: 0,
            live: LiveFoodView::default(),
            supper_at: None,
            counted_at: None,
            last_month_in_kcal: 0,
            last_month_out_kcal: 0,
            month_closed: false,
            month_includes_seed: false,
            month_date: None,
            previous_sustainability_pm: None,
            previous_month: None,
            protein_pm: 0,
            nutrients_pm: [1000; 5],
            necessity_parts_pm: [0; 4],
            necessity_weights_pm: [500, 100, 150, 250],
            nicety_parts_pm: [0; 2],
            status_thresholds_pm: [900, 600, 1100, 20, 100, 500, 850, 500, 250],
            nutrient_thresholds_pm: [300, 400, 500, 500, 400],
            cold_pm: None,
            adult_weight_pm: None,
            year: Vec::new(),
        }
    }
}

/// Food counted now, apart from what the last supper scored (CK-641): what a household can count on by its leanest day, and the
/// need to that day (CK-786). A place's amounts are its households' own, added up. The amounts are `None` when `failed`. They stay as
/// wide as they were added, so that they always add up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveFoodView {
    /// A household's stores, cargo or need could not be looked up, so there is no live figure.
    pub(crate) failed: bool,
    /// The figure now. A place's is the mean of its households', by their burn, as the last supper's is.
    pub(crate) coverage_now_pm: Option<u128>,
    /// The burn of the days to the leanest day.
    pub(crate) need_kcal: Option<u128>,
    pub(crate) held_kcal: Option<u128>,
    pub(crate) inbound_kcal: Option<u128>,
    pub(crate) expected_in_kcal: Option<u128>,
    pub(crate) expected_out_kcal: Option<u128>,
    pub(crate) net_expected_kcal: Option<i128>,
    /// The part of a negative total that is counted as zero, household by household.
    pub(crate) shortfall_kcal: Option<u128>,
}

impl LiveFoodView {
    const FAILED: Self = Self {
        failed: true,
        coverage_now_pm: None,
        need_kcal: None,
        held_kcal: None,
        inbound_kcal: None,
        expected_in_kcal: None,
        expected_out_kcal: None,
        net_expected_kcal: None,
        shortfall_kcal: None,
    };
}

/// The same amounts as they are added up: `held + net + inbound + shortfall` is the food by the leanest day, always.
#[derive(Clone, Copy, Default)]
struct LiveFood {
    burn: u128,
    need: u128,
    held: u128,
    inbound: u128,
    expected_in: u128,
    expected_out: u128,
    net: i128,
    shortfall: u128,
    /// Each household's figure, in millionths, times its burn.
    figures: u128,
}

impl LiveFood {
    /// One household's amounts, or `None` when a lookup fails.
    fn of_household(
        burn: u64,
        held: u128,
        ahead: &ck_economy::food_energy::FoodAhead,
    ) -> Option<Self> {
        let leanest = ahead.leanest(held)?;
        let net = i128::try_from(leanest.received)
            .ok()?
            .checked_sub(i128::try_from(leanest.paid).ok()?)?;
        let total = i128::try_from(held)
            .ok()?
            .checked_add(net)?
            .checked_add(i128::try_from(leanest.cargo).ok()?)?;
        let figure = if burn == 0 { 0 } else { leanest.figure(burn)? };
        Some(Self {
            burn: u128::from(burn),
            need: u128::from(burn).checked_mul(u128::from(leanest.days))?,
            held,
            inbound: leanest.cargo,
            expected_in: leanest.received,
            expected_out: leanest.paid,
            net,
            shortfall: total.min(0).unsigned_abs(),
            figures: figure.checked_mul(u128::from(burn))?,
        })
    }

    /// Adds a household to a place. Each household's food is already at least zero, so one's shortfall is never paid from another's
    /// store.
    fn checked_add(self, other: &Self) -> Option<Self> {
        Some(Self {
            burn: self.burn.checked_add(other.burn)?,
            need: self.need.checked_add(other.need)?,
            held: self.held.checked_add(other.held)?,
            inbound: self.inbound.checked_add(other.inbound)?,
            expected_in: self.expected_in.checked_add(other.expected_in)?,
            expected_out: self.expected_out.checked_add(other.expected_out)?,
            net: self.net.checked_add(other.net)?,
            shortfall: self.shortfall.checked_add(other.shortfall)?,
            figures: self.figures.checked_add(other.figures)?,
        })
    }

    fn view(&self) -> LiveFoodView {
        LiveFoodView {
            failed: false,
            coverage_now_pm: self
                .figures
                .checked_div(self.burn)
                .map(|figure| figure / 1000),
            need_kcal: Some(self.need),
            held_kcal: Some(self.held),
            inbound_kcal: Some(self.inbound),
            expected_in_kcal: Some(self.expected_in),
            expected_out_kcal: Some(self.expected_out),
            net_expected_kcal: Some(self.net),
            shortfall_kcal: Some(self.shortfall),
        }
    }
}

/// The hour a view is of, and what the state has saved of the campaign's noons and suppers.
#[derive(Clone, Copy)]
struct Moment {
    date: Date,
    last_supper: Option<u64>,
    first_noon_done: bool,
}

impl Moment {
    fn of(state: &EconomyState, date: Date) -> Self {
        Self {
            date,
            last_supper: state.last_supper(),
            first_noon_done: state.first_noon_done(),
        }
    }

    fn supper_at(self) -> Option<Date> {
        ck_sim::GameTime::from_hours(self.last_supper?).date().ok()
    }
}

/// Place-level food-for-the-year coverage breakdown and recent monthly balance for the tooltip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlaceFoodSummaryView {
    /// Any household's last supper was recorded.
    pub(crate) meal_recorded: bool,
    pub(crate) no_meal_reason: Option<&'static str>,
    /// Over every household that burns anything, as the live amounts are; 0 when they could not be counted.
    pub(crate) burn_kcal: u128,
    /// Over the households with a recorded supper, as `eaten_kcal` is.
    pub(crate) meal_burn_kcal: u128,
    pub(crate) eaten_kcal: u128,
    pub(crate) live: LiveFoodView,
    pub(crate) supper_at: Option<Date>,
    pub(crate) counted_at: Option<Date>,
    pub(crate) produced_kcal: u64,
    pub(crate) used_kcal: u64,
    pub(crate) lost_kcal: u64,
    pub(crate) month_closed: bool,
    pub(crate) month_date: Option<(u16, u8)>,
    pub(crate) previous_sustainability_pm: Option<u64>,
    pub(crate) previous_month: Option<(u16, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoodView {
    pub(crate) good: String,
    pub(crate) units: u64,
    pub(crate) unit: String,
    pub(crate) share_pm: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WageView {
    pub(crate) month: u8,
    pub(crate) year: Option<u16>,
    pub(crate) wage_milli: u64,
    pub(crate) paid: Option<u64>,
}

/// One herd: a species' head count against its maximum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HerdView {
    pub(crate) species: String,
    pub(crate) head: u64,
    pub(crate) maximum: u64,
    pub(crate) state: HerdStateView,
    /// The price of a healthy animal at the place, and that of one of these, in thousandths (CK-881).
    pub(crate) prices_milli: [u64; 2],
}

/// How a herd stands, and what that leaves of its products (CK-886).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HerdStateView {
    /// Whole points out of a thousand.
    pub(crate) condition: u32,
    /// The part of its need that the herd ate on its last day, in thousandths; none before its first day.
    pub(crate) fed_pm: Option<u16>,
    /// The part of it that came from common ground (CK-880).
    pub(crate) common_pm: u16,
    /// The part of it that came out of the stores (CK-887).
    pub(crate) stored_pm: u16,
    /// What each product still gives, in thousandths of a healthy herd's: milk, births, meat and tallow.
    pub(crate) gives_pm: [u64; 4],
    /// Heads that starved since the month began.
    pub(crate) starved: u32,
}

impl HerdStateView {
    fn of(condition: ck_economy::herd_condition::Condition) -> Self {
        use ck_economy::herd_condition::{Give, share_pm};
        Self {
            condition: condition.points / 1000,
            fed_pm: (condition.fed_on > 0).then_some(condition.fed_pm),
            common_pm: condition.common_pm,
            stored_pm: condition.stored_pm,
            gives_pm: [Give::Milk, Give::Births, Give::Meat, Give::Tallow]
                .map(|give| share_pm(condition.points, give)),
            starved: condition.starved,
        }
    }
}

/// One collapsed part and its restoration information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RuinView {
    pub(crate) form: String,
    pub(crate) units: u8,
    pub(crate) year: u16,
    pub(crate) month: u8,
    pub(crate) months_left: Option<u32>,
    pub(crate) salvage: Vec<(String, String)>,
}

/// One building, as the Buildings tab shows it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent building snapshot flags describe the UI state."
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuildingView {
    pub(crate) form: String,
    pub(crate) condition: u32,
    pub(crate) ruins_only: bool,
    pub(crate) ruins: Vec<RuinView>,
    pub(crate) stock: Vec<StockView>,
    pub(crate) made: Vec<(String, u64)>,
    pub(crate) kind: String,
    pub(crate) levels: u64,
    pub(crate) has_methods: bool,
    pub(crate) units: u64,
    pub(crate) free_units: u64,
    /// The levels of each method that has any, in method order.
    pub(crate) methods: Vec<(String, u64, u64)>,
    /// Paid positions held, and positions open.
    pub(crate) filled: u64,
    pub(crate) open: u64,
    pub(crate) jobs: Vec<(String, u64, u64)>,
    /// Committed monthly offers for held jobs, in thousandths of value.
    pub(crate) offers: Vec<(String, u64)>,
    pub(crate) abandoned: bool,
    pub(crate) paused: bool,
    pub(crate) herds: Vec<HerdView>,
    pub(crate) store_used_ml: u64,
    pub(crate) store_capacity_ml: u64,
    /// The grams of each feed that lie open in the store, whoever they belong to (CK-887).
    pub(crate) open_feed: Vec<(String, u64)>,
    pub(crate) storage_method: Option<String>,
    pub(crate) storage_owner_type: Option<String>,
    pub(crate) storage_receipt_limit_ml: Option<u64>,
    pub(crate) storage_owners: Vec<(u64, u64)>,
    /// The mean of the building's last twelve monthly wages in thousandths.
    pub(crate) wage: u64,
    /// Twelve calendar-month payday records, newest first.
    pub(crate) wages: Vec<WageView>,
    /// Occupants assigned to this building by the pure housing fill.
    pub(crate) housing_occupants: u64,
}

/// One place's economy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlaceView {
    pub(crate) id: String,
    pub(crate) temperature: Option<(i64, u8, i64)>,
    pub(crate) wind: Option<(i64, String)>,
    pub(crate) workers: u64,
    pub(crate) dependents: u64,
    /// Food for the year across household burns, in per-mille.
    pub(crate) sustainability_pm: Option<u128>,
    pub(crate) food_year: Vec<(u16, u8, u64)>,
    pub(crate) food_status_thresholds_pm: [u16; 9],
    pub(crate) food_summary: PlaceFoodSummaryView,
    /// The pops' stock and every building's store together.
    pub(crate) storage_used_ml: u64,
    pub(crate) storage_capacity_ml: u64,
    /// The pops' own part of the two totals above.
    pub(crate) pop_storage_used_ml: u64,
    pub(crate) pop_storage_capacity_ml: u64,
    pub(crate) prices: Vec<PriceView>,
    pub(crate) land: LandView,
    pub(crate) last_month: LastMonthView,
    /// Goods lost to overflow in the month completed by the last counter rollover.
    pub(crate) overflow_lost: u64,
    /// Projected annual crop, fish and milk food, in hundredths of a person-day,
    /// at full staffing and the building's current herd.
    pub(crate) projected_yield: u64,
    /// Whether the place has an economy at all: pops or buildings. A place of nobody has nothing for a map mode to show.
    pub(crate) has_economy: bool,
    pub(crate) footprint_m2: u64,
    pub(crate) prepared_m2: u64,
    pub(crate) max_buildable_m2: u64,
    pub(crate) development_pm: u32,
    pub(crate) farmland_quality_pm: u16,
    pub(crate) field_room: u64,
    /// Basic housing capacity and occupants, including overflow.
    pub(crate) basic_housing_capacity: u64,
    pub(crate) basic_housing_occupants: u64,
    /// Natural makeshift shelter capacity and occupants, including overflow.
    pub(crate) makeshift_housing_capacity: u64,
    pub(crate) makeshift_housing_occupants: u64,
    /// Whole-place crowding in per-mille.
    pub(crate) crowding_pm: u64,
    pub(crate) pops: Vec<PopView>,
    pub(crate) buildings: Vec<BuildingView>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LandView {
    pub(crate) usable: BTreeMap<String, u32>,
    pub(crate) land: BTreeMap<String, u32>,
    pub(crate) sea: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GoodCounterView {
    pub(crate) good: String,
    pub(crate) units: u64,
    pub(crate) value_milli: Option<u128>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastMonthView {
    pub(crate) closed: bool,
    pub(crate) produced: Vec<GoodCounterView>,
    pub(crate) used_by_pops: Vec<GoodCounterView>,
    pub(crate) lost: Vec<GoodCounterView>,
}

/// When a good reached a culture, and what set the date (CK-463). `year` is `None` for the prehistoric mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrivalView {
    pub(crate) year: Option<u16>,
    /// `start`, `start_by_data`, `introduced`, `adopted_by_use` or `adopted_by_event`.
    pub(crate) source: &'static str,
}

/// The last January comparison of a culture's use and want of one good (CK-463).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparisonView {
    pub(crate) use_ppm: u32,
    pub(crate) want_ppm: u32,
    pub(crate) year: u16,
    /// `rose`, `fell` or `unchanged`.
    pub(crate) outcome: &'static str,
}

/// One good of a culture's window (CK-463): its taste, its learning and its arrival.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CultureGoodView {
    pub(crate) good: String,
    /// Display categories from root to the good's category.
    pub(crate) category_path: Vec<String>,
    /// Each category of the path's place in the rules' category order, so the window keeps the tree's order.
    pub(crate) path_ranks: Vec<u32>,
    pub(crate) tags: Vec<String>,
    pub(crate) base: u64,
    /// Adopted: the culture knows the good.
    pub(crate) known: bool,
    pub(crate) factor_pm: u16,
    pub(crate) arrival: Option<ArrivalView>,
    /// This year's use, in thousandths of a unit.
    pub(crate) used_milli: u128,
    /// The target in units from the saved sample (the last checked target): `ceil(sample people * learn_pm / 1000)`.
    pub(crate) target_units: u64,
    pub(crate) comparison: Option<ComparisonView>,
    pub(crate) skipped_year: Option<u16>,
    /// The places where a pop of the culture currently has a trial target for the good.
    pub(crate) trial_places: Vec<String>,
}

/// One culture's window data (CK-463).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CultureView {
    pub(crate) id: String,
    pub(crate) superculture: String,
    pub(crate) language: String,
    /// People of the culture over every place.
    pub(crate) people: u64,
    /// Places with any pop of the culture.
    pub(crate) places: u64,
    /// The saved learning sample: its people, year and month (month 0 is the opening's).
    pub(crate) sample: (u64, u16, u8),
    pub(crate) floor_pm: u16,
    pub(crate) ceiling_pm: u16,
    pub(crate) goods: Vec<CultureGoodView>,
    pub(crate) status: Option<CultureStatusView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CultureStatusView {
    pub(crate) source: String,
    pub(crate) profile: ck_economy::status::Profile,
    pub(crate) wanted: Vec<(String, u16)>,
}

/// Every place's view, in scenario-file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EconomyView {
    pub(crate) places: Vec<PlaceView>,
    /// Every culture's window data, in the registry's order (CK-463).
    pub(crate) cultures: Vec<CultureView>,
    /// The live characters at this revision (CK-375): they are built with the places, so they share its revision.
    pub(crate) characters: super::character_view::CharacterView,
}

impl EconomyView {
    /// The view of the place called `id`.
    pub(crate) fn place(&self, id: &str) -> Option<&PlaceView> {
        self.places.iter().find(|place| place.id == id)
    }

    /// The stockpile map mode's value of each place, in scenario order: stored volume against capacity in thousandths, or
    /// [`ck_map::MODE_UNCOLOURED`] for a place with no capacity (design §3.22).
    pub(crate) fn stockpile_values(&self) -> Vec<u16> {
        self.places
            .iter()
            .map(|place| ck_map::stockpile_value(place.storage_used_ml, place.storage_capacity_ml))
            .collect()
    }

    /// The yield map mode's value of each place, in scenario order: the projected annual yield relative to the other places, red at
    /// the least and green at the most (design §3.22). A place with no economy is [`ck_map::MODE_UNCOLOURED`] and sets neither end.
    pub(crate) fn yield_values(&self) -> Vec<u16> {
        let yields: Vec<Option<u64>> = self
            .places
            .iter()
            .map(|place| place.has_economy.then_some(place.projected_yield))
            .collect();
        ck_map::yield_values(&yields)
    }

    /// Anchors unclosed opening-month buckets to the scenario's opening month (including on
    /// Day 1 pre-noon reloads before the first rollover) and marks pop monthly food buckets
    /// that still include the campaign's opening seeded slice.
    pub(crate) fn mark_seeded_opening_month(&mut self, origin: (u16, u8)) {
        for place in &mut self.places {
            if !place.food_summary.month_closed {
                place.food_summary.month_date = Some(origin);
            }
            for pop in &mut place.pops {
                if !pop.food_energy.month_closed {
                    pop.food_energy.month_date = Some(origin);
                    pop.food_energy.month_includes_seed = true;
                } else if pop.food_energy.month_date == Some(origin) {
                    pop.food_energy.month_includes_seed = true;
                }
            }
        }
    }

    /// Attaches the previous closed month's food-for-the-year per-mille values for month-over-month bar deltas.
    pub(crate) fn apply_previous_food_year(&mut self, prev: &super::history::FoodYearSnapshot) {
        for place in &mut self.places {
            if let Some(&pm) = prev.places.get(&place.id) {
                place.food_summary.previous_sustainability_pm = Some(pm);
                place.food_summary.previous_month = Some((prev.year, prev.month));
            }
            for pop in &mut place.pops {
                if let Some(&pm) = prev.pops.get(&pop.id) {
                    pop.food_energy.previous_sustainability_pm = Some(pm);
                    pop.food_energy.previous_month = Some((prev.year, prev.month));
                }
            }
        }
    }
}

/// The view of `state` for the scenario's `place_ids`, in that order. A place the state has no row for (a scenario with no
/// economy data, or one the data leaves out) is a place of nobody, with nothing in it. `rules` is `None` for a scenario with
/// no economy data, which has no rows either.
#[cfg(test)]
pub(crate) fn build(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    date: Date,
) -> EconomyView {
    build_with_land(rules, state, place_ids, &BTreeMap::new(), date)
}

#[cfg(test)]
pub(crate) fn build_with_land(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    land_by_place: &BTreeMap<String, LandCounts>,
    date: Date,
) -> EconomyView {
    build_with_census(rules, state, place_ids, land_by_place, date, None)
}

pub(crate) fn build_with_census(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    land_by_place: &BTreeMap<String, LandCounts>,
    date: Date,
    census: Option<&BTreeMap<String, Vec<ck_economy::population::Population>>>,
) -> EconomyView {
    let context = ContractContext::new(state);
    let moment = Moment::of(state, date);
    let category_paths: Vec<Vec<String>> = rules
        .map(|rules| {
            rules
                .goods
                .iter()
                .map(|good| category_path(rules, good))
                .collect()
        })
        .unwrap_or_default();
    let places = {
        // Keep the first state row for a duplicate ID, just as the old search did.
        let mut by_id = BTreeMap::new();
        for row in &state.places {
            by_id.entry(row.id.as_str()).or_insert(row);
        }
        place_ids
            .par_iter()
            .map(|id| {
                let row = by_id.get(id.as_str()).copied();
                match (rules, row) {
                    (Some(rules), Some(row)) => place_view_with_paths(
                        rules,
                        row,
                        (
                            row,
                            ck_economy::contracts::PlaceEstateLocks::snapshot(
                                row,
                                &state.contracts,
                            )
                            .as_ref(),
                        ),
                        &context,
                        land_by_place.get(id),
                        moment,
                        census.and_then(|all| all.get(id)).map(Vec::as_slice),
                        Some(&category_paths),
                    ),
                    _ => PlaceView {
                        id: id.clone(),
                        ..PlaceView::default()
                    },
                }
            })
            .collect()
    };
    EconomyView {
        places,
        cultures: rules.map_or_else(Vec::new, |rules| {
            culture_views_with_paths(rules, state, &category_paths)
        }),
        characters: super::character_view::CharacterView::default(),
    }
}

/// The display categories of `good` from the root to its own category.
fn category_path(rules: &Rules, good: &ck_economy::Good) -> Vec<String> {
    let mut path = Vec::new();
    let mut next = Some(good.category.as_str());
    while let Some(id) = next {
        path.push(id.to_owned());
        next = rules
            .categories
            .iter()
            .find(|category| category.id == id)
            .and_then(|category| category.parent.as_deref());
    }
    path.reverse();
    path
}

#[cfg(test)]
fn culture_views(rules: &Rules, state: &EconomyState) -> Vec<CultureView> {
    let category_paths: Vec<Vec<String>> = rules
        .goods
        .iter()
        .map(|good| category_path(rules, good))
        .collect();
    culture_views_with_paths(rules, state, &category_paths)
}

/// Every culture's window data (CK-463): from the saved goods table, the saved sample and the day's trial targets.
#[expect(
    clippy::too_many_lines,
    reason = "Each culture's goods and inherited status are assembled in one view."
)]
fn culture_views_with_paths(
    rules: &Rules,
    state: &EconomyState,
    category_paths: &[Vec<String>],
) -> Vec<CultureView> {
    use ck_economy::culture_goods::{ArrivalSource, ArrivalTime, Outcome};
    if state.culture_goods.is_empty() {
        return Vec::new();
    }
    let trials = ck_economy::culture_trial_places(rules, state).unwrap_or_default();
    let category_ranks: Vec<Vec<u32>> = category_paths
        .iter()
        .map(|path| {
            path.iter()
                .map(|id| {
                    rules
                        .categories
                        .iter()
                        .position(|category| category.id == *id)
                        .and_then(|rank| u32::try_from(rank).ok())
                        .unwrap_or(u32::MAX)
                })
                .collect()
        })
        .collect();
    let mut people = BTreeMap::<&str, u64>::new();
    let mut places = BTreeMap::<&str, u64>::new();
    for place in &state.places {
        let mut here = std::collections::BTreeSet::new();
        for pop in &place.pops {
            *people.entry(pop.culture.as_str()).or_default() += size_of(pop);
            here.insert(pop.culture.as_str());
        }
        for culture in here {
            *places.entry(culture).or_default() += 1;
        }
    }
    rules
        .peoples
        .cultures
        .iter()
        .filter_map(|culture| {
            let entries = state.culture_goods.get(&culture.id)?;
            let sample = state
                .culture_samples
                .get(&culture.id)
                .copied()
                .unwrap_or_default();
            let goods = rules
                .goods
                .iter()
                .zip(entries)
                .enumerate()
                .map(|(index, (good, entry))| CultureGoodView {
                    good: good.id.clone(),
                    category_path: category_paths
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| category_path(rules, good)),
                    path_ranks: category_ranks.get(index).cloned().unwrap_or_default(),
                    tags: good.tags.clone(),
                    base: good.base_price,
                    known: entry.known,
                    factor_pm: entry.factor_pm,
                    arrival: entry.arrival.map(|arrival| ArrivalView {
                        year: match arrival.time {
                            ArrivalTime::Prehistoric => None,
                            ArrivalTime::Year(year) => Some(year),
                        },
                        source: match arrival.source {
                            ArrivalSource::Start => "start",
                            ArrivalSource::StartByData => "start_by_data",
                            ArrivalSource::Introduced => "introduced",
                            ArrivalSource::AdoptedByUse => "adopted_by_use",
                            ArrivalSource::AdoptedByEvent => "adopted_by_event",
                        },
                    }),
                    used_milli: entry.used_year,
                    target_units: u64::try_from(
                        (u128::from(sample.people) * u128::from(good.learn_pm)).div_ceil(1000),
                    )
                    .unwrap_or(u64::MAX),
                    comparison: entry.comparison.map(|comparison| ComparisonView {
                        use_ppm: comparison.use_ppm,
                        want_ppm: comparison.want_ppm,
                        year: comparison.year,
                        outcome: match comparison.outcome {
                            Outcome::Rose => "rose",
                            Outcome::Fell => "fell",
                            Outcome::Unchanged => "unchanged",
                        },
                    }),
                    skipped_year: entry.skipped_year,
                    trial_places: trials
                        .get(&(culture.id.clone(), index))
                        .cloned()
                        .unwrap_or_default(),
                })
                .collect();
            Some(CultureView {
                id: culture.id.clone(),
                superculture: culture.superculture.clone(),
                language: culture.language.clone(),
                people: people.get(culture.id.as_str()).copied().unwrap_or(0),
                places: places.get(culture.id.as_str()).copied().unwrap_or(0),
                sample: (sample.people, sample.year, sample.month),
                floor_pm: rules.goods_foundation.floor_pm,
                ceiling_pm: rules.goods_foundation.ceiling_pm,
                goods,
                status: [&culture.id, &culture.subgroup, &culture.superculture]
                    .into_iter()
                    .find_map(|source| {
                        rules
                            .status_profile
                            .get(source)
                            .map(|profile| CultureStatusView {
                                source: source.clone(),
                                profile: profile.clone(),
                                wanted: rules
                                    .pop_types
                                    .iter()
                                    .filter_map(|kind| {
                                        ck_economy::status::resolve(
                                            &rules.status_profile,
                                            &rules.status_wanted,
                                            &culture.superculture,
                                            &culture.subgroup,
                                            &culture.id,
                                            &kind.id,
                                        )
                                        .map(|(_, wanted)| (kind.id.clone(), wanted))
                                    })
                                    .collect(),
                            })
                    }),
            })
        })
        .collect()
}

fn size_of(pop: &PopState) -> u64 {
    pop.workers.saturating_add(pop.dependents)
}

fn volume_ml(rules: &Rules, stock: &[u64]) -> u64 {
    rules
        .goods
        .iter()
        .zip(stock)
        .fold(0_u64, |sum, (good, units)| {
            sum.saturating_add(units.saturating_mul(if good.stacked_outside {
                0
            } else {
                good.volume_ml
            }))
        })
}

/// The grams of each feed that lie open in a building, in the order of the goods.
fn open_feed(rules: &Rules, building: &BuildingState) -> Vec<(String, u64)> {
    let mut sums = BTreeMap::<u32, u64>::new();
    for (good, grams) in building
        .recipe_state
        .open_feed
        .values()
        .flat_map(ck_economy::stored_feed::OpenFeed::grams)
    {
        *sums.entry(good).or_default() += grams;
    }
    sums.into_iter()
        .filter(|&(_, grams)| grams > 0)
        .filter_map(|(good, grams)| Some((rules.goods.get(good as usize)?.id.clone(), grams)))
        .collect()
}

fn stock_view(rules: &Rules, stock: &[u64]) -> Vec<StockView> {
    rules
        .goods
        .iter()
        .zip(stock)
        .filter(|(_, amount)| **amount > 0)
        .map(|(good, amount)| StockView {
            good: good.id.clone(),
            amount: *amount,
            charged_ml: if good.stacked_outside {
                0
            } else {
                amount.saturating_mul(good.volume_ml)
            },
            outside: good.stacked_outside,
        })
        .collect()
}

struct ContractContext<'a> {
    pop_places: BTreeMap<u64, (&'a str, &'a str)>,
    estates: BTreeMap<u64, &'a str>,
    pop_people: BTreeMap<u64, u64>,
    by_party: BTreeMap<u64, Vec<&'a ck_economy::contracts::Contract>>,
    contracts: &'a ck_economy::contracts::ContractBook,
}

impl<'a> ContractContext<'a> {
    fn new(state: &'a EconomyState) -> Self {
        let mut pop_places = BTreeMap::new();
        let mut pop_people = BTreeMap::new();
        for place in &state.places {
            for pop in &place.pops {
                pop_places.insert(pop.id, (pop.kind.as_str(), place.id.as_str()));
                pop_people.insert(pop.id, pop.workers.saturating_add(pop.dependents));
            }
        }
        let estates = state
            .contracts
            .estates
            .iter()
            .map(|(&id, hold)| (id, hold.place.as_str()))
            .collect();
        let mut by_party: BTreeMap<u64, Vec<&'a ck_economy::contracts::Contract>> = BTreeMap::new();
        for contract in state.contracts.records.values() {
            by_party
                .entry(contract.parties[0])
                .or_default()
                .push(contract);
            if contract.parties[1] != contract.parties[0] {
                by_party
                    .entry(contract.parties[1])
                    .or_default()
                    .push(contract);
            }
        }
        Self {
            pop_places,
            estates,
            pop_people,
            by_party,
            contracts: &state.contracts,
        }
    }

    fn party_location(&self, pop_id: u64) -> (&'a str, &'a str) {
        self.pop_places.get(&pop_id).copied().unwrap_or_else(|| {
            self.estates
                .get(&pop_id)
                .map_or(("", ""), |&place| ("estate", place))
        })
    }
}

fn security_view(pop: &PopState, context: &ContractContext<'_>) -> Option<SecurityView> {
    use ck_economy::security::{DEFAULT_PM, ModifierSource};
    let sample = pop.consumption.security.as_ref()?;
    let modifiers = sample
        .modifiers
        .iter()
        .map(|entry| match &entry.source {
            ModifierSource::Protection {
                contract,
                kind,
                protector,
            } => {
                let (protector_kind, protector_place) = context.party_location(*protector);
                SecurityModifierView {
                    source: "protection",
                    amount_pm: entry.amount_pm,
                    contract_number: Some(*contract),
                    contract_kind: Some(kind.clone()),
                    protector_kind: (!protector_kind.is_empty()).then(|| protector_kind.to_owned()),
                    protector_place: (!protector_place.is_empty())
                        .then(|| protector_place.to_owned()),
                    protector_status_pm: None,
                }
            }
            ModifierSource::ProtectorStrength {
                contract,
                protector,
                status_pm,
            } => {
                let (protector_kind, protector_place) = context.party_location(*protector);
                SecurityModifierView {
                    source: "protector_strength",
                    amount_pm: entry.amount_pm,
                    contract_number: Some(*contract),
                    contract_kind: None,
                    protector_kind: (!protector_kind.is_empty()).then(|| protector_kind.to_owned()),
                    protector_place: (!protector_place.is_empty())
                        .then(|| protector_place.to_owned()),
                    protector_status_pm: Some(*status_pm),
                }
            }
            ModifierSource::HomeStrength => SecurityModifierView {
                source: "home_strength",
                amount_pm: entry.amount_pm,
                contract_number: None,
                contract_kind: None,
                protector_kind: None,
                protector_place: None,
                protector_status_pm: None,
            },
            ModifierSource::Retinue => SecurityModifierView {
                source: "retinue",
                amount_pm: entry.amount_pm,
                contract_number: None,
                contract_kind: None,
                protector_kind: None,
                protector_place: None,
                protector_status_pm: None,
            },
            ModifierSource::Violence => SecurityModifierView {
                source: "violence",
                amount_pm: entry.amount_pm,
                contract_number: None,
                contract_kind: None,
                protector_kind: None,
                protector_place: None,
                protector_status_pm: None,
            },
        })
        .collect();
    Some(SecurityView {
        value_pm: sample.security_pm,
        wanted_pm: sample.wanted_pm,
        base_pm: DEFAULT_PM,
        modifiers,
    })
}

fn credit_view(rules: &Rules, pop: &PopState, context: &ContractContext<'_>) -> CreditView {
    let value_pm = context
        .contracts
        .credit
        .get(&pop.id)
        .map_or(0, |credit| credit.value());
    let minimums = ck_economy::clientship::seekable_credit_kinds(rules, &pop.kind, &pop.culture)
        .into_iter()
        .map(|kind| CreditMinimumView {
            kind: kind.id.clone(),
            minimum_pm: u16::try_from(kind.minimum_credit_pm).unwrap_or(u16::MAX),
        })
        .collect();
    CreditView { value_pm, minimums }
}

fn resource_amount_view(
    rules: &Rules,
    resource: ck_economy::contracts::Resource,
    millionths: u128,
    rounded: bool,
) -> Option<ContractResourceAmountView> {
    use ck_economy::contracts::Resource;
    match resource {
        Resource::Good(index) => {
            let good = rules.goods.get(usize::try_from(index).ok()?)?;
            Some(ContractResourceAmountView {
                resource_kind: "good",
                id: good.id.clone(),
                unit: good.unit.clone(),
                millionths,
                rounded,
            })
        }
        Resource::Herd(index) => {
            let species = rules.herd_species.get(usize::try_from(index).ok()?)?;
            Some(ContractResourceAmountView {
                resource_kind: "herd",
                id: species.animal.clone(),
                unit: species.animal.clone(),
                millionths,
                rounded,
            })
        }
    }
}

fn party_view(
    kind_def: &ck_economy::contracts::ContractKind,
    contract: &ck_economy::contracts::Contract,
    side_idx: usize,
    is_debt: bool,
    context: &ContractContext<'_>,
) -> ContractPartyView {
    use ck_economy::contracts::ForcedEnd;
    let pop_id = contract.parties[side_idx];
    let (pop_kind, place) = context.party_location(pop_id);
    let credit_pm = context
        .contracts
        .credit
        .get(&pop_id)
        .map_or(0, |credit| credit.value());
    let protection_pm = kind_def
        .protected_side_index()
        .and_then(|(protected_idx, amount)| (protected_idx == side_idx).then_some(amount));
    let forced_end = if is_debt {
        None
    } else {
        let mut triggers = Vec::new();
        if kind_def.range_m.is_some() {
            triggers.push("range");
        }
        if kind_def
            .active_limits
            .contains_key(&kind_def.sides[side_idx])
        {
            triggers.push("active_limit");
        }
        if kind_def.breakable_sides[side_idx] {
            triggers.push("breakable");
        }
        (!triggers.is_empty()).then(|| ContractConsequenceView {
            kind: match kind_def.forced_end[side_idx] {
                ForcedEnd::Forfeit => "forfeit",
                ForcedEnd::CloseOut => "close_out",
            },
            triggers,
            active_limit_group: kind_def
                .active_limits
                .contains_key(&kind_def.sides[side_idx])
                .then(|| {
                    kind_def
                        .active_limit_group(&kind_def.sides[side_idx])
                        .to_owned()
                }),
        })
    };
    ContractPartyView {
        pop_id,
        side: kind_def.sides[side_idx].clone(),
        pop_kind: pop_kind.to_owned(),
        place: place.to_owned(),
        credit_pm,
        protection_pm,
        forced_end,
    }
}

fn direction_amounts(
    rules: &Rules,
    items: &ck_economy::contracts::OrderedBundle<u64>,
) -> Vec<ContractResourceAmountView> {
    items
        .iter()
        .filter_map(|item| {
            resource_amount_view(
                rules,
                item.resource,
                u128::from(item.value) * 1_000_000,
                false,
            )
        })
        .collect()
}

fn direction_view(
    rules: &Rules,
    direction: &ck_economy::contracts::Direction,
) -> ContractDirectionView {
    let term = direction
        .term
        .iter()
        .filter_map(|item| {
            resource_amount_view(rules, item.resource, item.value.base_millionths, false)
        })
        .collect();
    let arrears = direction
        .term
        .iter()
        .filter(|item| item.value.arrears > 0)
        .filter_map(|item| {
            resource_amount_view(
                rules,
                item.resource,
                u128::from(item.value.arrears) * 1_000_000,
                false,
            )
        })
        .collect();
    let principal = direction
        .principal
        .iter()
        .filter_map(|item| {
            resource_amount_view(
                rules,
                item.resource,
                item.value.millionths,
                item.value.rounded,
            )
        })
        .collect();
    ContractDirectionView {
        payer: direction.payer,
        given_value_billionths: direction.given_value,
        initial: direction_amounts(rules, &direction.initial),
        final_payment: direction_amounts(rules, &direction.final_payment),
        term,
        arrears,
        principal,
        rate_pm: direction.rate_pm,
        term_due_once: direction.term_due_once,
    }
}

fn one_pop_contract_view(
    rules: &Rules,
    pop: &PopState,
    contract: &ck_economy::contracts::Contract,
    context: &ContractContext<'_>,
    date: Date,
) -> Option<PopContractView> {
    use ck_economy::contracts::Period;
    let pop_side = contract.parties.iter().position(|&id| id == pop.id)?;
    let kind_def = rules
        .contract_kinds
        .iter()
        .find(|entry| entry.id == contract.kind)?;
    let debt = context
        .contracts
        .keeper_debts
        .get(&contract.number)
        .map(|entry| KeeperDebtView {
            principal_milli: entry.principal_milli,
            given_value_billionths: entry.given_value,
        });
    let is_debt = debt.is_some();
    let made = ck_sim::GameTime::from_hours(contract.start)
        .date()
        .unwrap_or(date);
    let duration_periods = if is_debt {
        None
    } else {
        contract.schedule.duration()
    };
    let end = if is_debt {
        None
    } else {
        contract.schedule.end_date(made)
    };
    let open_ended = is_debt || duration_periods.is_none();
    let elapsed_periods = if is_debt {
        0
    } else {
        contract.schedule.elapsed_periods(made, date)
    };
    let (period_kind, period_days) = match contract.schedule.period() {
        Period::Monthly => ("monthly", None),
        Period::Days(days) => ("days", Some(days)),
    };
    let directions: Vec<ContractDirectionView> = contract
        .directions
        .iter()
        .map(|direction| direction_view(rules, direction))
        .collect();
    let in_arrears = directions
        .iter()
        .any(|direction| !direction.arrears.is_empty());
    let winter_hospitality = kind_def.has_effect("winter_hospitality");
    let harvest_labour = kind_def.has_effect("harvest_labour");
    let seeking_idx = 1 - usize::from(kind_def.offering_side).min(1);
    let client_people = context
        .pop_people
        .get(&contract.parties[seeking_idx])
        .copied()
        .unwrap_or(0);
    Some(PopContractView {
        fief_end: FiefEndView::of(kind_def),
        number: contract.number,
        kind: contract.kind.clone(),
        icon: kind_def.icon_name().to_owned(),
        culture: kind_def.culture.clone(),
        pop_side: u8::try_from(pop_side).ok()?,
        parties: [
            party_view(kind_def, contract, 0, is_debt, context),
            party_view(kind_def, contract, 1, is_debt, context),
        ],
        made,
        end,
        period_kind,
        period_days,
        duration_periods,
        elapsed_periods,
        periods_paid: contract.schedule.periods_paid(),
        open_ended,
        in_arrears,
        winter_hospitality_days: winter_hospitality.then_some(10),
        harvest_labour_days: harvest_labour.then(|| client_people.div_ceil(10)),
        debt,
        directions,
    })
}

fn pop_contracts_view(
    rules: &Rules,
    pop: &PopState,
    context: &ContractContext<'_>,
    date: Date,
) -> Vec<PopContractView> {
    context
        .by_party
        .get(&pop.id)
        .into_iter()
        .flatten()
        .filter_map(|&contract| one_pop_contract_view(rules, pop, contract, context, date))
        .collect()
}

fn pop_status_view(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    pop: &PopState,
) -> Option<StatusView> {
    pop.consumption.status.as_ref().map(|sample| StatusView {
        sample: sample.clone(),
        cost: u64::from(rules.status_pts)
            * u64::from(sample.wanted_pm.saturating_sub(sample.status_pm))
            / 1000,
        room: place
            .last_market_orders
            .as_ref()
            .and_then(|read| read.status_room.get(index).copied()),
        unmet: place
            .last_market_orders
            .as_ref()
            .and_then(|read| read.status_unmet.get(index).copied()),
        orders: place.last_market_orders.as_ref().map(|read| {
            read.status_rows
                .iter()
                .filter(|row| row.pop == index)
                .filter_map(|row| {
                    Some((
                        rules.herd_species.get(row.species)?.animal.clone(),
                        place.buildings.get(row.building)?.kind.clone(),
                        row.heads,
                    ))
                })
                .collect()
        }),
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "Hoisted per-place building job pools are passed alongside the existing snapshot inputs."
)]
fn pop_view(
    rules: &Rules,
    place: &PlaceState,
    food: (
        &PlaceState,
        Option<&ck_economy::food_energy::PlaceFoodContext>,
    ),
    index: usize,
    snapshot: (&ContractContext<'_>, Moment),
    housing: Option<&ck_economy::PopHousing>,
    named: Option<&ck_economy::population::Population>,
    building_jobs: &[(&BuildingState, Vec<String>)],
) -> (PopView, Option<LiveFood>) {
    let (food_supply, food_ctx) = food;
    let (context, moment) = snapshot;
    let pop = &place.pops[index];
    let employed = place
        .buildings
        .iter()
        .filter_map(|building| building.employment.get(index))
        .fold(0_u64, |sum, employment| {
            sum.saturating_add(employment.workers)
        });
    let mut jobs = Vec::new();
    for (building, pool_job_ids) in building_jobs {
        let Some(entry) = building.employment.get(index) else {
            continue;
        };
        if entry.jobs.is_empty() {
            continue;
        }
        for job_id in pool_job_ids {
            let count = entry.jobs.get(job_id).copied().unwrap_or(0);
            if count > 0 {
                jobs.push((building.kind.clone(), job_id.clone(), count));
            }
        }
    }
    let workforce = named
        .and_then(|named| ck_economy::place_ageing::home_workforce(rules, place, index, named));
    let (characters, away) = named
        .filter(|_| workforce.is_some())
        .map_or((0, 0), |named| (named.workers(), place.trade.held(index)));
    let demography = demographic_view(rules, place, index, workforce);
    let (employed, unemployed) = if named.is_some() {
        (
            demography
                .employed
                .men
                .saturating_add(demography.employed.women),
            demography.free.men.saturating_add(demography.free.women),
        )
    } else {
        (employed, pop.workers.saturating_sub(employed))
    };
    let (food_energy, live_food) = food_energy_view(
        rules,
        food_supply,
        food_ctx,
        index,
        moment,
        place.counters.closed,
    );
    (
        PopView {
            id: pop.id,
            status: pop_status_view(rules, place, index, pop),
            security: security_view(pop, context),
            credit: credit_view(rules, pop, context),
            contracts: pop_contracts_view(rules, pop, context, moment.date),
            demography,
            stock: stock_view(rules, &pop.stock),
            room_ml: size_of(pop).saturating_mul(POP_STORE_ML_PER_PERSON),
            kind: pop.kind.clone(),
            culture: pop.culture.clone(),
            religion: pop.religion.clone(),
            workers: pop.workers,
            dependents: pop.dependents,
            employed,
            jobs,
            unemployed,
            characters,
            away,
            food_energy,
            food: food_view(rules, pop),
            necessities: u64::from(pop.consumption.necessities_pm),
            niceties: u64::from(pop.consumption.niceties_pm),
            luxuries: u64::from(pop.consumption.luxuries_pm),
            satisfaction: i64::from(pop.consumption.satisfaction),
            equilibrium: ck_economy::satisfaction_equilibrium(rules, pop)
                .unwrap_or_else(|| i64::from(pop.consumption.satisfaction)),
            births: pop.counters.last.births,
            deaths: pop.counters.last.deaths,
            basic_housing: housing.map_or(0, |housing| housing.basic),
            makeshift_housing: housing.map_or(0, |housing| housing.makeshift),
            crowding_pm: housing.and_then(|housing| housing.crowding_pm),
        },
        live_food,
    )
}

fn month_date_for(closed: bool, date: Date) -> Option<(u16, u8)> {
    if closed {
        super::history_view::horizon_at(date)
    } else {
        Some((date.year, date.month))
    }
}

fn kcal_sum(rules: &Rules, units: &[u64]) -> u64 {
    let total = rules
        .goods
        .iter()
        .enumerate()
        .fold(0_u128, |sum, (index, good)| {
            let count = units.get(index).copied().unwrap_or_default();
            sum.saturating_add(u128::from(count).saturating_mul(u128::from(good.kcal)))
        });
    u64::try_from(total).unwrap_or(u64::MAX)
}

#[expect(
    clippy::too_many_lines,
    reason = "A household's food view is one snapshot: the last supper, the food counted now and the month's flow."
)]
fn food_energy_view(
    rules: &Rules,
    place: &PlaceState,
    food_ctx: Option<&ck_economy::food_energy::PlaceFoodContext>,
    index: usize,
    moment: Moment,
    month_closed: bool,
) -> (FoodEnergyView, Option<LiveFood>) {
    use ck_economy::MealRecord;
    use ck_economy::population::{Sex, Stage};
    use num_bigint::BigInt;
    let pop = &place.pops[index];
    let c = &pop.consumption;
    let date = moment.date;
    let whole = |value: &ck_sim::exact_ratio::ExactRatio| {
        u64::try_from(value.to_integer()).unwrap_or(u64::MAX)
    };
    // What the household needs: the last supper's burn, or without one today's, which can fail to be worked out.
    let need = if c.last_food_burn > 0 {
        Some(c.last_food_burn)
    } else {
        ck_economy::food_energy::household_burn(rules, place, index).map(|burn| burn.total)
    };
    let record = MealRecord::classify(moment.last_supper, c.last_food_burn, || need);
    let meal_recorded = record == MealRecord::Recorded;
    let burn_kcal = need.unwrap_or(0);
    // A meal is no evidence of a noon: a pop formed after noon eats before any noon has measured its needs (CK-642).
    let needs_recorded = c
        .necessity_parts_pm
        .iter()
        .chain(&c.nicety_parts_pm)
        .any(|part| *part > 0);
    let live_food = need.and_then(|burn| {
        LiveFood::of_household(
            burn,
            food_ctx?.held_kcal(rules, place, index)?,
            &ck_economy::food_energy::FoodAhead::of(rules, place, index)?,
        )
    });
    let live = live_food.map_or(LiveFoodView::FAILED, |food| food.view());
    let daily_eaten = if meal_recorded {
        c.last_food_eaten
    } else {
        burn_kcal
    };
    let year = live_food
        .and_then(|food| {
            food_ctx?.year_projection_from(
                rules,
                place,
                index,
                date,
                (burn_kcal, daily_eaten),
                food.held,
            )
        })
        .unwrap_or_default()
        .into_iter()
        .map(|(year, month, score)| (year, month, u64::try_from(score / 1000).unwrap_or(0)))
        .collect();
    let (last_month_in_kcal, last_month_out_kcal) = if month_closed {
        (
            c.food_history.last_completed_month_kcal(),
            c.food_out_history.last_completed_month_kcal(),
        )
    } else {
        (
            c.food_history.current_month_kcal(),
            c.food_out_history.current_month_kcal(),
        )
    };
    let cold_pm = pop.cold_state.icon_completed.as_ref().and_then(|pair| {
        (pair[1] != ck_sim::exact_ratio::ExactRatio::ZERO)
            .then(|| whole(&(&pair[0] * BigInt::from(1000) / &pair[1])))
    });
    let adult_weight_pm = [Stage::Adult, Stage::Disabled]
        .into_iter()
        .any(|s| {
            [Sex::Man, Sex::Woman]
                .into_iter()
                .any(|x| pop.cells.cell_count(x, s) > 0)
        })
        .then(|| u64::try_from(cell_weight_millionths(rules, pop) / 1000).unwrap_or(0));
    (
        FoodEnergyView {
            sustainability_pm: if meal_recorded {
                c.sustainability.map(|value| value / 1000)
            } else {
                live.coverage_now_pm
            },
            meal_recorded,
            no_meal_reason: match record {
                MealRecord::Recorded => None,
                MealRecord::Opening => Some("opening"),
                MealRecord::NobodyHome => Some("nobody_home"),
                MealRecord::NotRecorded => Some("not_recorded"),
            },
            needs_recorded,
            no_needs_reason: if needs_recorded {
                None
            } else if moment.first_noon_done {
                Some("not_recorded")
            } else {
                Some("opening")
            },
            eaten_kcal: c.last_food_eaten,
            burn_kcal,
            meal_burn_kcal: c.last_food_burn,
            live,
            supper_at: if meal_recorded {
                moment.supper_at()
            } else {
                None
            },
            counted_at: Some(date),
            last_month_in_kcal,
            last_month_out_kcal,
            month_closed,
            month_includes_seed: !month_closed,
            month_date: month_date_for(month_closed, date),
            previous_sustainability_pm: None,
            previous_month: None,
            protein_pm: c.protein_pm,
            nutrients_pm: std::array::from_fn(|i| {
                u16::try_from(c.nutrients.millionths(i) / 1000).unwrap_or(1000)
            }),
            necessity_parts_pm: c.necessity_parts_pm,
            necessity_weights_pm: rules.food_energy.necessities_weights_pm,
            nicety_parts_pm: c.nicety_parts_pm,
            status_thresholds_pm: rules.food_energy.status_thresholds_pm,
            nutrient_thresholds_pm: [
                rules.food_energy.scurvy_status_pm[2],
                rules.food_energy.vulnerability_threshold_pm[0],
                rules.food_energy.anaemia_threshold_pm,
                rules.food_energy.iodine_threshold_pm,
                rules.food_energy.rickets_threshold_pm,
            ],
            cold_pm,
            adult_weight_pm,
            year,
        },
        live_food,
    )
}

/// The households' twelve-month projections, weighted by what each burns.
fn place_food_year(pops: &[PopView]) -> Vec<(u16, u8, u64)> {
    let mut food_year = Vec::new();
    for index in 0..12 {
        let mut weighted = 0_u128;
        let mut total = 0_u128;
        let mut date = None;
        for pop in pops {
            if let Some(&(year, month, score)) = pop.food_energy.year.get(index) {
                let weight = u128::from(pop.food_energy.burn_kcal);
                weighted = weighted.saturating_add(u128::from(score).saturating_mul(weight));
                total = total.saturating_add(weight);
                date = Some((year, month));
            }
        }
        if let (Some((year, month)), true) = (date, total > 0) {
            food_year.push((
                year,
                month,
                u64::try_from(weighted / total).unwrap_or(u64::MAX),
            ));
        }
    }
    food_year
}

/// A place's food figures (CK-641): the headline as the month record scores it, over the households with a recorded supper, and
/// the live amounts, each household's own and never below zero, added up.
fn place_food(
    rules: &Rules,
    place: &PlaceState,
    pops: &[PopView],
    live_foods: &[Option<LiveFood>],
    moment: Moment,
) -> (Option<u128>, Vec<(u16, u8, u64)>, PlaceFoodSummaryView) {
    let live_food = live_foods
        .iter()
        .try_fold(LiveFood::default(), |sum, food| match food {
            Some(food) if food.burn == 0 => Some(sum),
            food => sum.checked_add(food.as_ref()?),
        });
    let live = live_food.map_or(LiveFoodView::FAILED, |food| food.view());
    let recorded = || pops.iter().filter(|pop| pop.food_energy.meal_recorded);
    let meal_recorded = recorded().next().is_some();
    let sustainability_pm = if meal_recorded {
        // Per-mille of the burn-weighted sustainability, rounded down, from millionths.
        let (available, burn) = place
            .pops
            .iter()
            .filter_map(|pop| {
                let burn = u128::from(pop.consumption.last_food_burn);
                Some((pop.consumption.sustainability?.saturating_mul(burn), burn))
            })
            .fold((0_u128, 0_u128), |(a, b), (x, y)| {
                (a.saturating_add(x), b + y)
            });
        (burn > 0).then(|| available / (burn * 1000))
    } else {
        live.coverage_now_pm
    };
    let has_reason = |reason| {
        pops.iter()
            .any(|pop| pop.food_energy.no_meal_reason == Some(reason))
    };
    let people = pops.iter().any(|pop| pop.workers > 0 || pop.dependents > 0);
    let no_meal_reason = if meal_recorded || !people {
        None
    } else {
        ["opening", "not_recorded", "nobody_home"]
            .into_iter()
            .find(|reason| has_reason(*reason))
    };
    let month = if place.counters.closed {
        &place.counters.last
    } else {
        &place.counters.current
    };
    let summary = PlaceFoodSummaryView {
        meal_recorded,
        no_meal_reason,
        burn_kcal: live_food.map_or(0, |food| food.burn),
        meal_burn_kcal: recorded()
            .map(|pop| u128::from(pop.food_energy.meal_burn_kcal))
            .sum(),
        eaten_kcal: recorded()
            .map(|pop| u128::from(pop.food_energy.eaten_kcal))
            .sum(),
        live,
        supper_at: if meal_recorded {
            moment.supper_at()
        } else {
            None
        },
        counted_at: Some(moment.date),
        produced_kcal: kcal_sum(rules, &month.produced),
        used_kcal: kcal_sum(rules, &month.used_by_pops),
        lost_kcal: kcal_sum(rules, &month.lost),
        month_closed: place.counters.closed,
        month_date: month_date_for(place.counters.closed, moment.date),
        previous_sustainability_pm: None,
        previous_month: None,
    };
    let food_year = if live.failed {
        Vec::new()
    } else {
        place_food_year(pops)
    };
    (sustainability_pm, food_year, summary)
}

/// The body figures of a pop for its health tab: means per cell, baselines by sex, and the display flags.
fn body_view(rules: &Rules, pop: &PopState) -> BodyView {
    use ck_economy::population::{Sex, Stage};
    let body = &pop.cell_weights;
    // Everyone's weight, height and strength are worked from the one body and the offsets (CK-538 rule 23).
    let g = |i: usize| ck_economy::body::group_grams(rules, &pop.genetics, body, i).unwrap_or(0);
    let height = |i: usize| {
        if i / 2 < 2 {
            0
        } else {
            ck_economy::body::height_mm(rules, &pop.genetics, &body.childhood, i % 2 == 1)
                .unwrap_or(0)
        }
    };
    let strength_base_milli = [false, true]
        .map(|woman| ck_economy::body::genetic_strength_milli(rules, &pop.genetics, woman));
    // The one strength saved is the man's: a woman's is her own baseline plus the pop's gap, which heavy work reads for both.
    let gap_milli = ck_economy::body::strength_gap_units(rules, &pop.genetics, body)
        .div_euclid(ck_economy::weight::STRENGTH_UNITS);
    let women_milli =
        ck_economy::genetics::clamp_attribute(2, strength_base_milli[1].saturating_add(gap_milli));
    let strength = |i: usize| match (i / 2, i % 2) {
        (0 | 1, _) => 0,
        (_, 0) => body.strength_milli(),
        _ => women_milli,
    };
    let height_base_mm =
        [false, true].map(|woman| ck_economy::body::genetic_height_mm(rules, &pop.genetics, woman));
    let obese_pm = [Sex::Man, Sex::Woman]
        .into_iter()
        .filter_map(|who| {
            let weight = cell_weight_millionths(rules, pop);
            (pop.cells.cell_count(who, Stage::Adult) > 0
                && ck_economy::body::is_obese(&rules.body, weight))
            .then_some(weight / 1000)
        })
        .max()
        .unwrap_or(0);
    let obese = obese_pm > 0;
    // 100 thousandths of a centimetre are a millimetre, rounded as the inherited height is.
    let tall_mm = ck_economy::genetics::round_div(i128::from(rules.body.tall_milli_cm), 100);
    let tall_and_strong = [0, 1].into_iter().any(|sex| {
        let cell = 4 + sex;
        i128::from(height(cell)) >= i128::from(height_base_mm[sex]) + tall_mm
            && strength(cell) >= strength_base_milli[sex] + rules.body.strong_milli
    });
    let offset = pop
        .cell_weights
        .childhood
        .height_offset_milli_cm(&rules.body)
        .unwrap_or(0);
    let men = pop.cells.cell_count(Sex::Man, Stage::Adult);
    let gout_men = rules
        .diseases
        .environmental
        .iter()
        .position(|row| row.exposure == "gout")
        .zip(pop.condition_states.as_ref())
        .and_then(|(_, conditions)| {
            let index = conditions
                .ids()
                .binary_search_by(|id| id.as_str().cmp("gout"))
                .ok()?;
            conditions.cell(4)?.states().nth(index)?.get(1).copied()
        })
        .is_some_and(|sick| men > 0 && sick * 1000 >= men * u64::from(rules.body.gout_men_pm));
    BodyView {
        mass_g: std::array::from_fn(g),
        height_mm: std::array::from_fn(height),
        strength_milli: std::array::from_fn(strength),
        strength_base_milli,
        height_base_mm,
        obese,
        obese_pm,
        tall_and_strong,
        gout_men,
        stunted: offset <= rules.body.stunted_milli_cm,
        height_offset_milli_cm: offset,
    }
}

/// The pop's weight as whole millionths of its normal weight: its share (CK-538 rule 5).
fn cell_weight_millionths(rules: &Rules, pop: &PopState) -> i64 {
    ck_economy::body::share_millionths(rules, &pop.genetics, &pop.cell_weights).unwrap_or(0)
}

fn demographic_view(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    workforce: Option<(ck_economy::SexCounts, ck_economy::SexCounts)>,
) -> DemographyView {
    let pop = &place.pops[index];
    let (employed, free) = workforce.unwrap_or_default();
    let diseases = disease_views(rules, place, index);
    let clothing_held = ck_economy::clothing::holding_with_accounts(rules, place, index).ok();
    let clothing_days = clothing_held
        .zip(ck_economy::clothing::daily_need(&pop.cells))
        .and_then(|(held, need)| held.checked_div(u128::from(need)))
        .and_then(|days| u64::try_from(days.min(365)).ok());
    DemographyView {
        cells: pop.cells.clone(),
        weights: [cell_weight_millionths(rules, pop); 10],
        body: body_view(rules, pop),
        employed,
        free,
        clothing_pm: pop.clothing_state.condition_pm,
        clothing_tenths: clothing_held.map_or(0, |n| u64::try_from(n).unwrap_or(u64::MAX)),
        clothing_days,
        fuel_days: ck_economy::fuel::holding_days(rules, place, index),
        diseases,
        open_month: pop.demography.open_month,
        current: pop.demography.current.clone(),
        months: pop.demography.months.clone(),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "Sick lists and the diet rows are built in one pass"
)]
fn disease_views(rules: &Rules, place: &PlaceState, index: usize) -> Vec<DiseaseView> {
    let pop = &place.pops[index];
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == index)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == index)
                .flat_map(|group| &group.rows),
        );
    let away = rows.collect::<Vec<_>>();
    rules
        .diseases
        .disease
        .iter()
        .map(|rule| {
            let plague = rule.id == "plague_bubonic" || rule.id == "plague_pneumonic";
            let (sick, immune, introduction_ppm) = if plague {
                let sick = pop
                    .disease_state
                    .plague
                    .iter()
                    .map(|cell| {
                        if rule.id == "plague_bubonic" {
                            cell.bubonic
                        } else {
                            cell.pneumonic
                        }
                    })
                    .sum::<u64>()
                    + away
                        .iter()
                        .map(|row| row.plague[if rule.id == "plague_bubonic" { 1 } else { 2 }])
                        .sum::<u64>();
                let immune = pop
                    .disease_state
                    .plague
                    .iter()
                    .map(|cell| cell.immune)
                    .sum::<u64>()
                    + away.iter().map(|row| row.plague[3]).sum::<u64>();
                (
                    sick,
                    immune,
                    pop.disease_state.plague_introduction_ppm
                        [usize::from(rule.id == "plague_pneumonic")],
                )
            } else if let Some(track) = pop.disease_state.diseases.get(&rule.id) {
                let sick = track.cells.iter().map(|cell| cell.infected).sum::<u64>()
                    + away
                        .iter()
                        .filter_map(|row| row.disease.get(&rule.id))
                        .map(|row| row[1])
                        .sum::<u64>();
                let immune = track.cells.iter().map(|cell| cell.immune).sum::<u64>()
                    + away
                        .iter()
                        .filter_map(|row| row.disease.get(&rule.id))
                        .map(|row| row[2])
                        .sum::<u64>();
                (sick, immune, track.introduction_ppm)
            } else {
                (0, 0, 0)
            };
            DiseaseView {
                id: rule.id.clone(),
                sick,
                immune,
                introduction_ppm,
                work_penalty_pm: rule.work_penalty_pm,
            }
        })
        .chain(rules.diseases.environmental.iter().filter_map(|row| {
            // The diet diseases (CK-459 §4) join the sick list: the people sick with each, in every cell.
            if !ck_economy::diet_rows::is_diet_exposure(&row.exposure) {
                return None;
            }
            let conditions = pop.condition_states.as_ref()?;
            let position = conditions
                .ids()
                .binary_search_by(|id| id.as_str().cmp(&row.id))
                .ok()?;
            let sick = (0..10)
                .filter_map(|cell| {
                    conditions
                        .cell(cell)?
                        .states()
                        .nth(position)?
                        .get(1)
                        .copied()
                })
                .sum::<u64>();
            Some(DiseaseView {
                id: row.id.clone(),
                sick,
                immune: 0,
                introduction_ppm: 0,
                work_penalty_pm: row.work_penalty_pm,
            })
        }))
        .collect()
}

fn food_view(rules: &Rules, pop: &PopState) -> Vec<FoodView> {
    let eligible = rules
        .goods
        .iter()
        .zip(&pop.stock)
        .enumerate()
        .filter_map(|(index, (good, &units))| {
            let pantry = pop.consumption.pantry_kcal.get(index).copied().unwrap_or(0);
            let pantry = good.ready_part(pantry);
            let kcal = u128::from(good.kcal)
                .saturating_mul(u128::from(units))
                .saturating_add(u128::from(pantry));
            (kcal > 0).then_some((good, units, kcal))
        })
        .collect::<Vec<_>>();
    let total = eligible
        .iter()
        .fold(0_u128, |sum, (_, _, kcal)| sum.saturating_add(*kcal));
    if total == 0 {
        return Vec::new();
    }
    eligible
        .into_iter()
        .map(|(good, units, kcal)| FoodView {
            good: good.id.clone(),
            units,
            unit: good.unit.clone(),
            share_pm: u64::try_from(kcal * 1000 / total).unwrap_or(u64::MAX),
        })
        .collect()
}

fn building_capacity_ml(rules: &Rules, building: &BuildingState) -> u64 {
    if building.kind == "storehouse" {
        return u64::from(building.levels).saturating_mul(STOREHOUSE_STORE_ML_PER_LEVEL);
    }
    ck_economy::store_capacity_ml(rules, building)
        .map(|capacity| u64::try_from(capacity).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// A building's projected annual crop, fish and milk food at full staffing,
/// in kcal.
#[cfg(test)]
fn projected_yield(
    rules: &Rules,
    building: &BuildingState,
    quality: &ck_economy::FarmlandQuality,
    date: Date,
) -> u64 {
    projected_yield_with_milk(
        rules,
        building,
        quality,
        ck_economy::recipe::projected_milk_food(rules, building, date.year, date.month)
            .unwrap_or(0),
    )
}

fn projected_yield_in_place(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    quality: &ck_economy::FarmlandQuality,
    date: Date,
) -> u64 {
    let milk = ck_economy::recipe::projected_milk_food_cached(
        rules,
        place,
        building_index,
        date.year,
        date.month,
    )
    .unwrap_or(0);
    projected_yield_with_milk(rules, &place.buildings[building_index], quality, milk)
}

fn projected_yield_with_milk(
    rules: &Rules,
    building: &BuildingState,
    quality: &ck_economy::FarmlandQuality,
    milk_food: u64,
) -> u64 {
    let Some(definition) = rules
        .buildings
        .iter()
        .find(|candidate| candidate.id == building.kind)
    else {
        return 0;
    };
    let mut total = 0_u128;
    for (index, method) in definition.methods.iter().enumerate() {
        if building
            .method_levels
            .get(index)
            .is_none_or(|levels| *levels == 0)
        {
            continue;
        }
        for (good_id, annual) in &method.annual_output {
            if ck_economy::herd_supplies(rules, definition, good_id) {
                continue;
            }
            let Some((good_index, good)) = rules
                .goods
                .iter()
                .enumerate()
                .find(|(_, good)| &good.id == good_id)
            else {
                continue;
            };
            // A farming level yields by its own ground, so its levels are summed one by one and floored once.
            let (weighted, scale) = if method.resource == "usable_land" {
                (
                    ck_economy::farmed_suitability(
                        rules, definition, building, index, good_id, quality,
                    ),
                    u128::from(rules.fertility_reference_pm),
                )
            } else {
                let suitability = building
                    .method_suitability
                    .get(index)
                    .and_then(|row| row.get(good_index))
                    .copied()
                    .unwrap_or(0);
                (u128::from(suitability), 1)
            };
            let units = u128::from(*annual) * weighted / (1000 * scale);
            total = total.saturating_add(units * u128::from(good.kcal));
        }
    }
    total = total.saturating_add(u128::from(milk_food));
    u64::try_from(total).unwrap_or(u64::MAX)
}

fn building_methods(
    definition: Option<&ck_economy::BuildingType>,
    building: &BuildingState,
) -> Vec<(String, u64, u64)> {
    definition
        .map(|definition| {
            definition
                .methods
                .iter()
                .zip(&building.method_levels)
                .enumerate()
                .filter(|(_, (_, levels))| **levels > 0)
                .map(|(index, (method, levels))| {
                    let paused = building
                        .level_records
                        .iter()
                        .filter(|record| record.paused && record.method as usize == index)
                        .count() as u64;
                    (method.id.clone(), u64::from(*levels), paused)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[expect(
    clippy::too_many_lines,
    reason = "The building view collects the complete display snapshot."
)]
fn building_view(
    rules: &Rules,
    building: &BuildingState,
    housing_occupants: u64,
    date: Date,
) -> BuildingView {
    let definition = rules
        .buildings
        .iter()
        .find(|candidate| candidate.id == building.kind);
    let methods = building_methods(definition, building);
    let jobs = definition
        .and_then(|definition| ck_economy::building_job_pools(definition, building).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|pool| {
            let filled = building.employment.iter().fold(0_u64, |sum, entry| {
                sum.saturating_add(entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            });
            (pool.job.id, filled, pool.places)
        })
        .collect::<Vec<_>>();
    let positions = jobs
        .iter()
        .fold(0_u64, |sum, (_, _, places)| sum.saturating_add(*places));
    let filled = jobs
        .iter()
        .fold(0_u64, |sum, (_, filled, _)| sum.saturating_add(*filled));
    let offers = held_offers(building, &jobs);
    let maxima = ck_economy::herd_maximums(rules, building).unwrap_or_default();
    let herds = rules
        .herd_species
        .iter()
        .zip(&building.herds)
        .zip(maxima)
        .enumerate()
        .filter_map(|(index, ((species, head), maximum))| {
            maximum.map(|maximum| HerdView {
                species: species.animal.clone(),
                head: *head,
                maximum,
                state: HerdStateView::of(building.recipe_state.conditions.of(index)),
                prices_milli: [0; 2],
            })
        })
        .collect();
    BuildingView {
        form: building.form.key().to_owned(),
        condition: building.condition.value,
        ruins_only: building.condition.ruins_only,
        ruins: building
            .condition
            .ruins
            .iter()
            .map(|ruin| {
                let age = (u32::from(date.year) * 12 + u32::from(date.month.saturating_sub(1)))
                    .saturating_sub(
                        u32::from(ruin.year) * 12 + u32::from(ruin.month.saturating_sub(1)),
                    );
                let months_left = matches!(
                    ruin.form,
                    ck_economy::BuildingForm::WattleClay | ck_economy::BuildingForm::Timber
                )
                .then_some(60_u32.saturating_sub(age));
                let salvage = rules
                    .building_cost(&building.kind, ruin.form)
                    .ok()
                    .and_then(|cost| cost.ruin_salvage(ruin.form, u32::from(ruin.units)).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(class, value)| (class.to_owned(), value.to_string()))
                    .collect();
                RuinView {
                    form: ruin.form.key().to_owned(),
                    units: ruin.units,
                    year: ruin.year,
                    month: ruin.month,
                    months_left,
                    salvage,
                }
            })
            .collect(),
        stock: stock_view(rules, &building.stock),
        made: rules
            .goods
            .iter()
            .zip(&building.last_made)
            .filter(|(_, n)| **n > 0)
            .map(|(good, n)| (good.id.clone(), *n))
            .collect(),
        kind: building.kind.clone(),
        levels: u64::from(building.levels),
        has_methods: definition.is_some_and(|item| !item.methods.is_empty()),
        units: u64::from(building.units),
        free_units: u64::from(building.units).saturating_sub(definition.map_or(0, |item| {
            item.methods
                .iter()
                .zip(&building.method_levels)
                .map(|(method, levels)| u64::from(method.size_units) * u64::from(*levels))
                .sum()
        })),
        methods,
        filled,
        open: positions.saturating_sub(filled),
        jobs,
        offers,
        abandoned: building.abandoned,
        paused: !building.abandoned
            && !building.level_records.is_empty()
            && building.level_records.iter().all(|record| record.paused),
        herds,
        store_used_ml: volume_ml(rules, &building.stock).saturating_add(
            u64::try_from(ck_economy::open_feed_ml(building, rules).unwrap_or(0))
                .unwrap_or(u64::MAX),
        ),
        open_feed: open_feed(rules, building),
        store_capacity_ml: building_capacity_ml(rules, building),
        storage_method: building
            .storage
            .as_ref()
            .map(|_| building.form.key().to_owned()),
        storage_owner_type: building
            .storage
            .as_ref()
            .map(|storage| storage.owner_type.clone()),
        storage_receipt_limit_ml: building.storage.as_ref().map(|_| {
            ck_economy::receipt_capacity_ml(rules, building)
                .map(|limit| u64::try_from(limit).unwrap_or(u64::MAX))
                .unwrap_or_default()
        }),
        storage_owners: Vec::new(),
        wage: if building.storehouse_accounts.is_some() {
            building.posted_wage()
        } else {
            0
        },
        wages: if building.storehouse_accounts.is_some() {
            wage_views(building, date)
        } else {
            Vec::new()
        },
        housing_occupants,
    }
}

fn held_offers(building: &BuildingState, jobs: &[(String, u64, u64)]) -> Vec<(String, u64)> {
    jobs.iter()
        .filter(|(_, filled, _)| *filled > 0)
        .filter_map(|(id, _, _)| {
            building
                .wage_offers
                .get(id)
                .map(|offer| (id.clone(), *offer))
        })
        .collect()
}

fn wage_views(building: &BuildingState, date: Date) -> Vec<WageView> {
    let newest = if date.day > 1 || date.hour > super::core::ECONOMY_HOUR {
        date.month
    } else if date.month == 1 {
        12
    } else {
        date.month - 1
    };
    (0_u16..12)
        .map(|offset| {
            let month = u8::try_from((u16::from(newest) + 11 - offset) % 12 + 1)
                .expect("the month is in 1..=12");
            let index = usize::from(month - 1);
            let year = building
                .paid_years
                .get(index)
                .copied()
                .filter(|year| *year != 0);
            WageView {
                month,
                year,
                wage_milli: building.wage_history.get(index).copied().unwrap_or(0),
                paid: year.and_then(|_| building.paid_history.get(index).copied()),
            }
        })
        .collect()
}

#[cfg(test)]
fn place_view(
    rules: &Rules,
    place: &PlaceState,
    food_supply: &PlaceState,
    context: &ContractContext<'_>,
    land: Option<&LandCounts>,
    moment: Moment,
    named: Option<&[ck_economy::population::Population]>,
) -> PlaceView {
    place_view_with_paths(
        rules,
        place,
        (food_supply, None),
        context,
        land,
        moment,
        named,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A place view keeps its immutable economy totals, derived land values and per-building projections together."
)]
fn place_view_with_paths(
    rules: &Rules,
    place: &PlaceState,
    // The place whose food is counted, and what is held of its stores.
    (food_supply, food_locks): (
        &PlaceState,
        Option<&ck_economy::contracts::PlaceEstateLocks>,
    ),
    context: &ContractContext<'_>,
    land: Option<&LandCounts>,
    moment: Moment,
    named: Option<&[ck_economy::population::Population]>,
    category_paths: Option<&[Vec<String>]>,
) -> PlaceView {
    let date = moment.date;
    let quality = land
        .and_then(|land| ck_economy::FarmlandQuality::of(land).ok())
        .unwrap_or_else(|| ck_economy::FarmlandQuality::uniform(rules.fertility_reference_pm));
    let shelter = land
        .and_then(|land| ck_economy::natural_shelter(rules, land).ok())
        .unwrap_or_default();
    let housing = ck_economy::housing_fill(rules, place, shelter).ok();
    let food_ctx = (!food_supply.pops.is_empty())
        .then(|| match food_locks {
            Some(locks) => {
                ck_economy::food_energy::PlaceFoodContext::with_locks(rules, food_supply, locks)
            }
            None => ck_economy::food_energy::PlaceFoodContext::new(rules, food_supply),
        })
        .flatten();
    let building_jobs: Vec<(&BuildingState, Vec<String>)> = if place.pops.is_empty() {
        Vec::new()
    } else {
        place
            .buildings
            .iter()
            .filter_map(|building| {
                let definition = rules
                    .buildings
                    .iter()
                    .find(|kind| kind.id == building.kind)?;
                let pools = ck_economy::building_job_pools(definition, building).ok()?;
                Some((
                    building,
                    pools.into_iter().map(|pool| pool.job.id).collect(),
                ))
            })
            .collect()
    };
    let (pops, live_foods): (Vec<PopView>, Vec<Option<LiveFood>>) = (0..place.pops.len())
        .map(|index| {
            pop_view(
                rules,
                place,
                (food_supply, food_ctx.as_ref()),
                index,
                (context, moment),
                housing.as_ref().and_then(|fill| fill.pops.get(index)),
                named.and_then(|rows| rows.get(index)),
                &building_jobs,
            )
        })
        .unzip();
    let mut buildings: Vec<BuildingView> = place
        .buildings
        .iter()
        .enumerate()
        .map(|(index, building)| {
            let mut view = building_view(
                rules,
                building,
                housing
                    .as_ref()
                    .and_then(|fill| fill.building_occupants.get(index))
                    .copied()
                    .unwrap_or_default(),
                date,
            );
            for herd in &mut view.herds {
                let species = |row: &ck_economy::HerdSpecies| row.animal == herd.species;
                let good = rules.goods.iter().position(|good| good.id == herd.species);
                let price = good.and_then(|good| place.prices_milli.get(good));
                if let (Some(species), Some(&price)) =
                    (rules.herd_species.iter().position(species), price)
                {
                    let points = building.recipe_state.conditions.of(species).points;
                    let worth = ck_economy::herd_condition::worth(price, points);
                    herd.prices_milli = [price, worth];
                }
            }
            view
        })
        .collect();
    if place
        .buildings
        .iter()
        .any(|building| building.storage.is_some())
    {
        for (index, building) in buildings.iter_mut().enumerate() {
            if building.storage_method.is_some()
                && let Ok((shares, _)) = ck_economy::resolved_owner_shares_readonly(place, index)
            {
                building.storage_owners = shares
                    .into_iter()
                    .enumerate()
                    .filter_map(|(pop, share)| {
                        (share > 0).then_some((
                            u64::try_from(pop).unwrap_or(u64::MAX).saturating_add(1),
                            share,
                        ))
                    })
                    .collect();
            }
        }
    }
    let workers = place
        .pops
        .iter()
        .fold(0_u64, |sum, pop| sum.saturating_add(pop.workers));
    let dependents = place
        .pops
        .iter()
        .fold(0_u64, |sum, pop| sum.saturating_add(pop.dependents));
    let pops_used = place.pops.iter().fold(0_u64, |sum, pop| {
        sum.saturating_add(volume_ml(rules, &pop.stock))
    });
    let buildings_used = buildings.iter().fold(0_u64, |sum, building| {
        sum.saturating_add(building.store_used_ml)
    });
    let pops_capacity = workers
        .saturating_add(dependents)
        .saturating_mul(POP_STORE_ML_PER_PERSON);
    let capacity = buildings.iter().fold(pops_capacity, |sum, building| {
        sum.saturating_add(building.store_capacity_ml)
    });
    let has_pop_orders = place
        .pops
        .iter()
        .any(|pop| pop.consumption.market_orders.is_some());
    let prices = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(index, good)| {
            let entry = place.market.0.get(&u32::try_from(index).ok()?)?;
            let (bought, offered) = if has_pop_orders {
                let mut bought = 0_u128;
                let mut offered = 0_u128;
                for pop in &place.pops {
                    if let Some(orders) = &pop.consumption.market_orders {
                        bought = bought
                            .saturating_add(orders.buy_orders.get(index).copied().unwrap_or(0));
                        offered = offered
                            .saturating_add(orders.sell_orders.get(index).copied().unwrap_or(0));
                    }
                }
                (Some(bought), Some(offered))
            } else {
                (None, None)
            };
            Some(PriceView {
                good: good.id.clone(),
                category_path: category_paths
                    .and_then(|paths| paths.get(index))
                    .cloned()
                    .unwrap_or_else(|| category_path(rules, good)),
                tags: good.tags.clone(),
                price_milli: entry.price_milli,
                base: good.base_price,
                bought,
                offered,
            })
        })
        .collect();
    let land_view = land.map_or_else(LandView::default, |counts| LandView {
        usable: counts.fertile_cells_by_terrain.clone(),
        land: counts.land_cells.clone(),
        sea: counts.sea,
    });
    let last_month = if place.counters.closed {
        let entries = |units: &[u64], values: Option<&[u128]>| {
            rules
                .goods
                .iter()
                .enumerate()
                .filter_map(|(index, good)| {
                    let units = units.get(index).copied().unwrap_or_default();
                    (units > 0).then(|| GoodCounterView {
                        good: good.id.clone(),
                        units,
                        value_milli: values.and_then(|values| values.get(index).copied()),
                    })
                })
                .collect()
        };
        LastMonthView {
            closed: true,
            produced: entries(
                &place.counters.last.produced,
                Some(&place.counters.last.produced_value_milli),
            ),
            used_by_pops: entries(
                &place.counters.last.used_by_pops,
                Some(&place.counters.last.used_by_pops_value_milli),
            ),
            lost: entries(&place.counters.last.lost, None),
        }
    } else {
        LastMonthView::default()
    };
    let (sustainability_pm, food_year, food_summary) =
        place_food(rules, place, &pops, &live_foods, moment);
    PlaceView {
        id: place.id.clone(),
        temperature: None,
        wind: None,
        workers,
        dependents,
        sustainability_pm,
        food_year,
        food_status_thresholds_pm: rules.food_energy.status_thresholds_pm,
        food_summary,
        storage_used_ml: pops_used.saturating_add(buildings_used),
        storage_capacity_ml: capacity,
        pop_storage_used_ml: pops_used,
        pop_storage_capacity_ml: pops_capacity,
        prices,
        land: land_view,
        last_month,
        overflow_lost: place.counters.last.losses,
        projected_yield: (0..place.buildings.len()).fold(0_u64, |sum, index| {
            sum.saturating_add(projected_yield_in_place(
                rules, place, index, &quality, date,
            ))
        }),
        has_economy: !place.pops.is_empty() || !place.buildings.is_empty(),
        footprint_m2: ck_economy::building_footprint(rules, &place.buildings).unwrap_or_default(),
        prepared_m2: place.prepared_m2,
        max_buildable_m2: land
            .and_then(|land| ck_economy::max_buildable_m2(rules, place.development_pm, land).ok())
            .unwrap_or_default(),
        development_pm: place.development_pm,
        farmland_quality_pm: land
            .and_then(|land| ck_economy::mean_fertility(land).ok())
            .unwrap_or_default(),
        field_room: land
            .map(|land| {
                let available = land
                    .fertility_pm
                    .values()
                    .copied()
                    .fold(0_u64, u64::saturating_add)
                    / 1000;
                let occupied = place.buildings.iter().fold(0_u64, |sum, building| {
                    let Some(definition) = rules
                        .buildings
                        .iter()
                        .find(|definition| definition.id == building.kind)
                    else {
                        return sum;
                    };
                    let land_levels = definition
                        .methods
                        .iter()
                        .zip(&building.method_levels)
                        .filter(|(method, _)| method.resource == "usable_land")
                        .fold(0_u64, |levels, (_, count)| {
                            levels.saturating_add(u64::from(*count))
                        });
                    sum.saturating_add(
                        u64::from(definition.land_per_level).saturating_mul(land_levels),
                    )
                });
                available.saturating_sub(occupied)
            })
            .unwrap_or_default(),
        basic_housing_capacity: housing.as_ref().map_or(0, |fill| fill.basic_capacity),
        basic_housing_occupants: housing.as_ref().map_or(0, |fill| fill.basic_occupants),
        makeshift_housing_capacity: housing.as_ref().map_or(0, |fill| fill.makeshift_capacity),
        makeshift_housing_occupants: housing.as_ref().map_or(0, |fill| fill.makeshift_occupants),
        crowding_pm: housing.as_ref().map_or(0, |fill| fill.crowding_pm),
        pops,
        buildings,
    }
}

#[cfg(test)]
#[path = "view/parallel_tests.rs"]
pub(super) mod parallel_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ck_economy::{
        CounterBuckets, Employment, NearbyPlace, PlaceTrade, PopConsumption, StorehouseAccounts,
        TradeCounters, run_daily_economy_with_context,
    };
    use ck_log::Level;
    use ck_sim::{Canonical, Date, GameTime, Save, Scheduler, Simulation};
    use std::collections::BTreeMap;
    use std::path::Path;

    pub(super) const fn test_date() -> Date {
        Date {
            year: 768,
            month: 5,
            day: 2,
            hour: 0,
        }
    }

    pub(super) fn shipped_rules() -> Rules {
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .expect("the shipped rules load")
    }

    pub(super) fn index_of(rules: &Rules, good: &str) -> usize {
        rules
            .goods
            .iter()
            .position(|candidate| candidate.id == good)
            .expect("the good exists")
    }

    /// One place: a peasant pop of 80 workers and 40 dependents with 1,000 oats (1,800 hundredths of a person-day each) and
    /// 10 ale, a farm of 3 levels with 25 workers employed, and a storehouse level holding 5 oats for the pop's account.
    #[expect(
        clippy::too_many_lines,
        reason = "the fixture keeps its full state together"
    )]
    pub(super) fn fixture(rules: &Rules) -> PlaceState {
        let goods = rules.goods.len();
        let methods = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods
            .len();
        let mut farm_levels = vec![0; methods];
        farm_levels[0] = 3;
        let mut stock = vec![0; goods];
        stock[index_of(rules, "oats")] = 1_000;
        stock[index_of(rules, "ale")] = 10;
        let mut farm_stock = vec![0; goods];
        farm_stock[index_of(rules, "barley")] = 20;
        let mut account = vec![0; goods];
        account[index_of(rules, "oats")] = 5;
        let accounts = StorehouseAccounts {
            pops: vec![account.clone()],
            communal: vec![0; goods],
        };
        let mut market = ck_economy::good_market::Market::default();
        for (index, good) in rules.goods.iter().enumerate() {
            market.enter(u32::try_from(index).unwrap(), good.base_price * 1000);
        }
        PlaceState {
            month_food_reference: None,
            salted_meat_orders: 0,
            market,
            month_opening_prices_milli: Vec::new(),
            supply_cache: ck_economy::supply::Cache::default(),
            supply_year: 768,
            now: GameTime::from_hours(24),
            id: "fixture".to_owned(),
            counters: CounterBuckets::default(),
            pops: vec![PopState {
                delivery_plan: ck_economy::births::DeliveryPlan::default(),
                leave_carry: 0,
                ageing: ck_economy::population::Ageing::default(),
                employment_allocations: Default::default(),
                condition_states: None,
                cell_weights: ck_economy::weight::CellWeights::default(),
                cold_state: ck_economy::cold::ColdState::default(),
                clothing_state: ck_economy::clothing::ClothingState::default(),
                disease_state: ck_economy::disease::DiseaseStates::default(),
                death_plans: ck_economy::deaths::DeathPlans::default(),
                demography: ck_economy::deaths::DemographyCounters::default(),
                cells: ck_economy::population::Population::default(),
                id: 0,
                kind: "peasant".to_owned(),
                culture: "ulaid".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 80,
                dependents: 40,
                employment: vec![
                    Employment {
                        sex_jobs: BTreeMap::new(),
                        jobs: std::collections::BTreeMap::from([("peasant_labour".into(), 25)]),
                        workers: 25,
                        labour: BTreeMap::new(),
                    },
                    Employment::default(),
                ],
                stock,
                consumption: PopConsumption {
                    pantry_kcal: vec![0; goods],
                    ticking_carries: vec![0; goods],
                    necessities_pm: 700,
                    niceties_pm: 350,
                    luxuries_pm: 100,
                    satisfaction: 5,
                    ..PopConsumption::default()
                },
                counters: CounterBuckets::default(),
                short_on_rent: false,
                housed_last: false,
                genetics: ck_economy::PopGenetics::default(),
                pending_births: 0,
                pending_deaths: 0,
            }],
            buildings: vec![
                BuildingState {
                    form: ck_economy::BuildingForm::WattleClay,
                    condition: ck_economy::building_condition::StructuralCondition::default(),
                    monthly_make: BTreeMap::new(),
                    workers_part: ck_economy::WorkersPart::default(),
                    digging: ck_economy::Digging::default(),
                    storage: None,
                    hire_carries: BTreeMap::new(),
                    fuel_hands: BTreeMap::new(),
                    records_version: 0,
                    planned_move: None,
                    paused_owners: std::collections::BTreeMap::new(),
                    resumed: false,
                    local_tools: ck_economy::LocalTools::default(),
                    heir: None,
                    opening_owner: None,
                    owner_type: None,
                    abandoned: false,
                    kind: "farm".to_owned(),
                    levels: 3,
                    units: 15,
                    method_levels: farm_levels,
                    level_records: ck_economy::LevelRecords::default(),
                    herds: vec![27, 18, 15, 0],
                    employment: vec![Employment {
                        sex_jobs: BTreeMap::new(),
                        jobs: std::collections::BTreeMap::from([("peasant_labour".into(), 25)]),
                        workers: 25,
                        labour: BTreeMap::new(),
                    }],
                    stock: farm_stock,
                    storehouse_accounts: None,
                    production_carries: vec![vec![0; goods]; methods],
                    method_suitability: vec![vec![0; goods]; methods],
                    herd_birth_carries: vec![0; 4],
                    herd_death_carries: vec![0; 4],
                    recipe_state: ck_economy::RecipeState::default(),
                    herd_product_carries: vec![0; 2],
                    herd_grazing_sums: vec![0; 4],
                    wage_offers: std::collections::BTreeMap::from([(
                        "peasant_labour".into(),
                        1_234,
                    )]),
                    wage_arrears: std::collections::BTreeMap::new(),
                    wage_current: std::collections::BTreeMap::new(),

                    fee_pending: vec![0; goods],
                    last_made: Vec::new(),
                    current_made: Vec::new(),
                    fee_carries: Vec::new(),
                    wage_history: vec![1_234; 12],
                    paid_history: vec![0; 12],
                    paid_years: vec![0; 12],
                    labour_days: BTreeMap::new(),
                    earnings: ck_economy::workshop_earnings::WorkshopEarnings::default(),
                },
                BuildingState {
                    form: ck_economy::BuildingForm::WattleClay,
                    condition: ck_economy::building_condition::StructuralCondition::default(),
                    monthly_make: BTreeMap::new(),
                    workers_part: ck_economy::WorkersPart::default(),
                    digging: ck_economy::Digging::default(),
                    storage: None,
                    hire_carries: BTreeMap::new(),
                    fuel_hands: BTreeMap::new(),
                    records_version: 0,
                    planned_move: None,
                    paused_owners: std::collections::BTreeMap::new(),
                    resumed: false,
                    local_tools: ck_economy::LocalTools::default(),
                    heir: None,
                    opening_owner: None,
                    owner_type: None,
                    abandoned: false,
                    kind: "storehouse".to_owned(),
                    levels: 1,
                    units: 0,
                    method_levels: vec![1, 0, 0],
                    level_records: ck_economy::LevelRecords::default(),
                    herds: Vec::new(),
                    employment: vec![Employment::default()],
                    stock: account,
                    storehouse_accounts: Some(accounts),
                    production_carries: Vec::new(),
                    method_suitability: Vec::new(),
                    herd_birth_carries: Vec::new(),
                    herd_death_carries: Vec::new(),
                    recipe_state: ck_economy::RecipeState::default(),
                    herd_product_carries: Vec::new(),
                    herd_grazing_sums: Vec::new(),
                    wage_offers: std::collections::BTreeMap::new(),
                    wage_arrears: std::collections::BTreeMap::new(),
                    wage_current: std::collections::BTreeMap::new(),

                    fee_pending: vec![0; goods],
                    last_made: Vec::new(),
                    current_made: Vec::new(),
                    fee_carries: vec![vec![0; goods]; 2],
                    wage_history: vec![0; 12],
                    paid_history: vec![0; 12],
                    paid_years: vec![0; 12],
                    labour_days: BTreeMap::new(),
                    earnings: ck_economy::workshop_earnings::WorkshopEarnings::default(),
                },
            ],
            prices_milli: rules
                .goods
                .iter()
                .map(|good| good.base_price * 1000)
                .collect(),
            prepared_m2: 24_200,
            development_pm: 1000,
            price_drift_carries: vec![0; rules.goods.len()],
            dh_months: vec![0; 12],
            dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
            dh_month_now: 0,
            dh_days_now: 0,
            waters: ck_economy::PlaceWaters::default(),
            last_market_orders: None,
            trade: PlaceTrade::default(),
            security: ck_economy::security::PlaceRecord::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: ck_economy::food_plan::FoodDay::default(),
        }
    }

    fn field_room_for(rules: &Rules, mut place: PlaceState) -> u64 {
        place.id = "fixture".to_owned();
        let state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![place],
            trade: TradeCounters::default(),
        };
        let land = BTreeMap::from([(
            "fixture".to_owned(),
            LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 20_000)]),
                fertile_cells: 10,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        )]);
        build_with_land(
            Some(rules),
            &state,
            &["fixture".to_owned()],
            &land,
            test_date(),
        )
        .place("fixture")
        .expect("the fixture is in the view")
        .field_room
    }

    fn view_for_place(rules: &Rules, place: PlaceState) -> PlaceView {
        view_with_named(rules, place, None)
    }

    fn view_with_named(
        rules: &Rules,
        mut place: PlaceState,
        named: Option<ck_economy::population::Population>,
    ) -> PlaceView {
        place.id = "fixture".to_owned();
        let census = named.map(|named| BTreeMap::from([(place.id.clone(), vec![named])]));
        let view = build_with_census(
            Some(rules),
            &EconomyState {
                supper: ck_economy::SupperState::default(),
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                culture_samples: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
                places: vec![place],
                trade: TradeCounters::default(),
            },
            &["fixture".to_owned()],
            &BTreeMap::new(),
            test_date(),
            census.as_ref(),
        );
        view.place("fixture")
            .expect("the fixture is in the view")
            .clone()
    }

    #[test]
    fn ck499_building_view_reports_condition_ruin_age_and_exact_salvage() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        farm.form = ck_economy::BuildingForm::Timber;
        farm.condition.value = 30_000;
        farm.condition
            .ruins
            .push(ck_economy::building_condition::Ruin {
                form: ck_economy::BuildingForm::Timber,
                units: 3,
                year: 768,
                month: 3,
            });
        let date = Date {
            year: 773,
            month: 2,
            day: 1,
            hour: 0,
        };
        let view = building_view(&rules, farm, 0, date);
        assert_eq!(view.form, "timber");
        assert_eq!(view.condition, 30_000);
        assert_eq!(view.ruins[0].months_left, Some(1));
        assert_eq!(view.ruins[0].salvage, [("timber".into(), "93/5".into())]);
    }

    #[test]
    fn market_view_lists_only_current_members_in_good_order() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let oats = index_of(&rules, "oats");
        let fish = index_of(&rules, "white_fish");
        place
            .market
            .0
            .get_mut(&u32::try_from(oats).unwrap())
            .unwrap()
            .price_milli = 12_345;
        place.market.0.retain(|id, _| {
            usize::try_from(*id).unwrap() == oats || usize::try_from(*id).unwrap() == fish
        });
        let view = view_for_place(&rules, place);
        assert_eq!(
            view.prices
                .iter()
                .map(|price| price.good.as_str())
                .collect::<Vec<_>>(),
            ["oats", "white_fish"]
        );
        assert_eq!(view.prices[0].price_milli, 12_345);
    }

    #[test]
    fn building_view_reports_paused_levels_and_working_places() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        farm.level_records = (0..3)
            .map(|number| ck_economy::LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                weight_pm: 1000,
                boat: None,
                boat_wear: ck_economy::boat_wear::BoatWear::default(),
                number,
                method: 0,
                ground: Some("pasture".into()),
                paydays: 13,
                unpaid_work: std::collections::BTreeMap::new(),
                upkeep_year: BTreeMap::new(),
                unpaid_month: BTreeMap::new(),
                shear_month: ck_economy::upkeep::ShearMonth::default(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
                paused: number == 0,
            })
            .collect();
        farm.employment[0].workers = 10;
        farm.employment[0].jobs.insert("peasant_labour".into(), 10);
        let view = building_view(
            &rules,
            farm,
            0,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
        );
        assert!(!view.paused);
        assert_eq!(view.methods, [("mixed_farming".into(), 3, 1)]);
        let per_level = u64::from(rules.buildings[0].methods[0].jobs[0].places);
        assert_eq!((view.filled, view.open), (10, 2 * per_level - 10));
        for record in &mut farm.level_records {
            record.paused = true;
        }
        let view = building_view(
            &rules,
            farm,
            0,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
        );
        assert!(view.paused);
        assert_eq!(view.methods, [("mixed_farming".into(), 3, 3)]);
        farm.abandoned = true;
        assert!(
            !building_view(
                &rules,
                farm,
                0,
                Date {
                    year: 768,
                    month: 1,
                    day: 1,
                    hour: 12
                }
            )
            .paused
        );
    }

    #[test]
    fn storage_view_reports_method_and_keeper_limited_room() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let granary = &mut place.buildings[0];
        granary.kind = "granary".into();
        granary.levels = 5;
        granary.storage = Some(ck_economy::StorageIdentity {
            owner_type: "noble".into(),
        });
        granary.form = ck_economy::BuildingForm::Timber;
        granary.employment.fill(Employment::default());
        assert!(granary.employment[0].add_sex_job("keepers", ck_economy::population::Sex::Man, 1));
        let view = building_view(&rules, granary, 0, test_date());
        assert_eq!(view.storage_method.as_deref(), Some("timber"));
        assert_eq!(view.storage_owner_type.as_deref(), Some("noble"));
        assert_eq!(view.store_capacity_ml, 250_000_000);
        assert_eq!(view.storage_receipt_limit_ml, Some(125_000_000));
        granary.storage.as_mut().unwrap().owner_type = "peasant".into();
        let place_view = view_for_place(&rules, place);
        assert_eq!(place_view.buildings[0].storage_owners, [(1, 1_000)]);
    }

    #[test]
    fn building_view_reports_capacity_and_free_units_even_when_empty() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        farm.units = 17;
        let view = building_view(&rules, farm, 0, test_date());
        assert!(view.has_methods);
        assert_eq!((view.units, view.free_units), (17, 2));
        farm.method_levels.fill(0);
        let empty = building_view(&rules, farm, 0, test_date());
        assert!(empty.has_methods);
        assert_eq!((empty.units, empty.free_units), (17, 17));
        assert!(!building_view(&rules, &place.buildings[1], 0, test_date()).has_methods);
    }

    #[test]
    fn building_view_reports_three_unused_units_after_fewer_levels() {
        // CK-541 §5: seven units, two herding levels and two milking levels of one unit each use four: the view's free units, which
        // the building line reads as `unused: 3`.
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let at = |id: &str| {
            definition
                .methods
                .iter()
                .position(|method| method.id == id)
                .unwrap()
        };
        farm.units = 7;
        farm.method_levels.fill(0);
        farm.method_levels[at("cattle_herding")] = 2;
        farm.method_levels[at("milking")] = 2;
        let view = building_view(&rules, farm, 0, test_date());
        assert_eq!((view.units, view.free_units), (7, 3));
    }

    #[test]
    fn stock_and_made_are_per_owner_in_goods_order_and_use_exact_volume() {
        let mut rules = shipped_rules();
        let honey = index_of(&rules, "honey");
        let peat = index_of(&rules, "peat");
        rules.goods[honey].volume_ml = 350;
        rules.goods[peat].stacked_outside = true;
        let mut place = fixture(&rules);
        place.pops[0].stock[index_of(&rules, "oats")] = 25;
        place.buildings[0].stock.fill(0);
        place.buildings[0].stock[honey] = 10;
        place.buildings[0].stock[peat] = 1;
        place.buildings[0].last_made = vec![0; rules.goods.len()];
        place.buildings[0].last_made[honey] = 17;
        let view = view_for_place(&rules, place);
        let farm = &view.buildings[0];
        let honey = farm.stock.iter().find(|good| good.good == "honey").unwrap();
        assert_eq!(
            (honey.amount, honey.charged_ml, honey.outside),
            (10, 3500, false)
        );
        let peat = farm.stock.iter().find(|good| good.good == "peat").unwrap();
        assert_eq!((peat.amount, peat.charged_ml, peat.outside), (1, 0, true));
        assert_eq!(farm.made, [("honey".to_owned(), 17)]);
        assert_eq!(farm.store_used_ml, 3500);
        assert_eq!(view.pops[0].room_ml, 120 * 720_000);
        assert_eq!(
            view.pops[0]
                .stock
                .iter()
                .find(|good| good.good == "oats")
                .unwrap()
                .amount,
            25
        );
        assert_eq!(
            view.buildings[1]
                .stock
                .iter()
                .find(|good| good.good == "oats")
                .unwrap()
                .amount,
            5
        );
    }

    #[test]
    fn pop_food_lists_only_kcal_goods_with_their_floor_share() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let oats = index_of(&rules, "oats");
        let barley = index_of(&rules, "barley");
        let wool = index_of(&rules, "wool");
        place.pops[0].stock.fill(0);
        place.pops[0].stock[oats] = 300;
        place.pops[0].stock[barley] = 100;
        place.pops[0].stock[wool] = 5;
        let view = view_for_place(&rules, place.clone());
        assert_eq!(
            view.pops[0].food,
            [
                FoodView {
                    good: "oats".to_owned(),
                    units: 300,
                    unit: "bushel".to_owned(),
                    share_pm: 643
                },
                FoodView {
                    good: "barley".to_owned(),
                    units: 100,
                    unit: "bushel".to_owned(),
                    share_pm: 356
                },
            ]
        );
        place.pops[0].stock.fill(0);
        place.pops[0].stock[wool] = 5;
        assert!(view_for_place(&rules, place).pops[0].food.is_empty());
    }

    #[test]
    fn payday_view_orders_calendar_slots_by_date_and_keeps_the_written_year() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[1];
        farm.wage_history = (1..=12).map(|month| 2_000 + month).collect();
        farm.paid_history = vec![15; 12];
        farm.paid_years = vec![768; 12];
        farm.paid_years[1] = 769;
        let make = |date| {
            let state = EconomyState {
                supper: ck_economy::SupperState::default(),
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                culture_samples: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
                places: vec![place.clone()],
                trade: TradeCounters::default(),
            };
            build(Some(&rules), &state, &["fixture".to_owned()], date)
                .place("fixture")
                .unwrap()
                .buildings[1]
                .wages
                .clone()
        };
        let before = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 0,
        });
        assert_eq!(before[0].month, 4);
        let before_noon = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        });
        assert_eq!(before_noon[0].month, 4);
        let after = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 13,
        });
        assert_eq!(after[0].month, 5);
        let next_day = make(Date {
            year: 768,
            month: 5,
            day: 2,
            hour: 0,
        });
        assert_eq!(next_day[0].month, 5);
        let january = make(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        });
        assert_eq!(january[0].month, 12);
        let skipped = make(Date {
            year: 769,
            month: 2,
            day: 10,
            hour: 0,
        });
        assert_eq!(skipped.len(), 12);
        assert_eq!((skipped[0].month, skipped[0].year), (2, Some(769)));
        assert_eq!(
            (
                skipped[1].month,
                skipped[1].year,
                skipped[1].paid,
                skipped[1].wage_milli
            ),
            (1, Some(768), Some(15), 2_001)
        );
        assert_eq!(
            skipped.iter().map(|row| row.wage_milli).sum::<u64>() / 12,
            place.buildings[1].posted_wage()
        );
        let seeded = fixture(&rules);
        let seeded_view = view_for_place(&rules, seeded);
        assert!(
            seeded_view.buildings[1]
                .wages
                .iter()
                .all(|row| row.year.is_none() && row.paid.is_none())
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The day-one fixture sets each dimension of its three places in one literal pass."
    )]
    fn day_one_economy_fixture() -> (Rules, EconomyState, Vec<Vec<u64>>, Date) {
        let mut rules = shipped_rules();
        rules.hire_pm = 1000;
        rules.leave_pm = 1000;
        let goods = rules.goods.len();
        let mut dying = fixture(&rules);
        dying.id = "dying-place".to_owned();
        dying.buildings.clear();
        dying.pops.truncate(1);
        dying.pops[0].workers = 1;
        dying.pops[0].dependents = 0;
        dying.pops[0].employment.clear();
        dying.pops[0].stock.fill(0);
        dying.pops[0].consumption.pantry_kcal.fill(0);
        dying.pops[0].consumption.ticking_carries.fill(0);
        dying.counters.last.losses = 99;
        dying.counters.current.losses = 6;
        dying.pops[0].counters.last.births = 98;
        dying.pops[0].counters.last.deaths = 97;
        dying.pops[0].counters.current.births = 4;
        dying.pops[0].counters.current.deaths = 2;
        dying.pops[0].demography.prepare_month(767, 12);

        let mut source = fixture(&rules);
        source.id = "source-place".to_owned();
        source.buildings.clear();
        source.pops.truncate(1);
        source.pops[0].kind = "labourer".to_owned();
        source.pops[0].workers = 20;
        source.pops[0].dependents = 0;
        source.pops[0].employment.clear();
        source.pops[0].stock.fill(0);
        source.pops[0].consumption.pantry_kcal.fill(0);
        source.pops[0].consumption.ticking_carries.fill(0);

        let mut destination = fixture(&rules);
        destination.id = "destination-place".to_owned();
        destination.pops.clear();
        destination.buildings.truncate(1);
        let monastery = destination
            .buildings
            .first_mut()
            .expect("the fixture has a building");
        monastery.kind = "monastery".to_owned();
        monastery.levels = 1;
        monastery.method_levels = vec![
            0;
            rules
                .buildings
                .iter()
                .find(|b| b.id == "monastery")
                .unwrap()
                .methods
                .len()
        ];
        monastery.method_levels[0] = 1;
        monastery.level_records = vec![ck_economy::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy::boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 0,
            ground: Some("pasture".to_owned()),
            paydays: ck_economy::MATURE_PAYDAYS,
            unpaid_work: std::collections::BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: ck_economy::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }]
        .into();
        monastery.herds = vec![0; 4];
        monastery.employment.clear();
        monastery.stock = vec![0; goods];
        monastery.production_carries = vec![vec![0; goods]; monastery.method_levels.len()];
        let definition = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        (monastery.method_suitability, monastery.herd_grazing_sums) =
            ck_economy::derive_level_sums(&rules, definition, &monastery.level_records).unwrap();
        monastery.herd_birth_carries = vec![0; 4];
        monastery.herd_death_carries = vec![0; 4];
        monastery.herd_product_carries = vec![
            0;
            rules
                .herd_species
                .iter()
                .map(|species| species.products.len())
                .sum()
        ];
        monastery.fee_pending = vec![0; goods];
        monastery.fee_carries.clear();
        monastery.wage_history = vec![100; 12];

        let mut state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![dying, source, destination],
            trade: TradeCounters::default(),
        };
        for pop in state.places.iter_mut().flat_map(|place| &mut place.pops) {
            pop.genetics.carrier = rules
                .genetics
                .mendelian()
                .keys()
                .map(|id| (id.clone(), 0))
                .collect();
        }
        let nearby = BTreeMap::from([(
            "destination-place".to_owned(),
            vec![NearbyPlace {
                id: "source-place".to_owned(),
                distance_m: 1_000,
            }],
        )]);
        let date = Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        let time = GameTime::from_date(date).unwrap();
        let characters = ck_characters::CharacterStore::default();
        super::super::setup::initialize_character_cells(
            &rules,
            &mut state,
            &characters,
            time,
            &mut |_, _| {},
        )
        .unwrap();
        super::super::setup::seed_disease_with_ports(
            &rules,
            &BTreeMap::new(),
            &mut state,
            &characters,
            42,
            time,
        )
        .unwrap();
        let ledger = run_daily_economy_with_context(
            &rules,
            &mut state,
            date,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &nearby,
        )
        .expect("the day-one economy tick completes");
        let dying = &mut state.places[0];
        let sex = if dying.pops[0].cells.men.adults > 0 {
            ck_economy::population::Sex::Man
        } else {
            ck_economy::population::Sex::Woman
        };
        ck_economy::place_deaths::remove(
            &rules,
            dying,
            0,
            &ck_economy::population::Population::default(),
            sex,
            ck_economy::population::Stage::Adult,
            None,
        )
        .unwrap();
        assert!(dying.pops[0].demography.death("age", sex));
        dying.pops[0].counters.current.deaths += 1;
        dying.counters.current.deaths += 1;
        (rules, state, ledger.movement_by_pop, date)
    }

    fn app_core_for_economy(
        rules: Rules,
        state: &EconomyState,
        ids: &[String],
        start: Date,
    ) -> (
        crate::game::core::Core<crate::game::GameState, crate::game::GameCommand>,
        crate::game::saves::Identity,
        crate::testing::Dir,
        std::path::PathBuf,
    ) {
        let view_ids = ids.to_vec();
        let load_rules = rules.clone();
        let views = Box::new(move |game: &crate::game::GameState, date| {
            build(Some(&rules), &game.economy, &view_ids, date)
        });
        let game_state = crate::game::GameState {
            characters: ck_characters::CharacterStore::default(),
            economy: state.clone(),
            stretches: std::collections::BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        };
        let time = GameTime::from_date(start).expect("the save date is valid");
        let identity = crate::game::saves::Identity {
            build: "ck246-test".to_owned(),
            scenario: "fixture".to_owned(),
            scenario_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            map_hash: "0000000000000000000000000000000000000000000000000000000000000000".to_owned(),
            scripts_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            rules_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            start,
        };
        let save_dir = crate::testing::Dir::new();
        let save_path = save_dir.0.join("saves");
        let outputs = crate::game::core::Outputs {
            log: Box::new(|_: Level, _: String| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|_| {}),
        };
        let apply: fn(&mut crate::game::GameState, crate::game::GameCommand) = crate::game::apply;
        let simulation = Simulation::new(
            time,
            42,
            game_state,
            Scheduler::<crate::game::GameState>::new(),
            apply,
        );
        let core = crate::game::core::Core::new_with_views(
            simulation,
            identity.clone(),
            save_path.clone(),
            crate::game::core::Rebuild {
                scheduler: Box::new(Scheduler::<crate::game::GameState>::new),
                reset: Box::new(|_| {}),
                apply,
            },
            outputs,
            Some(views),
        )
        .with_state_validation(move |game, _| {
            ck_economy::rehydrate_market_prices(&load_rules, &mut game.economy)
                .map_err(|error| error.to_string())
        });
        (core, identity, save_dir, save_path)
    }

    #[test]
    fn day_one_death_and_cross_place_movement_survive_app_quicksave_and_quickload() {
        let (rules, state, movement_by_pop, date) = day_one_economy_fixture();
        assert_eq!(
            state.places[0].pops[0].workers, 0,
            "the one-worker pop dies"
        );
        assert_eq!(state.places[0].pops[0].counters.current.deaths, 1);
        assert!(
            movement_by_pop[2].iter().sum::<u64>() > 0,
            "the day-one tick recruits across places"
        );
        assert!(
            state.places[1].pops[0].workers < 20,
            "recruits leave the source pop"
        );
        assert!(
            state.places[2]
                .pops
                .iter()
                .any(|pop| pop.kind == "clergy" && pop.workers > 0)
        );

        let ids = state
            .places
            .iter()
            .map(|place| place.id.clone())
            .collect::<Vec<_>>();
        let start = Date { hour: 13, ..date };
        let (mut core, identity, _save_dir, save_path) =
            app_core_for_economy(rules.clone(), &state, &ids, start);
        let view_before_save = core
            .snapshot()
            .economy
            .expect("the starting app snapshot has a view");
        let dying_view = view_before_save
            .place("dying-place")
            .expect("the dying place is in the view");
        assert_eq!(
            (
                dying_view.pops[0].births,
                dying_view.pops[0].deaths,
                dying_view.overflow_lost
            ),
            (4, 2, 6),
            "the saved view contains nonzero completed-month counters"
        );
        core.dispatch(
            crate::game::core::Message::Control(crate::game::controls::Control::Quicksave),
            std::time::Duration::ZERO,
        );
        let save_bytes = std::fs::read(crate::game::saves::quicksave_path(&save_path))
            .expect("the app quicksave was written");
        let mut saved =
            Save::<crate::game::GameState>::from_bytes(&save_bytes, &identity.expected())
                .expect("the app quicksave decodes");
        ck_economy::rehydrate_market_prices(&rules, &mut saved.state.economy).unwrap();
        let mut saved_economy = state.clone();
        for place in &mut saved_economy.places {
            place.last_market_orders = None;
        }
        assert_eq!(
            saved.state.economy, saved_economy,
            "the quicksave retains canonical state and drops derived market orders"
        );

        core.dispatch(
            crate::game::core::Message::Control(crate::game::controls::Control::Quickload),
            std::time::Duration::ZERO,
        );
        let view_after_load = core
            .snapshot()
            .economy
            .expect("quickload rebuilds and publishes the app view");
        let mut expected_view = (*view_before_save).clone();
        for place in &mut expected_view.places {
            clear_status_market_read(place);
        }
        assert_eq!(
            expected_view, *view_after_load,
            "load keeps canonical view fields and clears derived daily market orders"
        );
        let loaded_dying = view_after_load
            .place("dying-place")
            .expect("quickload keeps the dying place in the view");
        assert_eq!(
            (
                loaded_dying.pops[0].births,
                loaded_dying.pops[0].deaths,
                loaded_dying.overflow_lost
            ),
            (4, 2, 6),
            "quickload preserves the three nonzero panel counters"
        );
        assert_eq!(
            core.state().economy,
            saved.state.economy,
            "the loaded economy equals the saved economy"
        );
    }

    fn clear_status_market_read(place: &mut PlaceView) {
        for pop in &mut place.pops {
            if let Some(status) = &mut pop.status {
                status.orders = None;
                status.room = None;
                status.unmet = None;
            }
        }
    }

    #[test]
    fn a_view_reads_last_month_counters_and_not_current_events() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        place.counters.last.losses = 7;
        place.counters.current.losses = 13;
        place.pops[0].counters.last.births = 3;
        place.pops[0].counters.last.deaths = 1;
        place.pops[0].counters.current.births = 17;
        place.pops[0].counters.current.deaths = 19;
        let view = build(
            Some(&rules),
            &EconomyState {
                supper: ck_economy::SupperState::default(),
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                culture_samples: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
                places: vec![place],
                trade: TradeCounters::default(),
            },
            &["fixture".to_owned()],
            test_date(),
        );
        let place_view = view.place("fixture").expect("the fixture is in the view");
        assert_eq!(
            (
                place_view.pops[0].births,
                place_view.pops[0].deaths,
                place_view.overflow_lost
            ),
            (3, 1, 7)
        );
    }

    #[test]
    fn a_first_of_month_tick_rolls_the_completed_counters_into_the_view() {
        let (rules, state, _, _) = day_one_economy_fixture();
        let dying = &state.places[0];
        assert_eq!(
            (
                dying.pops[0].counters.last.births,
                dying.pops[0].counters.last.deaths
            ),
            (4, 2),
            "the prior current bucket became last at the month boundary"
        );
        assert_eq!(
            dying.pops[0].counters.current.deaths, 1,
            "a new death occurred after rollover"
        );
        assert_eq!(
            (dying.counters.last.losses, dying.counters.current.losses),
            (6, 0)
        );
        let ids = state
            .places
            .iter()
            .map(|place| place.id.clone())
            .collect::<Vec<_>>();
        let view = build(Some(&rules), &state, &ids, test_date());
        let dying_view = view.place("dying-place").expect("the place is in the view");
        assert_eq!(
            (
                dying_view.pops[0].births,
                dying_view.pops[0].deaths,
                dying_view.overflow_lost
            ),
            (4, 2, 6),
            "the view shows the month just completed, not current-month events"
        );
    }

    #[test]
    fn place_view_shows_closed_month_good_rows_in_rules_order_and_hides_open_months() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        place.counters = CounterBuckets::default();
        place.counters.last.produced = vec![0; rules.goods.len()];
        place.counters.last.produced_value_milli = vec![0; rules.goods.len()];
        place.counters.last.used_by_pops = vec![0; rules.goods.len()];
        place.counters.last.used_by_pops_value_milli = vec![0; rules.goods.len()];
        place.counters.last.lost = vec![0; rules.goods.len()];
        let oats = index_of(&rules, "oats");
        let barley = index_of(&rules, "barley");
        let ale = index_of(&rules, "ale");
        place.counters.last.produced[oats] = 2;
        place.counters.last.produced_value_milli[oats] = 210_000;
        place.counters.last.used_by_pops[barley] = 3;
        place.counters.last.used_by_pops_value_milli[barley] = 315_000;
        place.counters.last.lost[ale] = 1;

        let build_place = |place: &PlaceState| {
            build(
                Some(&rules),
                &EconomyState {
                    supper: ck_economy::SupperState::default(),
                    contracts: ck_economy::contracts::ContractBook::default(),
                    culture_goods: BTreeMap::new(),
                    culture_samples: BTreeMap::new(),
                    waters: ck_economy::Waters::default(),
                    next_pop_serial: 1,
                    provisional_opening: false,
                    opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
                    places: vec![place.clone()],
                    trade: TradeCounters::default(),
                },
                &["fixture".to_owned()],
                test_date(),
            )
            .places
            .remove(0)
        };
        let open = build_place(&place);
        assert!(!open.last_month.closed);
        assert!(open.last_month.produced.is_empty());
        assert!(open.last_month.used_by_pops.is_empty());
        assert!(open.last_month.lost.is_empty());

        place.counters.closed = true;
        place.counters.last.produced.fill(0);
        place.counters.last.produced_value_milli.fill(0);
        place.counters.last.used_by_pops.fill(0);
        place.counters.last.used_by_pops_value_milli.fill(0);
        place.counters.last.lost.fill(0);
        let empty_closed = build_place(&place);
        assert!(empty_closed.last_month.closed);
        assert!(empty_closed.last_month.produced.is_empty());
        assert!(empty_closed.last_month.used_by_pops.is_empty());
        assert!(empty_closed.last_month.lost.is_empty());

        place.counters.last.produced[oats] = 2;
        place.counters.last.produced_value_milli[oats] = 210_000;
        place.counters.last.used_by_pops[barley] = 3;
        place.counters.last.used_by_pops_value_milli[barley] = 315_000;
        place.counters.last.lost[ale] = 1;
        let closed = build_place(&place);
        assert_eq!(
            closed.last_month.produced,
            [GoodCounterView {
                good: "oats".to_owned(),
                units: 2,
                value_milli: Some(210_000),
            }]
        );
        assert_eq!(
            closed.last_month.used_by_pops,
            [GoodCounterView {
                good: "barley".to_owned(),
                units: 3,
                value_milli: Some(315_000),
            }]
        );
        assert_eq!(
            closed.last_month.lost,
            [GoodCounterView {
                good: "ale".to_owned(),
                units: 1,
                value_milli: None,
            }]
        );
    }

    #[test]
    fn place_view_keeps_exact_u128_order_units_and_none_before_a_price_step() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let view = view_for_place(&rules, place.clone());
        assert_eq!(
            view.prices
                .iter()
                .find(|price| price.good == "oats")
                .unwrap()
                .tags,
            ["food", "animal_feed"]
        );
        assert!(
            view.prices
                .iter()
                .find(|price| price.good == "herbs")
                .unwrap()
                .tags
                .is_empty()
        );
        assert!(
            view.prices
                .iter()
                .all(|price| price.bought.is_none() && price.offered.is_none())
        );

        let oats = index_of(&rules, "oats");
        let mut buy_orders = vec![0; rules.goods.len()];
        let mut sell_orders = vec![0; rules.goods.len()];
        buy_orders[oats] = u128::from(u64::MAX) + 5;
        sell_orders[oats] = 1240;
        place.pops[0].consumption.market_orders = Some(ck_economy::PopMarketOrders {
            buy_orders,
            sell_orders,
        });
        let view = view_for_place(&rules, place);
        let oats = view
            .prices
            .iter()
            .find(|price| price.good == "oats")
            .unwrap();
        assert_eq!(oats.bought, Some(u128::from(u64::MAX) + 5));
        assert_eq!(oats.offered, Some(1240));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one fixture place and every number the panel derives from it, read in order"
    )]
    fn a_fixture_place_derives_every_number_the_panel_shows() {
        let rules = shipped_rules();
        let state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![fixture(&rules)],
            trade: TradeCounters::default(),
        };
        let land = BTreeMap::from([(
            "fixture".to_owned(),
            LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 5_500)]),
                fertile_cells: 10,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        )]);
        let view = build_with_land(
            Some(&rules),
            &state,
            &["fixture".to_owned()],
            &land,
            test_date(),
        );
        let place = view.place("fixture").expect("the place is in the view");
        assert_eq!((place.workers, place.dependents), (80, 40));
        assert_eq!(place.sustainability_pm, None, "no noon has been recorded");
        // Storage: oats, ale and barley by volume; the pop's 720 L a head, a farm's 100 L per standing job place, one storehouse level.
        let volume = |good: &str, units: u64| rules.goods[index_of(&rules, good)].volume_ml * units;
        assert_eq!(
            place.storage_used_ml,
            volume("oats", 1_000) + volume("ale", 10) + volume("barley", 20) + volume("oats", 5)
        );
        assert_eq!(
            place.storage_capacity_ml,
            120 * 720_000 + 30 * 100_000 + 36_000_000
        );
        // The pops' own share of it: neither the farm's and the storehouse's goods nor their room.
        assert_eq!(
            (place.pop_storage_used_ml, place.pop_storage_capacity_ml),
            (volume("oats", 1_000) + volume("ale", 10), 120 * 720_000)
        );
        assert_eq!(place.overflow_lost, 0);
        assert_eq!(place.footprint_m2, 6_200);
        assert_eq!(place.prepared_m2, 24_200);
        assert_eq!(place.max_buildable_m2, 23_000);
        assert_eq!(place.development_pm, 1000);
        assert_eq!(place.farmland_quality_pm, 550);
        assert_eq!(place.field_room, 0);
        assert_eq!(place.prices.len(), rules.goods.len());
        assert_eq!(place.prices[0].good, "oats");
        assert_eq!(place.prices[0].category_path, ["grain"]);
        assert_eq!(
            (place.prices[0].price_milli, place.prices[0].base),
            (100_000, 100)
        );

        let pop = &place.pops[0];
        assert_eq!(
            (
                pop.kind.as_str(),
                pop.culture.as_str(),
                pop.religion.as_str()
            ),
            ("peasant", "ulaid", "christianity")
        );
        // Owning adds no employment; the farm has 25 workers in its job.
        assert_eq!((pop.employed, pop.unemployed), (25, 55));
        assert_eq!(pop.food_energy.sustainability_pm, None);
        assert_eq!(
            (
                pop.necessities,
                pop.niceties,
                pop.luxuries,
                pop.satisfaction
            ),
            (700, 350, 100, 5)
        );
        // The equilibrium is the baseline the economy's monthly drift aims at for those needs (CK-378): the one function, not a second formula.
        assert_eq!(
            Some(pop.equilibrium),
            ck_economy::satisfaction_equilibrium(&rules, &state.places[0].pops[0])
        );
        assert!((-100..=100).contains(&pop.equilibrium));
        assert_eq!((pop.births, pop.deaths), (0, 0));

        let farm = &place.buildings[0];
        assert_eq!(farm.kind, "farm");
        assert_eq!(farm.methods, [("mixed_farming".to_owned(), 3, 0)]);
        // 3 levels at the shipped farm's positions per level, 25 of them paid and filled.
        let per_level = u64::from(rules.buildings[0].methods[0].jobs[0].places);
        assert_eq!(rules.buildings[0].id, "farm");
        assert_eq!((farm.filled, farm.open), (25, 3 * per_level - 25));
        assert_eq!(
            farm.herds,
            [
                HerdView {
                    species: "cattle".to_owned(),
                    head: 27,
                    maximum: 0,
                    state: HerdStateView::of(ck_economy::herd_condition::Condition::default()),
                    prices_milli: [2_400_000; 2],
                },
                HerdView {
                    species: "pigs".to_owned(),
                    head: 18,
                    maximum: 0,
                    state: HerdStateView::of(ck_economy::herd_condition::Condition::default()),
                    prices_milli: [600_000; 2],
                },
                HerdView {
                    species: "sheep".to_owned(),
                    head: 15,
                    maximum: 0,
                    state: HerdStateView::of(ck_economy::herd_condition::Condition::default()),
                    prices_milli: [300_000; 2],
                },
            ]
        );
        assert_eq!(farm.store_used_ml, volume("barley", 20));
        assert_eq!(farm.store_capacity_ml, 30 * 100_000);
        assert_eq!(farm.offers, [("peasant_labour".to_owned(), 1_234)]);
        assert!(farm.wages.is_empty());

        let storehouse = &place.buildings[1];
        assert_eq!(storehouse.levels, 1);
        assert!(storehouse.herds.is_empty());
        assert_eq!(storehouse.store_capacity_ml, 36_000_000);
    }

    #[test]
    fn displayed_building_and_place_capacity_uses_standing_places() {
        let rules = shipped_rules();
        let mut farm = fixture(&rules);
        farm.pops.clear();
        farm.buildings.truncate(1);
        farm.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 10,
            labour: BTreeMap::new(),
        }];
        farm.buildings[0].stock.fill(0);
        farm.buildings[0].stock[index_of(&rules, "oats")] = 10;
        let view = view_for_place(&rules, farm);
        assert_eq!(view.buildings[0].store_capacity_ml, 3_000_000);
        assert_eq!(view.storage_capacity_ml, 3_000_000);
        assert_eq!(view.storage_used_ml, 350_000);
        assert_eq!(
            ck_map::stockpile_value(view.storage_used_ml, view.storage_capacity_ml),
            116
        );

        let mut monastery = fixture(&rules);
        monastery.pops.clear();
        monastery.buildings.truncate(1);
        monastery.buildings[0].kind = "monastery".to_owned();
        monastery.buildings[0].method_levels = vec![
            0;
            rules
                .buildings
                .iter()
                .find(|b| b.id == "monastery")
                .unwrap()
                .methods
                .len()
        ];
        monastery.buildings[0].method_levels[0] = 3;
        monastery.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 10,
            labour: BTreeMap::new(),
        }];
        monastery.buildings[0].stock.fill(0);
        let view = view_for_place(&rules, monastery);
        assert_eq!(view.buildings[0].store_capacity_ml, 21_060_000);
        assert_eq!(view.storage_capacity_ml, 21_060_000);

        let mut owners_only = fixture(&rules);
        owners_only.pops.clear();
        owners_only.buildings.truncate(1);
        owners_only.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 0,
            labour: BTreeMap::new(),
        }];
        assert_eq!(
            view_for_place(&rules, owners_only).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut no_employees = fixture(&rules);
        no_employees.pops.clear();
        no_employees.buildings.truncate(1);
        no_employees.buildings[0].employment.clear();
        assert_eq!(
            view_for_place(&rules, no_employees).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut saturating = fixture(&rules);
        saturating.pops.clear();
        saturating.buildings.truncate(1);
        saturating.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: u64::MAX,
            labour: BTreeMap::new(),
        }];
        assert_eq!(
            view_for_place(&rules, saturating).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut invalid_worker_total = fixture(&rules);
        invalid_worker_total.pops.clear();
        invalid_worker_total.buildings.truncate(1);
        invalid_worker_total.buildings[0].employment = vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: std::collections::BTreeMap::new(),

                workers: u64::MAX,
                labour: BTreeMap::new(),
            },
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: std::collections::BTreeMap::new(),

                workers: 1,
                labour: BTreeMap::new(),
            },
        ];
        assert_eq!(
            view_for_place(&rules, invalid_worker_total).buildings[0].store_capacity_ml,
            3_000_000
        );
    }

    #[test]
    fn fuel_stacks_do_not_change_displayed_storage_or_field_room() {
        let rules = shipped_rules();
        let plain = fixture(&rules);
        let before = view_for_place(&rules, plain.clone());
        let mut with_fuel = plain.clone();
        let hardwood = index_of(&rules, "hardwood");
        let peat = index_of(&rules, "peat");
        assert_eq!(
            (rules.goods[hardwood].volume_ml, rules.goods[peat].volume_ml),
            (100_000, 150_000)
        );
        with_fuel.pops[0].stock[hardwood] = 20;
        with_fuel.buildings[0].stock[peat] = 30;
        let after = view_for_place(&rules, with_fuel);
        assert_eq!(before.storage_used_ml, after.storage_used_ml);
        assert_eq!(
            before.buildings[0].store_used_ml,
            after.buildings[0].store_used_ml
        );
        let mut field_only = plain.clone();
        field_only.buildings[0].method_levels = vec![1, 0, 0, 0];
        let mut with_fuel_levels = field_only.clone();
        // The farm's fuel method is the turf cutting, its third (CK-498 moved the woodcutting to the lumber camp).
        with_fuel_levels.buildings[0].method_levels = vec![1, 0, 1, 0];
        assert_eq!(
            field_room_for(&rules, field_only),
            field_room_for(&rules, with_fuel_levels)
        );
    }

    #[test]
    fn field_room_charges_only_land_method_levels() {
        let rules = shipped_rules();
        let mut mixed = fixture(&rules);
        mixed.buildings[0].levels = 5;
        mixed.buildings[0].method_levels = vec![3, 2];
        assert_eq!(field_room_for(&rules, mixed), 14);

        let mut farming = fixture(&rules);
        farming.buildings[0].levels = 5;
        farming.buildings[0].method_levels = vec![5, 0];
        assert_eq!(field_room_for(&rules, farming), 10);
    }

    #[test]
    fn field_room_uses_each_building_definition_land_cost() {
        let mut rules = shipped_rules();
        let mut custom = rules
            .buildings
            .iter()
            .find(|definition| definition.id == "farm")
            .expect("the farm definition exists")
            .clone();
        custom.id = "custom_farm".to_owned();
        rules.buildings.push(custom);
        let mut custom_farm = fixture(&rules);
        custom_farm.buildings[0].kind = "custom_farm".to_owned();
        assert_eq!(field_room_for(&rules, custom_farm), 14);

        let mut no_land = rules
            .buildings
            .iter()
            .find(|definition| definition.id == "farm")
            .expect("the farm definition exists")
            .clone();
        no_land.id = "custom_no_land".to_owned();
        no_land.land_per_level = 0;
        rules.buildings.push(no_land);
        let mut custom_zero = fixture(&rules);
        custom_zero.buildings[0].kind = "custom_no_land".to_owned();
        assert_eq!(field_room_for(&rules, custom_zero), 20);
    }

    #[test]
    fn a_place_of_nobody_and_a_place_the_state_lacks_are_zeroes_not_errors() {
        let rules = shipped_rules();
        let mut empty = fixture(&rules);
        empty.pops.clear();
        empty.buildings.clear();
        let state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![empty],
            trade: TradeCounters::default(),
        };
        let ids = ["fixture".to_owned(), "absent".to_owned()];
        let view = build(Some(&rules), &state, &ids, test_date());
        assert_eq!(view.places.len(), 2);
        let fixture = view.place("fixture").unwrap();
        assert_eq!(
            (
                fixture.workers,
                fixture.dependents,
                fixture.sustainability_pm
            ),
            (0, 0, None)
        );
        assert_eq!(fixture.storage_capacity_ml, 0);
        assert!(fixture.pops.is_empty() && fixture.buildings.is_empty());
        assert_eq!(fixture.prices.len(), rules.goods.len());
        assert_eq!(
            view.place("absent"),
            Some(&PlaceView {
                id: "absent".to_owned(),
                ..PlaceView::default()
            })
        );
        assert_eq!(view.place("nowhere"), None);
        // No economy data at all (a scenario that predates M9): every place is nobody's.
        let none = build(None, &EconomyState::default(), &ids, test_date());
        assert_eq!(none.places.len(), 2);
        assert!(
            none.places
                .iter()
                .all(|place| place.workers == 0 && place.pops.is_empty())
        );
    }

    /// A view of places named by `used / capacity` stores and a projected yield (a place with an economy).
    fn view_of(places: &[(u64, u64, u64)]) -> EconomyView {
        EconomyView {
            places: places
                .iter()
                .enumerate()
                .map(|(index, (used, capacity, yield_))| PlaceView {
                    id: format!("place-{index}"),
                    storage_used_ml: *used,
                    storage_capacity_ml: *capacity,
                    projected_yield: *yield_,
                    has_economy: true,
                    ..PlaceView::default()
                })
                .collect(),
            ..EconomyView::default()
        }
    }

    #[test]
    fn the_stockpile_values_are_stored_volume_over_capacity_in_thousandths() {
        let view = view_of(&[
            (0, 1_000, 0),
            (500, 1_000, 0),
            (1_000, 1_000, 0),
            (1, 3, 0),
            (9, 0, 0),
        ]);
        assert_eq!(
            view.stockpile_values(),
            [0, 500, 1000, 333, ck_map::MODE_UNCOLOURED]
        );
        // A place of nobody has no capacity and so no colour; red (empty) is a colour.
        let mut nobody = view_of(&[(0, 1_000, 0)]);
        nobody.places.push(PlaceView {
            id: "absent".to_owned(),
            ..PlaceView::default()
        });
        assert_eq!(nobody.stockpile_values(), [0, ck_map::MODE_UNCOLOURED]);
    }

    #[test]
    fn the_yield_values_are_relative_across_the_places_that_have_an_economy() {
        let mut view = view_of(&[(0, 1, 100), (0, 1, 300), (0, 1, 200), (0, 1, 100)]);
        assert_eq!(view.yield_values(), [0, 1000, 500, 0]);
        // A place of nobody sets neither the least nor the most, and has no colour.
        view.places.push(PlaceView {
            id: "absent".to_owned(),
            projected_yield: 0,
            ..PlaceView::default()
        });
        assert_eq!(
            view.yield_values(),
            [0, 1000, 500, 0, ck_map::MODE_UNCOLOURED]
        );
        // Equal yields everywhere are the middle of the ramp.
        let level = view_of(&[(0, 1, 7), (0, 1, 7)]);
        assert_eq!(level.yield_values(), [500, 500]);
        // A place with an economy and no yield at all is the least, not nobody.
        let barren = view_of(&[(0, 1, 0), (0, 1, 40)]);
        assert_eq!(barren.yield_values(), [0, 1000]);
    }

    /// The fixture place's projected yield with `change` applied to its farm.
    /// A mature field of the farm's first method.
    fn field(number: u32, ground: &str, paused: bool) -> ck_economy::LevelRecord {
        ck_economy::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy::boat_wear::BoatWear::default(),
            number,
            method: 0,
            ground: Some(ground.to_owned()),
            paydays: 13,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: ck_economy::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
            paused,
        }
    }

    /// The farm's first method grows these amounts of each good a year, at this suitability on this ground.
    fn grow(rules: &mut Rules, ground: &str, crops: &[(&str, u64, u16)]) {
        let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
        farm.expect("the farm rule exists").methods[0].annual_output = crops
            .iter()
            .map(|(good, annual, _)| ((*good).to_owned(), *annual))
            .collect();
        let table = rules.suitability.get_mut(ground).expect("a known ground");
        for (good, _, suitability) in crops {
            table.insert((*good).to_owned(), *suitability);
        }
    }

    fn yield_with(rules: &Rules, change: impl Fn(&mut BuildingState)) -> u64 {
        let mut place = fixture(rules);
        change(&mut place.buildings[0]);
        let state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![place],
            trade: TradeCounters::default(),
        };
        build(Some(rules), &state, &["fixture".to_owned()], test_date()).places[0].projected_yield
    }

    fn yield_with_fertility(rules: &Rules, place: PlaceState, fertility_pm: Option<u16>) -> u64 {
        let state = EconomyState {
            supper: ck_economy::SupperState::default(),
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
            places: vec![place],
            trade: TradeCounters::default(),
        };
        let land = fertility_pm.map(|fertility_pm| {
            BTreeMap::from([(
                "fixture".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(fertility_pm))]),
                    fertile_cells: u32::from(fertility_pm > 0),
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            )])
        });
        let view = match land.as_ref() {
            Some(land) => build_with_land(
                Some(rules),
                &state,
                &["fixture".to_owned()],
                land,
                test_date(),
            ),
            None => build(Some(rules), &state, &["fixture".to_owned()], test_date()),
        };
        view.places[0].projected_yield
    }

    #[test]
    fn crop_yield_saturates_for_large_authored_amounts() {
        let mut rules = shipped_rules();
        grow(&mut rules, "pasture", &[("oats", u64::MAX / 1000, 1000)]);
        let mut place = fixture(&rules);
        place.buildings[0].level_records = vec![field(0, "pasture", false)].into();
        assert_eq!(
            projected_yield(
                &rules,
                &place.buildings[0],
                &ck_economy::FarmlandQuality::uniform(550),
                test_date()
            ),
            u64::MAX
        );
    }

    #[test]
    fn herd_rows_show_roomless_heads_and_method_capacity() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        let before = building_view(&rules, farm, 0, test_date());
        assert_eq!(
            before
                .herds
                .iter()
                .map(|row| (row.species.as_str(), row.head, row.maximum))
                .collect::<Vec<_>>(),
            [("cattle", 27, 0), ("pigs", 18, 0), ("sheep", 15, 0)]
        );
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let method = def
            .methods
            .iter()
            .position(|item| item.herding.as_deref() == Some("cattle"))
            .unwrap();
        farm.method_levels.fill(0);
        farm.method_levels[method] = 1;
        farm.level_records = vec![ck_economy::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy::boat_wear::BoatWear::default(),
            number: 0,
            method: u32::try_from(method).unwrap(),
            ground: Some("pasture".into()),
            paydays: 13,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: ck_economy::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
            paused: false,
        }]
        .into();
        (farm.method_suitability, farm.herd_grazing_sums) =
            ck_economy::derive_level_sums(&rules, def, &farm.level_records).unwrap();
        farm.employment[0].jobs.insert("peasant_labour".into(), 2);
        let after = building_view(&rules, farm, 0, test_date());
        assert!(after.herds[0].maximum > 0);
        assert_eq!(after.herds[1].maximum, 0);
    }

    #[test]
    fn a_places_projected_yield_is_its_crops_and_fish_a_year_at_the_lands_suitability() {
        let mut rules = shipped_rules();
        grow(
            &mut rules,
            "pasture",
            &[("oats", 900, 1000), ("barley", 150, 250)],
        );
        let hunger = |good: &str| rules.goods[index_of(&rules, good)].kcal;
        // Herds produce no milk without a milking method.
        let dairy_only = 0;
        assert_eq!(yield_with(&rules, |_| {}), dairy_only);
        // Two fields of oats at full suitability, with barley at a quarter.
        let crops = |farm: &mut BuildingState| {
            farm.level_records =
                vec![field(0, "pasture", false), field(1, "pasture", false)].into();
        };
        let expected = 900 * 2_000 / 1_000 * hunger("oats") + 150 * 500 / 1_000 * hunger("barley");
        assert!(expected > 0);
        assert_eq!(yield_with(&rules, crops), dairy_only + expected);
        // A method with no levels adds nothing, whatever its suitability.
        assert_eq!(
            yield_with(&rules, |farm| {
                farm.method_suitability[1][index_of(&rules, "white_fish")] = 5_000;
            }),
            dairy_only
        );
    }

    #[test]
    fn projected_farming_yield_includes_fertility_with_one_floor_per_good_and_method() {
        let mut rules = shipped_rules();
        rules.fertility_reference_pm = 550;
        let oats_hunger = rules.goods[index_of(&rules, "oats")].kcal;
        grow(&mut rules, "pasture", &[("oats", 1_000, 1_000)]);

        let mut place = fixture(&rules);
        place.buildings[0].levels = 1;
        place.buildings[0].method_levels = vec![1, 0];
        place.buildings[0].level_records = vec![field(0, "pasture", false)].into();
        place.buildings[0].herds = vec![0, 0, 0];
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            1_500 * oats_hunger
        );
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(275)),
            500 * oats_hunger
        );
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(551)),
            1_001 * oats_hunger
        );
        assert_eq!(yield_with_fertility(&rules, place.clone(), Some(0)), 0);
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), None),
            1_000 * oats_hunger,
            "missing land uses the reference fertility"
        );

        // The annual × suitability × quality expression is floored once, rather than before quality is applied.
        grow(&mut rules, "pasture", &[("oats", 1, 999)]);
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            oats_hunger,
            "floor once: 1 × 999 × 825 ÷ (1000 × 550) = 1"
        );

        // Sea output keeps its suitability-only rule; cow_milk stays tied to the herd at either quality.
        grow(&mut rules, "pasture", &[("oats", 1_000, 1_000)]);
        let farm_rule = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists");
        farm_rule.methods[1].resource = "sea".to_owned();
        farm_rule.methods[1].annual_output = BTreeMap::from([("oats".to_owned(), 1_000)]);
        place.buildings[0].method_levels = vec![1, 1];
        place.buildings[0].method_suitability[1][index_of(&rules, "oats")] = 1_000;
        place.buildings[0].herds[0] = 12;
        let unchanged = 1_000 * oats_hunger;
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            1_500 * oats_hunger + unchanged
        );
        assert_eq!(
            yield_with_fertility(&rules, place, Some(275)),
            500 * oats_hunger + unchanged
        );
    }

    #[test]
    fn each_field_yields_by_its_own_ground_and_a_paused_one_nothing() {
        let mut rules = shipped_rules();
        rules.fertility_reference_pm = 550;
        let mut place = fixture(&rules);
        place.buildings[0].level_records = vec![
            field(0, "pasture", false),
            field(1, "bog", false),
            field(2, "pasture", true),
        ]
        .into();
        let land = LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 10), ("bog".to_owned(), 20)]),
            fertility_pm: BTreeMap::from([
                ("pasture".to_owned(), 6_000),
                ("bog".to_owned(), 6_000),
            ]),
            fertile_cells: 30,
            fertile_cells_by_terrain: BTreeMap::from([
                ("pasture".to_owned(), 10),
                ("bog".to_owned(), 20),
            ]),
            ..Default::default()
        };
        let quality = ck_economy::FarmlandQuality::of(&land).unwrap();
        // The amount × (0.7 × 600 + 0.5 × 300) / 550, floored once: five units make 3.8 + 1.3 = 5.1.
        for (annual, units) in [(5_500, 5_700), (5, 5)] {
            grow(&mut rules, "pasture", &[("oats", annual, 700)]);
            grow(&mut rules, "bog", &[("oats", annual, 500)]);
            let kcal = rules.goods[index_of(&rules, "oats")].kcal;
            assert_eq!(
                projected_yield(&rules, &place.buildings[0], &quality, test_date()),
                units * kcal
            );
        }
    }

    #[test]
    fn fertility_changes_the_relative_yield_map_colours() {
        let mut rules = shipped_rules();
        grow(&mut rules, "pasture", &[("oats", 1_000, 1_000)]);
        let mut rich = fixture(&rules);
        rich.id = "rich".to_owned();
        rich.buildings[0].levels = 1;
        rich.buildings[0].method_levels = vec![1, 0];
        rich.buildings[0].herds = vec![0, 0, 0];
        rich.buildings[0].level_records = vec![field(0, "pasture", false)].into();
        let mut poor = rich.clone();
        poor.id = "poor".to_owned();
        let land = BTreeMap::from([
            (
                "rich".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 825)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            ),
            (
                "poor".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 275)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            ),
        ]);
        let view = build_with_land(
            Some(&rules),
            &EconomyState {
                supper: ck_economy::SupperState::default(),
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                culture_samples: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                opening_peasant_reservations: ck_economy::OpeningPeasantReservations::default(),
                places: vec![rich, poor],
                trade: TradeCounters::default(),
            },
            &["rich".to_owned(), "poor".to_owned()],
            &land,
            test_date(),
        );
        assert_eq!(view.yield_values(), [1000, 0]);
    }

    #[test]
    fn herds_without_milking_do_not_add_projected_food() {
        let rules = shipped_rules();
        for herds in [vec![1, 0, 0, 0], vec![10, 18, 15, 0], vec![0, 18, 15, 0]] {
            assert_eq!(yield_with(&rules, |farm| farm.herds.clone_from(&herds)), 0);
        }
    }

    #[test]
    fn meat_does_not_count_toward_the_yield() {
        let rules = shipped_rules();
        let base = yield_with(&rules, |_| {});
        for meat in ["beef", "pork", "mutton"] {
            assert!(
                rules.goods[index_of(&rules, meat)].kcal > 0,
                "{meat} is food"
            );
            // A method's output of the meat at any suitability adds nothing.
            assert_eq!(
                yield_with(&rules, |farm| {
                    farm.method_suitability[0][index_of(&rules, meat)] = 3_000;
                }),
                base,
                "{meat}"
            );
        }
        assert_eq!(
            yield_with(&rules, |farm| farm.herds = vec![27, 1_000, 1_000]),
            base,
            "pigs and sheep, the meat herds, add nothing"
        );
    }

    #[test]
    fn the_shipped_start_builds_a_view_for_every_ireland_place_without_overflow() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = crate::testing::shared_shipped_economy(0);
        let rules = shipped_rules();
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let view = build(Some(&rules), &state, &ids, test_date());
        assert_eq!(view.places.len(), 125);
        assert!(view.places.iter().any(|place| place.workers > 0));
        // The map modes: a value for every place, the stockpile ones on the ramp, and a spread of yields across the map.
        let stockpile = view.stockpile_values();
        let yields = view.yield_values();
        assert_eq!((stockpile.len(), yields.len()), (125, 125));
        assert!(
            stockpile
                .iter()
                .all(|value| *value <= 1000 || *value == ck_map::MODE_UNCOLOURED)
        );
        assert!(
            yields
                .iter()
                .all(|value| *value <= 1000 || *value == ck_map::MODE_UNCOLOURED)
        );
        assert!(
            yields.contains(&0) && yields.contains(&1000),
            "the least and the most yield are the ends of the ramp"
        );
        for place in &view.places {
            assert!(
                place.storage_used_ml <= place.storage_capacity_ml,
                "{}: the start fits its stores ({} > {})",
                place.id,
                place.storage_used_ml,
                place.storage_capacity_ml
            );
            for pop in &place.pops {
                assert!(
                    pop.unemployed <= pop.workers,
                    "{}: unemployed never exceed workers",
                    place.id
                );
            }
        }
    }

    /// The culture windows' data (CK-463) from the shipped start: every culture of the registry, its people and places, the opening's
    /// sample, the goods dated at the opening (prehistoric, or the isles' wine at 450 from the data), and the target from the sample.
    #[test]
    fn the_shipped_start_gives_each_culture_its_goods_dates_and_sample() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = crate::testing::shared_shipped_economy(0);
        let rules = shipped_rules();
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let view = build(Some(&rules), &state, &ids, test_date());
        assert_eq!(view.cultures.len(), rules.peoples.cultures.len());
        let ulaid = view
            .cultures
            .iter()
            .find(|culture| culture.id == "ulaid")
            .expect("the Ulaid have a window");
        assert_eq!(ulaid.superculture, "isles");
        assert!(ulaid.people > 0 && ulaid.places > 0);
        assert_eq!(
            ulaid.sample.0, ulaid.people,
            "the opening's sample is the people at the start"
        );
        assert_eq!(ulaid.goods.len(), rules.goods.len());
        let good = |id: &str| ulaid.goods.iter().find(|good| good.good == id).unwrap();
        assert!(good("oats").known);
        let oats = good("oats")
            .arrival
            .as_ref()
            .expect("a known good has an arrival");
        assert_eq!((oats.year, oats.source), (None, "start"));
        let wine = good("wine").arrival.as_ref().expect("wine is dated");
        assert_eq!((wine.year, wine.source), (Some(450), "start_by_data"));
        assert!(!good("oats").category_path.is_empty());
        assert_eq!(
            good("oats").category_path.len(),
            good("oats").path_ranks.len()
        );
        let learn = rules
            .goods
            .iter()
            .find(|good| good.id == "oats")
            .unwrap()
            .learn_pm;
        assert_eq!(
            u128::from(good("oats").target_units),
            (u128::from(ulaid.sample.0) * u128::from(learn)).div_ceil(1000)
        );
        assert!(ulaid.goods.iter().all(|good| good.comparison.is_none()));
        assert_eq!((ulaid.floor_pm, ulaid.ceiling_pm), (250, 2000));

        let start = Date {
            year: scenario.start.year,
            month: scenario.start.month,
            day: scenario.start.day,
            hour: scenario.start.hour,
        };
        assert_opening_food_and_estate_lock(&rules, &state, &ids, start);
    }

    fn assert_opening_food_and_estate_lock(
        rules: &Rules,
        state: &EconomyState,
        ids: &[String],
        start: Date,
    ) {
        // Scenario opening view computes live food-for-the-year coverage from household_burn and
        // held stocks before the first noon meal, and attaches previous-month anchors cleanly.
        let mut view = build(Some(rules), state, ids, start);
        view.mark_seeded_opening_month((start.year, start.month));
        let populated = view
            .places
            .iter()
            .find(|place| !place.pops.is_empty())
            .expect("shipped start has populated places");
        let place_id = populated.id.clone();
        let pop_id = populated.pops[0].id;
        assert!(populated.sustainability_pm.is_some());
        assert_eq!(
            populated.sustainability_pm,
            populated.food_summary.live.coverage_now_pm
        );
        assert!(!populated.food_summary.meal_recorded);
        assert_eq!(populated.food_summary.no_meal_reason, Some("opening"));
        assert!(populated.food_summary.burn_kcal > 0);
        assert_eq!(populated.food_year.len(), 12);
        assert!(populated.pops[0].food_energy.sustainability_pm.is_some());
        assert!(!populated.pops[0].food_energy.meal_recorded);
        assert_eq!(populated.pops[0].food_energy.year.len(), 12);

        let snapshot = super::super::history::FoodYearSnapshot {
            year: 768,
            month: 10,
            places: std::collections::HashMap::from([(place_id.clone(), 910)]),
            pops: std::collections::HashMap::from([(pop_id, 845)]),
        };
        view.apply_previous_food_year(&snapshot);
        let updated = view.place(&place_id).unwrap();
        assert_eq!(updated.food_summary.previous_sustainability_pm, Some(910));
        assert_eq!(updated.food_summary.previous_month, Some((768, 10)));
        assert_eq!(
            updated.pops[0].food_energy.previous_sustainability_pm,
            Some(845)
        );
        assert_eq!(updated.pops[0].food_energy.previous_month, Some((768, 10)));

        // Month-label close boundary: on Jan 1 before noon, closed counters belong to Nov 768; after noon, Dec 768.
        let jan1_pre = Date {
            year: 769,
            month: 1,
            day: 1,
            hour: 6,
        };
        let jan1_post = Date {
            year: 769,
            month: 1,
            day: 1,
            hour: 13,
        };
        assert_eq!(month_date_for(true, jan1_pre), Some((768, 11)));
        assert_eq!(month_date_for(true, jan1_post), Some((768, 12)));
        // Before the first noon rollover (Nov 1 06:00), unclosed opening buckets belong to the
        // scenario opening month (Oct 768), not the new calendar month (Nov 768).
        let nov1_pre = Date {
            year: 768,
            month: 11,
            day: 1,
            hour: 6,
        };
        let mut pre_rollover = build(
            Some(rules),
            state,
            std::slice::from_ref(&place_id),
            nov1_pre,
        );
        pre_rollover.mark_seeded_opening_month((768, 10));
        let pre_place = pre_rollover.place(&place_id).unwrap();
        assert!(!pre_place.food_summary.month_closed);
        assert_eq!(pre_place.food_summary.month_date, Some((768, 10)));
        assert!(!pre_place.pops[0].food_energy.month_closed);
        assert_eq!(pre_place.pops[0].food_energy.month_date, Some((768, 10)));
        assert!(pre_place.pops[0].food_energy.month_includes_seed);

        // Estate-locked opening supply: food_energy_view reads `food_supply` (with estate locks applied), not raw `place`.
        let locked_place = state.places.iter().find(|p| p.id == place_id).unwrap();
        let raw_held = updated.pops[0].food_energy.live.held_kcal;
        let mut reduced_supply = locked_place.clone();
        reduced_supply.pops[0].stock.fill(0);
        reduced_supply.pops[0].consumption.pantry_kcal.fill(0);
        for building in &mut reduced_supply.buildings {
            building.stock.fill(0);
            if let Some(accounts) = &mut building.storehouse_accounts {
                accounts.communal.fill(0);
                for pop_account in &mut accounts.pops {
                    pop_account.fill(0);
                }
            }
        }
        let ctx = ContractContext::new(state);
        let locked_view = place_view(
            rules,
            locked_place,
            &reduced_supply,
            &ctx,
            None,
            Moment::of(state, start),
            None,
        );
        assert!(raw_held > Some(0), "shipped opening pop holds food");
        assert_eq!(
            locked_view.pops[0].food_energy.live.held_kcal,
            Some(0),
            "opening holdings read estate-adjusted food_supply"
        );
    }

    #[test]
    fn food_figures_follow_a_household_through_its_life_and_a_save() {
        let (rules, moments) = ck_economy::fixtures::household_meal_life();
        // Why there is no supper, then why there are no needs, for the household and the newcomer; `None` is recorded.
        let absent = Some("not_recorded");
        let expected = [
            ("opening", Some("opening"), Some("opening"), None),
            ("first noon", Some("opening"), None, None),
            ("first supper", None, None, None),
            ("formed", None, None, Some((absent, absent))),
            ("away", Some("nobody_home"), None, Some((None, absent))),
            ("back", absent, None, Some((None, absent))),
            ("fed again", None, None, Some((None, None))),
        ];
        let mut parts = None;
        assert_eq!(moments.len(), expected.len());
        for (moment, (name, reason, no_needs, newcomer)) in moments.iter().zip(expected) {
            assert_eq!(moment.name, name);
            let of = |state: &EconomyState| {
                build(Some(&rules), state, &["home".to_owned()], moment.date)
                    .places
                    .remove(0)
            };
            let place = of(&moment.state);
            let food = &place.pops[0].food_energy;
            assert_eq!(food.no_meal_reason, reason, "{name}");
            assert_eq!(food.meal_recorded, reason.is_none(), "{name}");
            assert_eq!(food.counted_at, Some(moment.date));
            assert_eq!(food.supper_at.is_some(), food.meal_recorded, "{name}");
            assert!(
                food.supper_at
                    .is_none_or(|at| at.hour == 18 && at < moment.date)
            );
            assert!(
                !food.live.failed && !place.food_summary.live.failed,
                "{name}"
            );
            let home = reason != Some("nobody_home");
            assert_eq!(food.burn_kcal > 0, home, "{name}");
            assert_eq!(food.sustainability_pm.is_some(), home, "{name}");
            assert_eq!(food.live.coverage_now_pm.is_some(), home, "{name}");
            assert_eq!(food.year.len(), if home { 12 } else { 0 }, "{name}");
            if !food.meal_recorded {
                assert_eq!(food.sustainability_pm, food.live.coverage_now_pm, "{name}");
            }
            assert_eq!(
                place.pops.get(3).map(|pop| {
                    let food = &pop.food_energy;
                    assert_eq!(food.needs_recorded, food.no_needs_reason.is_none());
                    (food.no_meal_reason, food.no_needs_reason)
                }),
                newcomer,
                "{name}: the newcomer"
            );
            assert_eq!(food.no_needs_reason, no_needs, "{name}");
            assert_eq!(food.needs_recorded, no_needs.is_none(), "{name}");
            // The first noon was the last one the household was at home for, so its parts stay through the trip.
            let now = (food.necessity_parts_pm, food.nicety_parts_pm);
            if name == "first noon" {
                parts = Some(now);
            } else if ["formed", "away", "back"].contains(&name) {
                assert_eq!(parts, Some(now), "{name}");
            }
            // Two other households are always at home, so the place is recorded from the first supper on.
            let opening = reason == Some("opening");
            assert_eq!(place.food_summary.meal_recorded, !opening, "{name}");
            assert_eq!(
                place.food_summary.no_meal_reason,
                opening.then_some("opening"),
                "{name}"
            );
            if opening {
                assert_eq!(
                    place.sustainability_pm,
                    place.food_summary.live.coverage_now_pm
                );
            }

            let mut loaded = EconomyState::from_bytes(&moment.state.to_bytes().unwrap()).unwrap();
            ck_economy::rehydrate_market_prices(&rules, &mut loaded).unwrap();
            let loaded = of(&loaded);
            assert_eq!(loaded.sustainability_pm, place.sustainability_pm, "{name}");
            assert_eq!(loaded.food_summary, place.food_summary, "{name}");
            assert_eq!(loaded.food_year, place.food_year, "{name}");
            for (after, before) in loaded.pops.iter().zip(&place.pops) {
                assert_eq!(after.food_energy, before.food_energy, "{name}");
            }
        }
    }

    /// Households of one man who burns exactly 1,000 kcal a day, each with a pantry and the year it expects in and out.
    fn men_of_a_thousand_kcal(households: &[(u64, u64, u64)]) -> (Rules, PlaceState) {
        let mut rules = ck_economy::fixtures::rules();
        rules.food_energy.basal_pm = 1000;
        rules.food_energy.basal[1][0] = [0, 1000];
        rules.food_energy.nonjob_activity_half_met[1] = 2;
        let oats = index_of(&rules, "oats");
        let mut place = ck_economy::fixtures::place(&rules, households.len());
        for (pop, &(held, received, paid)) in place.pops.iter_mut().zip(households) {
            pop.cells = ck_economy::population::Population::default();
            pop.cells.men.adults = 1;
            (pop.workers, pop.dependents) = (1, 0);
            pop.consumption.pantry_kcal[oats] = held;
            pop.consumption.food_history = ck_economy::food_energy::FoodHistory::seeded(received);
            pop.consumption.food_out_history = ck_economy::food_energy::FoodHistory::seeded(paid);
        }
        for index in 0..households.len() {
            assert_eq!(
                ck_economy::food_energy::household_burn(&rules, &place, index).map(|b| b.total),
                Some(1000)
            );
        }
        (rules, place)
    }

    fn ate(pop: &mut PopState, score_millionths: u128) {
        pop.consumption.last_food_burn = 1000;
        pop.consumption.last_food_eaten = 1000;
        pop.consumption.sustainability = Some(score_millionths);
    }

    #[test]
    fn place_food_adds_up_each_household_and_keeps_the_last_supper_apart() {
        // The last supper's headline and the food counted now are two figures.
        // It is 2 January: with even food the leanest day is the last of the view, 395 days on.
        let (rules, mut place) = men_of_a_thousand_kcal(&[(100_000, 216_000, 0)]);
        ate(&mut place.pops[0], 1_140_000);
        let before = view_for_place(&rules, place.clone());
        assert_eq!(before.sustainability_pm, Some(1140));
        assert_eq!(before.pops[0].food_energy.sustainability_pm, Some(1140));
        assert_eq!(
            before.pops[0].food_energy.live.coverage_now_pm,
            Some(800),
            "316,000 of 395,000"
        );
        assert_eq!(before.food_summary.live, before.pops[0].food_energy.live);
        place.pops[0].consumption.food_history.advance_month();
        let after = view_for_place(&rules, place);
        assert_eq!(after.pops[0].food_energy.sustainability_pm, Some(1140));
        // January turned without its food, so that its 18,000 are still to come this month.
        assert_eq!(after.pops[0].food_energy.live.coverage_now_pm, Some(845));

        // One household with a recorded supper and one without: the headline is the first's alone, the live amounts both's.
        let (rules, mut place) = men_of_a_thousand_kcal(&[(395_000, 0, 0), (79_000, 0, 0)]);
        ate(&mut place.pops[0], 1_000_000);
        let mixed = view_for_place(&rules, place);
        assert_eq!(mixed.sustainability_pm, Some(1000));
        assert_eq!(mixed.food_summary.meal_burn_kcal, 1000);
        assert_eq!(mixed.food_summary.eaten_kcal, 1000);
        assert_eq!(mixed.food_summary.burn_kcal, 2000);
        assert_eq!(mixed.food_summary.live.held_kcal, Some(474_000));
        assert_eq!(mixed.food_summary.live.need_kcal, Some(790_000));
        assert_eq!(mixed.food_summary.live.coverage_now_pm, Some(600));
        assert_eq!(mixed.pops[1].food_energy.sustainability_pm, Some(200));

        // One household's shortfall is never paid from the other's store. It pays out 30,000 on each month after this one, so its
        // leanest day is the last of February, 58 days on.
        let (rules, place) = men_of_a_thousand_kcal(&[(10_000, 0, 360_000), (395_000, 0, 0)]);
        let of = |score: Option<u128>, break_pantry: bool| {
            let mut place = place.clone();
            for pop in &mut place.pops {
                if let Some(score) = score {
                    ate(pop, score);
                }
            }
            if break_pantry {
                place.pops[0].consumption.pantry_kcal.truncate(3);
            }
            view_for_place(&rules, place)
        };
        let estimate = of(None, false);
        let alone = |index: usize| estimate.pops[index].food_energy.live;
        assert_eq!(
            (alone(0).coverage_now_pm, alone(0).shortfall_kcal),
            (Some(0), Some(20_000))
        );
        assert_eq!(
            (alone(1).coverage_now_pm, alone(1).shortfall_kcal),
            (Some(1000), Some(0))
        );
        let recorded = of(Some(700_000), false);
        for (view, headline) in [(&estimate, 500), (&recorded, 700)] {
            let live = view.food_summary.live;
            assert_eq!(view.sustainability_pm, Some(headline));
            assert_eq!(live.coverage_now_pm, Some(500));
            assert_eq!(live.need_kcal, Some(58_000 + 395_000));
            assert_eq!(live.held_kcal, Some(405_000));
            assert_eq!(live.net_expected_kcal, Some(-30_000));
            assert_eq!(live.expected_out_kcal, Some(30_000));
            assert_eq!(live.shortfall_kcal, Some(20_000));
        }

        // A lookup that fails leaves the place without a live figure, never with one that left a household out.
        for (score, headline) in [(None, None), (Some(700_000), Some(700))] {
            let failed = of(score, true);
            assert_eq!(failed.sustainability_pm, headline);
            assert_eq!(failed.food_summary.live, LiveFoodView::FAILED);
            assert_eq!(failed.food_summary.burn_kcal, 0);
            assert!(failed.food_year.is_empty());
            let (broken, whole) = (&failed.pops[0].food_energy, &failed.pops[1].food_energy);
            assert_eq!(broken.live, LiveFoodView::FAILED);
            assert!(broken.year.is_empty());
            assert_eq!(broken.sustainability_pm, headline);
            assert_eq!(whole.live.coverage_now_pm, Some(1000));
            assert_eq!(whole.year.len(), 12);
        }

        // Past 64 bits together, for stores and for burns, nothing is clipped and nothing fails.
        let [stores, burns] = places_past_64_bits();
        let live = stores.food_summary.live;
        let held = u128::from(u64::MAX) * 2;
        assert_eq!(live.held_kcal, Some(held));
        assert_eq!(
            live.coverage_now_pm,
            Some((held * 1_000_000 + 395_000) / 790_000 / 1000)
        );
        assert_eq!(stores.sustainability_pm, live.coverage_now_pm);
        let food = &burns.food_summary;
        assert_eq!(food.burn_kcal, 20_000_000_000_000_000_000);
        assert_eq!(food.meal_burn_kcal, food.burn_kcal);
        assert!(!food.live.failed);
        assert_eq!(food.live.held_kcal, Some(0));
        assert_eq!(food.live.coverage_now_pm, Some(0));
        assert_eq!(burns.sustainability_pm, Some(700), "the saved headline");
    }

    /// Two estimated households whose stores, and two recorded ones whose burns, are more together than 64 bits hold.
    pub(crate) fn places_past_64_bits() -> [PlaceView; 2] {
        let (rules, stores) = men_of_a_thousand_kcal(&[(u64::MAX, 0, 0), (u64::MAX, 0, 0)]);
        let (_, mut burns) = men_of_a_thousand_kcal(&[(0, 0, 0), (0, 0, 0)]);
        for pop in &mut burns.pops {
            ate(pop, 700_000);
            pop.consumption.last_food_burn = 10_000_000_000_000_000_000;
            pop.consumption.last_food_eaten = 10_000_000_000_000_000_000;
        }
        [stores, burns].map(|place| view_for_place(&rules, place))
    }

    #[test]
    fn serialized_economy_rebuilds_the_same_field_for_field_housing_view() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = crate::testing::shared_shipped_economy(0);
        let rules = shipped_rules();
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();

        let view_at_save = build(Some(&rules), &state, &ids, test_date());
        let bytes = state.to_bytes().expect("the economy state serializes");
        let mut loaded = EconomyState::from_bytes(&bytes).expect("the economy state loads");
        ck_economy::rehydrate_market_prices(&rules, &mut loaded).unwrap();
        assert_eq!(loaded, state, "saved counters and carries are unchanged");
        assert_eq!(
            build(Some(&rules), &loaded, &ids, test_date()),
            view_at_save,
            "a loaded state's derived housing fields match the view at the save boundary"
        );
    }
    /// CK-459 review 1 (P2): the heavy figure names the weight of the heaviest obese adult cell, and is inclusive at 125%.
    #[test]
    fn the_obese_figure_names_the_cell_weight_and_holds_at_exactly_125_per_cent() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        place.pops[0].cells.men.adults = 1;
        let pop = &mut place.pops[0];
        let baseline =
            ck_economy::body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
        pop.cell_weights.grams = (baseline * 5 + 3) / 4;
        let at = body_view(&rules, &place.pops[0]);
        assert!(
            at.obese && at.obese_pm == 1250,
            "obese at exactly 125%: {at:?}"
        );
        let pop = &mut place.pops[0];
        pop.cell_weights.grams = (baseline * 5) / 4 - 1;
        let below = body_view(&rules, &place.pops[0]);
        assert!(
            !below.obese && below.obese_pm == 0,
            "not obese just below: {below:?}"
        );
        let pop = &mut place.pops[0];
        pop.cell_weights.grams = (baseline * 137 + 99) / 100;
        assert_eq!(body_view(&rules, &place.pops[0]).obese_pm, 1370);
    }

    /// A pop of one man and one woman of 170 and 158 cm and strengths 10 and 8 by inheritance, with the man `gap_units` from his.
    fn health_body_pop(
        rules: &Rules,
        childhood: ck_economy::body::ChildhoodRecord,
        gap_units: i64,
    ) -> PopState {
        let mut pop = fixture(rules).pops.remove(0);
        pop.cells.men.adults = 1;
        pop.cells.women.adults = 1;
        pop.genetics.mean[..3].copy_from_slice(&[170_000, 70_000, 10_000]);
        pop.cell_weights =
            ck_economy::weight::CellWeights::at_genetics(rules, &pop.genetics).unwrap();
        pop.cell_weights.childhood = childhood;
        pop.cell_weights.strength_units += gap_units;
        pop
    }

    /// B12: a pop saves only the man's strength, so the women's is their own baseline plus his gap.
    #[test]
    fn health_body_shows_the_women_the_pops_gap_from_their_own_baseline() {
        use ck_economy::{body::ChildhoodRecord, weight::STRENGTH_UNITS};
        let rules = shipped_rules();
        let shown = |gap_milli: i64| {
            let pop = health_body_pop(
                &rules,
                ChildhoodRecord::default(),
                gap_milli * STRENGTH_UNITS,
            );
            let view = body_view(&rules, &pop);
            assert_eq!(view.strength_base_milli, [10_000, 8_000]);
            view.strength_milli
        };
        let cells = |man: i64, woman: i64| [0, 0, 0, 0, man, woman, man, woman, man, woman];
        assert_eq!(shown(0), cells(10_000, 8_000), "at the baseline");
        assert_eq!(shown(1_500), cells(11_500, 9_500), "raised");
        assert_eq!(shown(-3_000), cells(7_000, 5_000), "lowered");
        assert_eq!(shown(-8_000), cells(2_000, 1_000), "held to the scale");
    }

    /// B13: tall is 1 cm (10 mm) over the inherited height, and strong is a point over the sex's own baseline.
    #[test]
    fn health_body_is_tall_and_strong_from_both_thresholds() {
        use ck_economy::{body::ChildhoodRecord, weight::STRENGTH_UNITS};
        let rules = shipped_rules();
        let strong = rules.body.strong_milli * STRENGTH_UNITS;
        // Food and protein parts whose height offsets are 1,000 and 900 thousandths of a centimetre.
        let (tall, short) = (
            ChildhoodRecord::seeded(900, 170),
            ChildhoodRecord::seeded(930, 120),
        );
        for (childhood, gap_units, millimetres, expected) in [
            (tall, strong, 10, true),
            (short, strong, 9, false),
            (tall, strong - 1, 10, false),
        ] {
            let view = body_view(&rules, &health_body_pop(&rules, childhood, gap_units));
            assert_eq!(view.height_base_mm, [1_700, 1_580]);
            assert_eq!(
                [view.height_mm[4], view.height_mm[5]],
                [1_700 + millimetres, 1_580 + millimetres]
            );
            assert_eq!(
                view.tall_and_strong, expected,
                "{millimetres} mm over and {gap_units} units over: {view:?}"
            );
        }
    }

    #[test]
    fn demographic_view_counts_clothing_days_against_the_need_by_age() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        // The fixture stores no clothing goods, so the opened balance is the whole holding.
        let mut days = |[infants, children, adults]: [u64; 3], held: u64| {
            let pop = &mut place.pops[0];
            pop.cells = ck_economy::population::Population::default();
            pop.cells.women.infants = infants;
            pop.cells.men.children = children;
            pop.cells.women.adults = adults;
            pop.workers = pop.cells.workers();
            pop.dependents = pop.cells.dependents();
            pop.clothing_state.balance_tenths = held;
            let view = demographic_view(&rules, &place, 0, None);
            assert_eq!(view.clothing_tenths, held);
            view.clothing_days
        };
        // 10 infants, 30 children and 60 adults need 30 + 180 + 600 tenths a day.
        let year = 810 * 365;
        assert_eq!(days([10, 30, 60], year), Some(365));
        assert_eq!(days([10, 30, 60], year - 1), Some(364));
        assert_eq!(days([0, 0, 100], year), Some(295));
        assert_eq!(days([0, 0, 0], year), None);
    }

    #[test]
    fn demographic_view_includes_away_disease_members_and_months() {
        use ck_economy::{
            Hands, Job, JobKind,
            away::AwayRow,
            disease::{DiseaseCell, DiseaseTrack},
            population::Sex,
        };
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let mut track = DiseaseTrack {
            introduction_ppm: 450_000,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        };
        track.cells[0] = DiseaseCell::new(0, 3, 4);
        place.pops[0]
            .disease_state
            .diseases
            .insert("measles".into(), track);
        place.pops[0].demography.prepare_month(768, 10);
        place.pops[0].demography.death("measles", Sex::Man);
        place.pops[0].demography.prepare_month(768, 11);
        place.trade.jobs.push(Job {
            number: 1,
            pop: 0,
            kind: JobKind::Held { origin: vec![] },
            made: 0,
            need_goods: vec![],
            need_animals: vec![],
            stock: vec![],
            animals: vec![],
            fleece: BTreeMap::new(),
            conditions: ck_economy::herd_condition::Conditions::default(),
            hands: Some(Hands {
                pop: 0,
                count: 3,
                by_building: vec![],
                rows: vec![AwayRow {
                    building: None,
                    job: None,
                    sex: Sex::Man,
                    count: 3,
                    flagged: 0,
                    disease: BTreeMap::from([("measles".into(), [0, 1, 2])]),
                    conditions: BTreeMap::new(),
                    plague: [3, 0, 0, 0],
                }],
                started: 0,
                done: 10,
                paid: vec![],
            }),
            given_up: None,
        });
        let view = demographic_view(&rules, &place, 0, None);
        let measles = view
            .diseases
            .iter()
            .find(|row| row.id == "measles")
            .unwrap();
        assert_eq!(
            (measles.sick, measles.immune, measles.introduction_ppm),
            (4, 6, 450_000)
        );
        assert_eq!(view.open_month, Some(768 * 12 + 11));
        assert_eq!(view.months[0].deaths["measles"].men, 1);

        place.pops[0].cells.men.adults = 50;
        place.pops[0].cells.women.adults = 30;
        place.buildings[0].employment[0].sex_jobs = BTreeMap::from([(
            "peasant_labour".into(),
            ck_economy::SexCounts { men: 25, women: 0 },
        )]);
        let mut named = ck_economy::population::Population::default();
        named.men.adults = 4;
        let pop = &view_with_named(&rules, place, Some(named)).pops[0];
        assert_eq!(
            (
                [pop.employed, pop.unemployed, pop.characters, pop.away],
                pop.employed + pop.unemployed + pop.characters + pop.away,
            ),
            ([25, 48, 4, 3], pop.workers)
        );
    }
}
