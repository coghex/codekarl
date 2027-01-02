//! Building records.

use super::{
    BTreeMap, BuildingForm, Canonical, CanonicalError, DataError, Employment, Good, PlannedMove,
    Reader, Rules, bigint, building_condition, daily_rounding, derive_level_sums, encode_length,
    is_craft_workshop, missing_data, ore_claims, population, spoilage, upkeep, workshop_earnings,
};

/// Completed paydays at which a level is mature: it earns its seasonal goods in full.
pub const MATURE_PAYDAYS: u8 = 13;

/// One level of a producing building: the method it works by, the ground it stands on and its completed paydays.
///
/// A level cut at the start has no record, and a storehouse's levels (kinds of storage) have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelRecord {
    /// Local and outside ore assigned for the life of this level.
    pub ore_claim: Option<ore_claims::SavedOreClaim>,
    /// Per-mille carrying factor, verified against the claim on load: the part of a full level's yield that this one makes.
    pub ore_factor_pm: u16,
    /// The mean weight of its cells by their distance, in per-mille. Only a level held by its boat has a lesser factor (CK-740).
    pub weight_pm: u16,
    /// The kind of the boat that a level cutting across the water holds while it stands (CK-740). It is no pop's vehicle and has
    /// no number.
    pub boat: Option<u32>,
    /// That boat's wear (CK-741); nothing for a level without one.
    pub boat_wear: crate::state_records::work::BoatWear,
    /// Whether production on this standing level is paused.
    pub paused: bool,
    /// The level's place in the order the start placed the building's levels, from 0. It never changes.
    pub number: u32,
    /// Index of the method in the building definition's methods.
    pub method: u32,
    /// The terrain the level stands on: a land terrain for a usable-land method, forest for a forest method, bog for a bog method
    /// and nothing for a sea method.
    pub ground: Option<String>,
    /// Paydays completed on this method without a break, from 0 to [`MATURE_PAYDAYS`].
    pub paydays: u8,
    /// Completed paydays saved when a growing level pauses.
    pub paydays_at_pause: Option<u8>,
    /// Year and month when a growing level paused.
    pub paused_month: Option<(u16, u8)>,
    /// Unpaid seasonal work, in 144,000ths of a good, keyed by good ID.
    pub unpaid_work: BTreeMap<String, bigint::Big>,
    /// This month's cumulative fractional unpaid-work basis, keyed by good.
    pub unpaid_month: BTreeMap<String, daily_rounding::MonthlyRound>,
    /// Per-class staffed time and scheduled upkeep in the current year.
    pub upkeep_year: BTreeMap<String, upkeep::YearToDate>,
    /// The current month's shearing tools needed and supplied.
    pub shear_month: upkeep::ShearMonth,
    /// The calendar year of the level's last switch of method, and none for a level that has never switched. A level that
    /// switched in a year does not switch again in that year (owner, S6).
    pub last_switch: Option<(u16, u8)>,
    /// The fraction of a unit of each good made of the weight of the grain this level harvests (CK-495: straw) that its paydays left
    /// unmade, exactly, keyed by good ID (a good with no fraction is absent). It is a reduced proper fraction whatever the staffing was
    /// when it arose, so that no harvest rounds it. Each level keeps its own; a level that pauses keeps it and a level that is replaced
    /// loses it.
    pub byproduct_carries: BTreeMap<String, RecipeFraction>,
}

impl LevelRecord {
    /// Whether the level's boat carries less in a year than its cells would give (CK-740).
    #[must_use]
    #[inline]
    pub fn held_by_boat(&self) -> bool {
        self.boat.is_some() && self.ore_factor_pm < self.weight_pm
    }

    /// The places this level has of a job of its method with `places`: no more than its boat can keep busy (CK-740).
    /// Every count of a standing level's places is made here.
    #[must_use]
    #[inline]
    pub fn places_of(&self, places: u16) -> u64 {
        if self.held_by_boat() {
            (u64::from(places) * u64::from(self.ore_factor_pm)).div_ceil(u64::from(self.weight_pm))
        } else {
            u64::from(places)
        }
    }

    /// The places of all jobs of the level's `method`.
    #[must_use]
    #[inline]
    pub fn all_places(&self, method: &crate::Method) -> Option<u64> {
        method.jobs.iter().try_fold(0_u64, |sum, job| {
            sum.checked_add(self.places_of(job.places))
        })
    }
}

/// A non-negative proper fraction, encoded as little-endian numerator and denominator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecipeFraction {
    /// Numerator of the fractional thousandth.
    pub numerator: Vec<u8>,
    /// Positive denominator of the fractional thousandth.
    pub denominator: Vec<u8>,
}

impl Canonical for RecipeFraction {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.numerator.encode(out)?;
        self.denominator.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            numerator: Vec::decode(input)?,
            denominator: Vec::decode(input)?,
        })
    }
}

/// A carcass opened by a method, with its remaining work and output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkInHand {
    /// The animal removed when work began.
    pub species: String,
    /// Remaining work in thousandths of a work-day.
    pub work_milli: u64,
    /// Remaining output in thousandths of each good.
    pub outputs_milli: BTreeMap<String, u64>,
    /// Fractional remainder of a thousandth of a work-day.
    pub work_fraction: Option<RecipeFraction>,
    /// Fractional remainders of thousandths of output units.
    pub output_fractions: BTreeMap<String, RecipeFraction>,
}

impl Canonical for WorkInHand {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.species.encode(out)?;
        self.work_milli.encode(out)?;
        self.outputs_milli.encode(out)?;
        self.work_fraction.encode(out)?;
        self.output_fractions.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            species: String::decode(input)?,
            work_milli: u64::decode(input)?,
            outputs_milli: BTreeMap::decode(input)?,
            work_fraction: Option::decode(input)?,
            output_fractions: BTreeMap::decode(input)?,
        })
    }
}

/// Saved inputs, output fractions and herd state for recipe production.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RecipeState {
    /// Cumulative input rounding by pooled method and physical good for the current month.
    pub monthly_inputs: BTreeMap<u32, BTreeMap<u32, daily_rounding::MonthlyRound>>,
    /// Cumulative output rounding by level number and good for the current month.
    pub monthly_outputs: BTreeMap<u32, BTreeMap<u32, daily_rounding::MonthlyRound>>,
    /// Cumulative container rounding by level number and output good for the current month.
    pub monthly_containers: BTreeMap<u32, BTreeMap<u32, daily_rounding::MonthlyRound>>,
    /// Opened goods, in thousandths of a unit.
    pub pantry_milli: BTreeMap<String, u64>,
    /// Saved per-good spoilage age of opened input milli-units.
    pub pantry_spoilage: spoilage::Ages,
    /// Saved age of an ordinary building's whole stock.
    pub stock_spoilage: spoilage::Ages,
    /// Saved age of a storehouse's communal account.
    pub communal_spoilage: spoilage::Ages,
    /// Saved age of unpaid storehouse fees.
    pub fee_spoilage: spoilage::Ages,
    /// Saved ages of storehouse private accounts, by pop slot.
    pub account_spoilage: BTreeMap<u32, spoilage::Ages>,
    /// Fractions smaller than one thousandth of an opened input unit.
    pub pantry_fractions: BTreeMap<String, RecipeFraction>,
    /// Output fractions in thousandths of a unit.
    pub output_milli: BTreeMap<String, u64>,
    /// Fractions smaller than one thousandth in the output carry.
    pub output_fractions: BTreeMap<String, RecipeFraction>,
    /// Cumulative spoiled recipe output and opened input, in thousandths.
    pub spoiled_milli: BTreeMap<String, u64>,
    /// Fractions smaller than one thousandth in cumulative spoiled quantities.
    pub spoiled_fractions: BTreeMap<String, RecipeFraction>,
    /// Open carcasses, keyed by method.
    pub work_in_hand: BTreeMap<String, WorkInHand>,
    /// Total fleece in twelve-thousandths, keyed by species.
    pub fleece: BTreeMap<String, u64>,
    /// How the building's herds stand, by species (CK-886).
    pub conditions: crate::herd_condition::Conditions,
    /// Culture saved from the opening or the last owner.
    pub culture: Option<String>,
    /// Manure drying at the building (CK-739).
    pub drying: crate::manure::Drying,
    /// Light that a church has opened and its lamps have not burned (CK-801).
    pub church_light: u64,
    /// The fresh food that the hungry ate out of the building's own store since the last pass of spoilage (CK-832).
    pub eaten_early: spoilage::eaten_early::EatenEarly,
    /// Opened feed, by whose it is (CK-887).
    pub open_feed: crate::stored_feed::OpenHere,
    /// What the building makes to order, and what it has begun of it (CK-877).
    pub to_order: crate::ToOrder,
    /// Room a workshop holds for the main goods of the morning's plan, in whole units by good, until they are delivered
    /// (CK-657). It lives within one day and is not saved.
    pub held_room: BTreeMap<u32, u64>,
    /// The fuel a method with `fuel_after_homes` may still burn, in thousandths by good (CK-809). None until the homes' heat has
    /// been looked at, and then such a method stands still. It lives within one day, or one look ahead, and is not saved.
    pub spare_fuel: Option<crate::state_records::fuel::SpareFuel>,
    /// The building's daily free tallow allowance above owning homes' and church's light reserve, in thousandths (CK-820).
    pub spare_tallow: Option<crate::state_records::fuel::SpareTallow>,
    /// The morning's answer, kept for the looks of the same day (CK-809, CK-820). It lives within that day and is not saved.
    pub look_fuel: crate::state_records::fuel::LookFuel,
    /// Units by good that a look of this day may count on buying (CK-790). They live within that day and are not saved.
    pub look_lots: BTreeMap<usize, u64>,
    /// What the animals ate this noon of the owners' free grain, by good and owner (CK-887). It lives within that noon and is not saved.
    pub fed_units: crate::stored_feed::FedUnits,
}

// Held room is no part of the saved state, so it shows only while a day holds some.
impl std::fmt::Debug for RecipeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            monthly_inputs,
            monthly_outputs,
            monthly_containers,
            pantry_milli,
            pantry_spoilage,
            stock_spoilage,
            communal_spoilage,
            fee_spoilage,
            account_spoilage,
            pantry_fractions,
            output_milli,
            output_fractions,
            spoiled_milli,
            spoiled_fractions,
            work_in_hand,
            fleece,
            conditions,
            culture,
            drying,
            church_light,
            eaten_early,
            open_feed,
            to_order,
            held_room,
            spare_fuel,
            spare_tallow,
            look_fuel,
            look_lots,
            fed_units,
        } = self;
        let mut out = f.debug_struct("RecipeState");
        out.field("monthly_inputs", monthly_inputs)
            .field("monthly_outputs", monthly_outputs)
            .field("monthly_containers", monthly_containers)
            .field("pantry_milli", pantry_milli)
            .field("pantry_spoilage", pantry_spoilage)
            .field("stock_spoilage", stock_spoilage)
            .field("communal_spoilage", communal_spoilage)
            .field("fee_spoilage", fee_spoilage)
            .field("account_spoilage", account_spoilage)
            .field("pantry_fractions", pantry_fractions)
            .field("output_milli", output_milli)
            .field("output_fractions", output_fractions)
            .field("spoiled_milli", spoiled_milli)
            .field("spoiled_fractions", spoiled_fractions)
            .field("work_in_hand", work_in_hand)
            .field("fleece", fleece)
            .field("culture", culture);
        if !conditions.is_empty() {
            out.field("conditions", conditions);
        }
        if !drying.is_empty() {
            out.field("drying", drying);
        }
        if *church_light != 0 {
            out.field("church_light", church_light);
        }
        if !eaten_early.is_empty() {
            out.field("eaten_early", eaten_early);
        }
        if !open_feed.is_empty() {
            out.field("open_feed", open_feed);
        }
        if *to_order != crate::ToOrder::default() {
            out.field("to_order", to_order);
        }
        if !held_room.is_empty() {
            out.field("held_room", held_room);
        }
        if let Some(fuel) = spare_fuel {
            out.field("spare_fuel", fuel);
        }
        if let Some(tallow) = spare_tallow {
            out.field("spare_tallow", tallow);
        }
        if *look_fuel != crate::state_records::fuel::LookFuel::NotAsked {
            out.field("look_fuel", look_fuel);
        }
        if !look_lots.is_empty() {
            out.field("look_lots", look_lots);
        }
        if !fed_units.is_empty() {
            out.field("fed_units", fed_units);
        }
        out.finish()
    }
}

impl Canonical for RecipeState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.monthly_inputs.encode(out)?;
        self.monthly_outputs.encode(out)?;
        self.monthly_containers.encode(out)?;
        self.pantry_milli.encode(out)?;
        self.pantry_spoilage.encode(out)?;
        self.stock_spoilage.encode(out)?;
        self.communal_spoilage.encode(out)?;
        self.fee_spoilage.encode(out)?;
        self.account_spoilage.encode(out)?;
        self.pantry_fractions.encode(out)?;
        self.output_milli.encode(out)?;
        self.output_fractions.encode(out)?;
        self.spoiled_milli.encode(out)?;
        self.spoiled_fractions.encode(out)?;
        self.work_in_hand.encode(out)?;
        self.fleece.encode(out)?;
        self.conditions.encode(out)?;
        self.culture.encode(out)?;
        self.drying.encode(out)?;
        self.church_light.encode(out)?;
        self.eaten_early.encode(out)?;
        self.open_feed.encode(out)?;
        self.to_order.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            monthly_inputs: BTreeMap::decode(input)?,
            monthly_outputs: BTreeMap::decode(input)?,
            monthly_containers: BTreeMap::decode(input)?,
            pantry_milli: BTreeMap::decode(input)?,
            pantry_spoilage: spoilage::Ages::decode(input)?,
            stock_spoilage: spoilage::Ages::decode(input)?,
            communal_spoilage: spoilage::Ages::decode(input)?,
            fee_spoilage: spoilage::Ages::decode(input)?,
            account_spoilage: BTreeMap::decode(input)?,
            pantry_fractions: BTreeMap::decode(input)?,
            output_milli: BTreeMap::decode(input)?,
            output_fractions: BTreeMap::decode(input)?,
            spoiled_milli: BTreeMap::decode(input)?,
            spoiled_fractions: BTreeMap::decode(input)?,
            work_in_hand: BTreeMap::decode(input)?,
            fleece: BTreeMap::decode(input)?,
            conditions: crate::herd_condition::Conditions::decode(input)?,
            culture: Option::<String>::decode(input)?,
            drying: crate::manure::Drying::decode(input)?,
            church_light: u64::decode(input)?,
            eaten_early: spoilage::eaten_early::EatenEarly::decode(input)?,
            open_feed: BTreeMap::decode(input)?,
            to_order: crate::ToOrder::decode(input)?,
            held_room: BTreeMap::new(),
            spare_fuel: None,
            spare_tallow: None,
            look_fuel: crate::state_records::fuel::LookFuel::NotAsked,
            look_lots: BTreeMap::new(),
            fed_units: BTreeMap::new(),
        })
    }
}

/// A building in the initial economy state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildingState {
    /// Structural form governing the building’s upkeep and repair.
    pub form: BuildingForm,
    /// Saved condition and its exact fractional carries.
    pub condition: building_condition::StructuralCondition,
    /// The current month's surviving make by good index (CK-519 §8.1).
    pub monthly_make: BTreeMap<u32, u64>,
    /// What the building may still dig by the day, and the days it owes for it (CK-680).
    pub digging: crate::Digging,
    /// Original ownership type and build method for a barn or granary.
    pub storage: Option<StorageIdentity>,
    /// The owner type a lumber camp was placed with (CK-498): `peasant`, `noble` or `religious`. Its owners are the place's pops of
    /// that type; no other building has one.
    pub owner_type: Option<String>,
    /// Saved target-sex hiring carries by job.
    pub hire_carries: BTreeMap<String, population::HireCarry>,
    /// The people of a job who may be called from other work or another place, where the start added levels to a camp by need
    /// (CK-740): above that number, up to its places, it takes only its own place's people without work. It never changes.
    pub fuel_hands: BTreeMap<String, u64>,
    /// Version of the ordered level records, incremented whenever their identities can change.
    pub records_version: u64,
    /// A decision waiting for the next month's payday.
    pub planned_move: Option<PlannedMove>,
    /// Owner shares retained by an unstaffed farm after its last working level pauses, and by a craft workshop from the last
    /// morning that it had workers (CK-657). A workshop keeps the record while people work there, but then they own it.
    pub paused_owners: BTreeMap<u32, u64>,
    /// Whether a paused level went back to work this noon, so that the month's hiring takes the owners' people first (CK-713).
    /// It is not saved, and none outlives the noon.
    pub resumed: bool,
    /// Whether the place's own ground gives a stone and a stick to work with where iron is short (CK-778). It is worked out from
    /// the land, is not saved and does not participate in state equality.
    pub local_tools: crate::LocalTools,
    /// Saved inheriting pop slot.
    pub heir: Option<u32>,
    /// The pop slot that owns an authored workshop (a wright's) nobody was hired to at the opening, until its first hire clears it for
    /// good (CK-495). It is no heir: it is cleared too the day its pop has no people, and a later pop of the slot never revives it.
    pub opening_owner: Option<u32>,
    /// Whether the building currently has no owner.
    pub abandoned: bool,
    /// Building type key.
    pub kind: String,
    /// Total authored levels after resource cuts.
    pub levels: u32,
    /// Capacity units available to producing methods.
    pub units: u32,
    /// Levels per method in method order. For a producing building these are the counts of [`Self::level_records`] by method (a load
    /// refuses a save where they differ); a storehouse's are its kinds of storage.
    pub method_levels: Vec<u32>,
    /// A record for each level of a producing building, in level-number order; empty for a storehouse.
    pub level_records: crate::LevelRecords,
    /// Herd counts in species order.
    pub herds: Vec<u64>,
    /// Employment by pop index.
    pub employment: Vec<Employment>,
    /// Goods stock in rules order.
    pub stock: Vec<u64>,
    /// Storehouse claims in pop order plus the communal account.
    /// Present only for storehouses; inner vectors use goods order.
    pub storehouse_accounts: Option<StorehouseAccounts>,
    /// Fractional seasonal production carries, in method and good order, in twelfths of the old unit (the denominator is twelve
    /// times the old one, so a carry can pass 64 bits).
    pub production_carries: Vec<Vec<u128>>,
    /// Sum of per-level product suitability in per-mille, by method and good, derived from the level records' grounds.
    pub method_suitability: Vec<Vec<u64>>,
    /// Fractional herd births per species, in 1e12ths of an animal.
    pub herd_birth_carries: Vec<u64>,
    /// Fractional herd deaths per species, in 12,000ths of an animal.
    pub herd_death_carries: Vec<u64>,
    /// Fractional `cow_milk` and wool product carries in good order.
    pub herd_product_carries: Vec<u64>,
    /// Saved recipe inputs, carries, work and fleece.
    pub recipe_state: RecipeState,
    /// Sum of per-level grazing suitability in species order, derived from the level records' grounds.
    pub herd_grazing_sums: Vec<u64>,
    /// Committed monthly offers by job id, in thousandths of value.
    pub wage_offers: BTreeMap<String, u64>,
    /// Unpaid earlier wages by creditor pop slot, in thousandths of value.
    pub wage_arrears: BTreeMap<u32, u64>,
    /// Current monthly wage claims by creditor pop slot, in thousandths of value.
    pub wage_current: BTreeMap<u32, u64>,
    /// The workers' part of the food made here, and what their homes have drawn of their pay since the last payday (CK-796).
    pub workers_part: crate::WorkersPart,
    /// Storehouse fee units awaiting its keepers, in good order.
    pub fee_pending: Vec<u64>,
    /// Gross output of the month the latest payday closed, in goods order.
    pub last_made: Vec<u64>,
    /// Gross output so far in the open month, in goods order; empty while zero. Payday moves it into `last_made`.
    pub current_made: Vec<u64>,
    /// Storehouse account fee carries in pop order, then communal account.
    pub fee_carries: Vec<Vec<u64>>,
    /// Posted wages in thousandths of a value unit per paid head, by calendar month.
    pub wage_history: Vec<u64>,
    /// Paid heads at each calendar month's payday, zero until the slot is written.
    pub paid_history: Vec<u64>,
    /// Year of the payday that last wrote each calendar-month slot, zero while seeded.
    pub paid_years: Vec<u16>,
    /// Harvest-labour worker-days served this month by job id (CK-475 §4.3); cleared at payday.
    pub labour_days: BTreeMap<String, u64>,
    /// What a craft workshop really earned, by quarter (CK-655); empty for every other building.
    pub earnings: workshop_earnings::WorkshopEarnings,
}

/// Saved identity of a pop-owned storage building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageIdentity {
    /// Original owner type, retained through inheritance.
    pub owner_type: String,
}

impl Canonical for StorageIdentity {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.owner_type.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            owner_type: String::decode(input)?,
        })
    }
}

impl BuildingState {
    /// The floor of the twelve saved monthly wages, or zero for malformed state.
    #[must_use]
    pub fn posted_wage(&self) -> u64 {
        if self.wage_history.len() != WAGE_HISTORY_MONTHS {
            return 0;
        }
        let total = self
            .wage_history
            .iter()
            .map(|wage| u128::from(*wage))
            .sum::<u128>();
        u64::try_from(total / WAGE_HISTORY_MONTHS as u128).unwrap_or(u64::MAX)
    }
}

/// Per-good claims against a storehouse's physical stock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorehouseAccounts {
    /// Accounts for each place pop, including zero accounts for ineligible pops.
    pub pops: Vec<Vec<u64>>,
    /// The owners' communal account.
    pub communal: Vec<u64>,
}

pub(crate) fn encode_level_records(
    records: &[LevelRecord],
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    encode_length(records.len(), out)?;
    for record in records {
        record.paused.encode(out)?;
        record.number.encode(out)?;
        record.method.encode(out)?;
        match &record.ground {
            Some(ground) => {
                true.encode(out)?;
                ground.encode(out)?;
            }
            None => false.encode(out)?,
        }
        record.paydays.encode(out)?;
        record.paydays_at_pause.encode(out)?;
        match record.paused_month {
            Some((year, month)) => {
                true.encode(out)?;
                year.encode(out)?;
                month.encode(out)?;
            }
            None => false.encode(out)?,
        }
        record.unpaid_work.encode(out)?;
        record.unpaid_month.encode(out)?;
        record.upkeep_year.encode(out)?;
        record.shear_month.encode(out)?;
        match record.last_switch {
            Some((year, month)) => {
                true.encode(out)?;
                year.encode(out)?;
                month.encode(out)?;
            }
            None => false.encode(out)?,
        }
        record.byproduct_carries.encode(out)?;
        record.ore_claim.encode(out)?;
        record.ore_factor_pm.encode(out)?;
        record.weight_pm.encode(out)?;
        record.boat.encode(out)?;
        if record.boat.is_some() {
            crate::trade_data::expedition::encode_ratio(&record.boat_wear.days, out)?;
        }
    }
    Ok(())
}

pub(crate) fn decode_level_records(
    input: &mut Reader<'_>,
) -> Result<Vec<LevelRecord>, CanonicalError> {
    let count = input.length()?;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let mut record = LevelRecord {
            paused: bool::decode(input)?,
            number: u32::decode(input)?,
            method: u32::decode(input)?,
            ground: if bool::decode(input)? {
                Some(String::decode(input)?)
            } else {
                None
            },
            paydays: u8::decode(input)?,
            paydays_at_pause: Option::<u8>::decode(input)?,
            paused_month: if bool::decode(input)? {
                Some((u16::decode(input)?, u8::decode(input)?))
            } else {
                None
            },
            unpaid_work: BTreeMap::decode(input)?,
            unpaid_month: BTreeMap::decode(input)?,
            upkeep_year: BTreeMap::decode(input)?,
            shear_month: upkeep::ShearMonth::decode(input)?,
            last_switch: if bool::decode(input)? {
                Some((u16::decode(input)?, u8::decode(input)?))
            } else {
                None
            },
            byproduct_carries: BTreeMap::decode(input)?,
            ore_claim: Option::decode(input)?,
            ore_factor_pm: u16::decode(input)?,
            weight_pm: u16::decode(input)?,
            boat: Option::decode(input)?,
            boat_wear: crate::state_records::work::BoatWear::default(),
        };
        if record.boat.is_some() {
            record.boat_wear.days = crate::trade_data::expedition::decode_ratio(input)?;
        }
        records.push(record);
    }
    Ok(records)
}

/// Whether a pan has no claim on a good: any that gives heat. Of these it burns the fuel of the homes, above the floor of the store, and
/// nothing else, for tallow is their light.
#[must_use]
#[inline]
pub fn unclaimed(good: &Good) -> bool {
    good.category_supplied("fuel", 1) > 0
}

/// Whether step R1 reserves for this building: one with standing level records, or a storehouse, barn or granary with levels
/// and no records.
#[must_use]
pub fn keeps_a_month(building: &BuildingState) -> bool {
    !building.abandoned
        && (!building.level_records.is_empty()
            || (building.levels > 0
                && (building.storehouse_accounts.is_some() || building.storage.is_some())))
}

/// Build an authored craft workshop with the wright's ownership and storage rules.
///
/// # Errors
/// Returns an error for an unknown workshop or overflowing capacity.
pub fn craft_workshop(
    rules: &Rules,
    pops: usize,
    kind: &str,
    levels: u32,
    culture: Option<String>,
) -> Result<BuildingState, DataError> {
    if !is_craft_workshop(kind) {
        return Err(missing_data(
            "buildings.workshop".into(),
            "unknown workshop",
        ));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .ok_or_else(|| missing_data(format!("buildings.{kind}"), "definition is missing"))?;
    let records = (0..levels)
        .map(|number| LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: crate::state_records::work::BoatWear::default(),
            paused: false,
            number,
            method: 0,
            ground: None,
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            paydays_at_pause: None,
            paused_month: None,
        })
        .collect::<Vec<_>>();
    let (method_suitability, herd_grazing_sums) = derive_level_sums(rules, definition, &records)?;
    let species = rules.herd_species.len();
    Ok(BuildingState {
        form: BuildingForm::Timber,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: crate::LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: kind.to_owned(),
        levels,
        units: levels
            .checked_mul(definition.methods[0].size_units)
            .ok_or_else(|| missing_data("buildings.wright".into(), "units overflow"))?,
        method_levels: vec![levels],
        level_records: records.into(),
        herds: vec![0; species],
        employment: vec![Employment::default(); pops],
        stock: vec![0; rules.goods.len()],
        storehouse_accounts: None,
        production_carries: vec![vec![0; rules.goods.len()]; definition.methods.len()],
        method_suitability,
        herd_grazing_sums,
        herd_birth_carries: vec![0; species],
        herd_death_carries: vec![0; species],
        recipe_state: RecipeState {
            culture,
            ..RecipeState::default()
        },
        herd_product_carries: vec![0; rules.herd_species.iter().map(|s| s.products.len()).sum()],
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    })
}

/// A wright's workshop of `levels` levels of its one method, standing unstaffed (CK-495).
///
/// # Errors
/// Returns an error when the rules have no wright's workshop or the units overflow.
pub fn wright_workshop(
    rules: &Rules,
    pops: usize,
    levels: u32,
    culture: Option<String>,
) -> Result<BuildingState, DataError> {
    craft_workshop(rules, pops, "wright", levels, culture)
}

/// The recipe state of a building at the start: the culture whose recipes it follows and the fleece that its sheep carry.
#[must_use]
pub fn recipe_state_at_start(
    culture: Option<String>,
    fleece: BTreeMap<String, u64>,
) -> RecipeState {
    RecipeState {
        fleece,
        culture,
        ..RecipeState::default()
    }
}

/// The calendar months of wages offered, wages paid and years that a building keeps.
pub const WAGE_HISTORY_MONTHS: usize = 12;
