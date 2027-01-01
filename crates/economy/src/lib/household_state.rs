//! Household state.

use super::{
    Canonical, CanonicalError, CounterBuckets, Employment, PopGenetics, PopMarketOrders, Reader,
    births, clothing, cold, conditions, deaths, disease, food_energy, population, security,
    spoilage, status, weight,
};

/// One population in the deterministic initial state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopState {
    /// Fractional monthly leave allowance in thousandths of a person.
    pub leave_carry: u16,
    /// Saved anonymous delivery expectation and carries.
    pub delivery_plan: births::DeliveryPlan,
    /// Saved anonymous daily ageing carries.
    pub ageing: population::Ageing,
    /// Shared anonymous employment allocation carries, men then women.
    pub employment_allocations: [population::EmploymentAllocation; 2],
    /// Saved infectious-disease state by sex and life stage.
    pub disease_state: disease::DiseaseStates,
    /// Saved clothing balance and condition.
    pub clothing_state: clothing::ClothingState,
    /// Saved noon cold coverage and accumulated daily pressure.
    pub cold_state: cold::ColdState,
    /// Saved weight by sex and life stage.
    pub cell_weights: weight::CellWeights,
    /// Saved noninfectious condition memberships by life-stage cell.
    pub condition_states: Option<conditions::ConditionStates>,
    /// Saved hourly death plan for each sex and life stage.
    pub death_plans: deaths::DeathPlans,
    /// Birth, stillbirth and death history by sex and cause.
    pub demography: deaths::DemographyCounters,
    /// People by sex and life stage.
    pub cells: population::Population,
    /// Stable identifier derived from this pop's creation serial.
    pub id: u64,
    /// Population type key.
    pub kind: String,
    /// Culture key.
    pub culture: String,
    /// Religion key.
    pub religion: String,
    /// Stored literacy in per-mille; unchanged by M9 except people-weighted movement.
    pub literacy_pm: u16,
    /// Authoritative worker count.
    pub workers: u64,
    /// Authoritative dependent count.
    pub dependents: u64,
    /// Initial employment by building index.
    pub employment: Vec<Employment>,
    /// Goods stock in rules order.
    pub stock: Vec<u64>,
    /// Saved daily food, needs and satisfaction state.
    pub consumption: PopConsumption,
    /// Display-only monthly event counters.
    pub counters: CounterBuckets,
    /// Whether the pop's store was worth less than its rent at the last monthly rent pass: the
    /// result of that pass, which the next first-of-month promotes into `housed_last`.
    pub short_on_rent: bool,
    /// Whether the pop is housed last in the spare step this month (rent-r1 rule 5): last month's
    /// rent result, fixed on the 1st before the monthly fill, so the monthly fill and every live
    /// housing query until the next 1st apply the same priority.
    pub housed_last: bool,
    /// The pop's genetic state: baselines, haplogroup shares and trait rates (CK-361).
    pub genetics: PopGenetics,
    /// Character births committed since the last monthly step, which that step counts against its own births (CK-364). Saved.
    pub pending_births: u64,
    /// Character deaths committed since the last monthly step, which that step counts against its own deaths (CK-364). Saved.
    pub pending_deaths: u64,
}

/// Saved balances and carries used by noon needs and evening meals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopConsumption {
    /// Saved status in per-mille; untracked populations save zero.
    pub status_pm: u16,
    /// Status and exact holdings sampled at the start of the month, if tracked.
    pub status: Option<status::Snapshot>,
    /// Saved security in per-mille (`0..=1000`).
    pub security_pm: u16,
    /// Security value, resolved wanted level and modifiers from the latest sample.
    pub security: Option<security::Snapshot>,
    /// Buy and sell orders from the latest daily price step, saved for display (CK-473 rule 25).
    pub market_orders: Option<PopMarketOrders>,
    /// Previous demography sample's unavailable work share, in millionths.
    pub sick_share_millionths: u32,
    /// Food received over the current and preceding eleven months.
    pub food_history: food_energy::FoodHistory,
    /// Food paid out over the current and preceding eleven months.
    pub food_out_history: food_energy::FoodHistory,
    /// Per-good kcal opened but not yet eaten.
    pub pantry_kcal: Vec<u64>,
    /// Saved age of whole units in the pop's store.
    pub stock_spoilage: spoilage::Ages,
    /// Saved age of opened food, in kcal.
    pub pantry_spoilage: spoilage::Ages,
    /// Opened feed for animals in the pop's store (CK-887).
    pub open_feed: crate::stored_feed::OpenFeed,
    /// Sea salt opened for household use, in thousandths of a pound.
    pub salt_pantry_milli: u64,
    /// Share of the meal's energy supplied by protein, per-mille.
    pub protein_pm: u16,
    /// Last meal's meat and alcohol share in millionths.
    pub meal_meat_alcohol_millionths: i64,
    /// Last meal's salt in thousandths of a gram per diner.
    pub meal_salt_milli_g: u64,
    /// Food burn at the last supper, in whole kcal.
    pub last_food_burn: u64,
    /// Food eaten at the last supper, in whole kcal.
    pub last_food_eaten: u64,
    /// Calories eaten that have not yet made a whole load of night soil (CK-875).
    pub night_soil_kcal: u64,
    /// Last sustainability value in whole millionths; absent with no food burn.
    pub sustainability: Option<u128>,
    /// Food part of necessities in per-mille.
    pub food_part_pm: u16,
    /// Last noon's food, fuel, clothing and shelter fulfilment in per-mille.
    pub necessity_parts_pm: [u16; 4],
    /// Last noon's food and other-goods niceties fulfilment.
    pub nicety_parts_pm: [u16; 2],
    /// The pop's six nutrient stores (CK-538 rule 16).
    pub nutrients: food_energy::NutrientStatus,
    /// Legacy value used only by tests awaiting kcal migration.
    #[cfg(test)]
    pub pantry_hunger_centi: Vec<u64>,
    /// Unconsumed tier balances, in hundredths of a person-day.
    pub necessities_centi: u64,
    /// Unconsumed niceties balance from non-food goods, in hundredths of a person-day.
    pub niceties_centi: u64,
    /// Unconsumed food niceties, tracked separately for the food share of the tier.
    pub food_niceties_centi: u64,
    /// Unconsumed luxuries balance, in hundredths of a person-day.
    pub luxuries_centi: u64,
    /// Per-good ticking carries, in millionths of a unit, in rules order.
    pub ticking_carries: Vec<u64>,
    /// Slowly moving tier fulfilment values in per-mille.
    pub necessities_pm: u16,
    /// Niceties fulfilment in per-mille.
    pub niceties_pm: u16,
    /// Luxuries fulfilment in per-mille.
    pub luxuries_pm: u16,
    /// Satisfaction, bounded to −100..=100.
    pub satisfaction: i16,
    /// Signed remainder carries for the three tier drifts and monthly satisfaction drift.
    pub drift_carries: [i64; 4],
    /// Exact monthly birth-rate remainder.
    pub birth_carry: u64,
    /// Exact monthly worker-death remainder.
    pub worker_death_carry: u64,
    /// Exact monthly dependent-death remainder.
    pub dependent_death_carry: u64,
    /// Fuel already opened, in thousandths.
    pub hearth_milli: u64,
    /// Fuel heat set aside for comfort, backed by the pop's physical holding.
    pub comfort_milli: u64,
    /// Fuel needed and burned since the last monthly step.
    pub fuel_need_month: u64,
    /// Fuel burned since the last monthly step.
    pub fuel_burned_month: u64,
    /// Exact monthly fuel-death remainder.
    pub fuel_death_carry: u64,
    /// Signed fractional remainder for monthly dependent-share drift.
    pub dependent_drift_carry: i64,
}

pub(super) fn encode_pop_consumption(
    value: &PopConsumption,
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    value.status_pm.encode(out)?;
    value.status.encode(out)?;
    value.security_pm.encode(out)?;
    value.security.encode(out)?;
    value.market_orders.encode(out)?;
    value.sick_share_millionths.encode(out)?;
    value.necessities_centi.encode(out)?;
    value.niceties_centi.encode(out)?;
    value.food_niceties_centi.encode(out)?;
    value.luxuries_centi.encode(out)?;
    value.ticking_carries.encode(out)?;
    value.necessities_pm.encode(out)?;
    value.niceties_pm.encode(out)?;
    value.luxuries_pm.encode(out)?;
    value.satisfaction.encode(out)?;
    for carry in value.drift_carries {
        carry.encode(out)?;
    }
    value.birth_carry.encode(out)?;
    value.worker_death_carry.encode(out)?;
    value.dependent_death_carry.encode(out)?;
    value.hearth_milli.encode(out)?;
    value.comfort_milli.encode(out)?;
    value.fuel_need_month.encode(out)?;
    value.fuel_burned_month.encode(out)?;
    value.fuel_death_carry.encode(out)?;
    value.dependent_drift_carry.encode(out)?;
    value.food_history.encode(out)?;
    value.food_out_history.encode(out)?;
    value.pantry_kcal.encode(out)?;
    value.stock_spoilage.encode(out)?;
    value.pantry_spoilage.encode(out)?;
    value.open_feed.encode(out)?;
    value.salt_pantry_milli.encode(out)?;
    value.protein_pm.encode(out)?;
    value.meal_meat_alcohol_millionths.encode(out)?;
    value.meal_salt_milli_g.encode(out)?;
    value.last_food_burn.encode(out)?;
    value.last_food_eaten.encode(out)?;
    value.night_soil_kcal.encode(out)?;
    value.sustainability.encode(out)?;
    value.food_part_pm.encode(out)?;
    for part in value.necessity_parts_pm {
        part.encode(out)?;
    }
    for part in value.nicety_parts_pm {
        part.encode(out)?;
    }
    value.nutrients.encode(out)?;
    Ok(())
}

pub(super) fn decode_pop_consumption(
    input: &mut Reader<'_>,
) -> Result<PopConsumption, CanonicalError> {
    let status_pm = u16::decode(input)?;
    let status = Option::<status::Snapshot>::decode(input)?;
    if status_pm > 1000
        || status.as_ref().map_or(status_pm != 0, |sample| {
            sample.status_pm != status_pm || sample.wanted_pm > 1000
        })
    {
        return Err(CanonicalError::BadTag {
            ty: "pop status",
            tag: 0,
        });
    }
    let security_pm = u16::decode(input)?;
    let security = Option::<security::Snapshot>::decode(input)?;
    if security_pm > 1000
        || security.as_ref().map_or(security_pm != 0, |sample| {
            sample.security_pm != security_pm || !sample.valid()
        })
    {
        return Err(CanonicalError::BadTag {
            ty: "pop security",
            tag: 0,
        });
    }
    let market_orders = Option::<PopMarketOrders>::decode(input)?;
    Ok(PopConsumption {
        status_pm,
        status,
        security_pm,
        security,
        market_orders,
        sick_share_millionths: u32::decode(input)?,
        #[cfg(test)]
        pantry_hunger_centi: Vec::new(),
        necessities_centi: u64::decode(input)?,
        niceties_centi: u64::decode(input)?,
        food_niceties_centi: u64::decode(input)?,
        luxuries_centi: u64::decode(input)?,
        ticking_carries: Vec::<u64>::decode(input)?,
        necessities_pm: u16::decode(input)?,
        niceties_pm: u16::decode(input)?,
        luxuries_pm: u16::decode(input)?,
        satisfaction: i16::decode(input)?,
        drift_carries: [
            i64::decode(input)?,
            i64::decode(input)?,
            i64::decode(input)?,
            i64::decode(input)?,
        ],
        birth_carry: u64::decode(input)?,
        worker_death_carry: u64::decode(input)?,
        dependent_death_carry: u64::decode(input)?,
        hearth_milli: u64::decode(input)?,
        comfort_milli: u64::decode(input)?,
        fuel_need_month: u64::decode(input)?,
        fuel_burned_month: u64::decode(input)?,
        fuel_death_carry: u64::decode(input)?,
        dependent_drift_carry: i64::decode(input)?,
        food_history: food_energy::FoodHistory::decode(input)?,
        food_out_history: food_energy::FoodHistory::decode(input)?,
        pantry_kcal: Vec::<u64>::decode(input)?,
        stock_spoilage: spoilage::Ages::decode(input)?,
        pantry_spoilage: spoilage::Ages::decode(input)?,
        open_feed: crate::stored_feed::OpenFeed::decode(input)?,
        salt_pantry_milli: u64::decode(input)?,
        protein_pm: u16::decode(input)?,
        meal_meat_alcohol_millionths: i64::decode(input)?,
        meal_salt_milli_g: u64::decode(input)?,
        last_food_burn: u64::decode(input)?,
        last_food_eaten: u64::decode(input)?,
        night_soil_kcal: u64::decode(input)?,
        sustainability: Option::<u128>::decode(input)?,
        food_part_pm: u16::decode(input)?,
        necessity_parts_pm: [
            u16::decode(input)?,
            u16::decode(input)?,
            u16::decode(input)?,
            u16::decode(input)?,
        ],
        nicety_parts_pm: [u16::decode(input)?, u16::decode(input)?],
        nutrients: food_energy::NutrientStatus::decode(input)?,
    })
}
