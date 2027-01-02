//! Economy codec.

use crate::workshop_earnings::WorkshopEarnings;
use crate::{
    BTreeMap, BuildingForm, BuildingState, Canonical, CanonicalError, EconomyState, PlaceState,
    PlaceTrade, PlaceWaters, PlannedMove, PopGenetics, PopState, Reader, RecipeState,
    StorageIdentity, StorehouseAccounts, TradeCounters, Waters, births, building_condition, cold,
    conditions, contracts, deaths, decode_counters, decode_employment, decode_level_records,
    decode_place_counters, decode_pop_consumption, disease, encode_counters, encode_employment,
    encode_length, encode_level_records, encode_place_counters, encode_pop_consumption,
    is_craft_workshop, market_data, population, security, weight,
};

// CK-882 adds the living team of a vehicle and what the vehicle is made of, by line. The explicit marker prevents an older economy from
// being interpreted as the new field layout. CK-887 had the mark 3837.
const ECONOMY_STATE_SCHEMA_CK882: u32 = 0x434b_3832;

impl Canonical for EconomyState {
    #[expect(
        clippy::too_many_lines,
        reason = "The encoder follows the canonical economy field order."
    )]
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        if self.provisional_opening {
            return Err(CanonicalError::BadTag {
                ty: "provisional economy",
                tag: 1,
            });
        }
        ECONOMY_STATE_SCHEMA_CK882.encode(out)?;
        encode_length(self.places.len(), out)?;
        for place in &self.places {
            place.id.encode(out)?;
            place.month_food_reference.encode(out)?;
            encode_length(place.pops.len(), out)?;
            for pop in &place.pops {
                pop.leave_carry.encode(out)?;
                pop.delivery_plan.encode(out)?;
                pop.ageing.encode(out)?;
                for allocation in &pop.employment_allocations {
                    allocation.encode(out)?;
                }
                pop.disease_state.encode(out)?;
                pop.clothing_state.encode(out)?;
                pop.cold_state.encode(out)?;
                pop.cell_weights.encode(out)?;
                pop.condition_states.encode(out)?;
                pop.death_plans.encode(out)?;
                pop.demography.encode(out)?;
                pop.cells.encode(out)?;
                pop.id.encode(out)?;
                pop.kind.encode(out)?;
                pop.culture.encode(out)?;
                pop.religion.encode(out)?;
                pop.literacy_pm.encode(out)?;
                pop.workers.encode(out)?;
                pop.dependents.encode(out)?;
                encode_employment(&pop.employment, out)?;
                pop.stock.encode(out)?;
                encode_pop_consumption(&pop.consumption, out)?;
                encode_counters(&pop.counters, out)?;
                pop.short_on_rent.encode(out)?;
                pop.housed_last.encode(out)?;
                pop.genetics.encode(out)?;
                pop.pending_births.encode(out)?;
                pop.pending_deaths.encode(out)?;
            }
            encode_length(place.buildings.len(), out)?;
            for building in &place.buildings {
                building.form.encode(out)?;
                building.condition.encode(out)?;
                building.storage.encode(out)?;
                building.owner_type.encode(out)?;
                building.records_version.encode(out)?;
                building.planned_move.encode(out)?;
                building.heir.encode(out)?;
                building.opening_owner.encode(out)?;
                building.abandoned.encode(out)?;
                building.paused_owners.encode(out)?;
                building.kind.encode(out)?;
                let producing = building.storehouse_accounts.is_none();
                producing.encode(out)?;
                if building.storage.is_some() {
                    building.levels
                } else if producing {
                    building.units
                } else {
                    building.levels
                }
                .encode(out)?;
                building.method_levels.encode(out)?;
                encode_level_records(&building.level_records, out)?;
                building.herds.encode(out)?;
                encode_employment(&building.employment, out)?;
                building.stock.encode(out)?;
                building.monthly_make.encode(out)?;
                building.digging.encode(out)?;
                match &building.storehouse_accounts {
                    Some(accounts) => {
                        true.encode(out)?;
                        accounts.pops.encode(out)?;
                        accounts.communal.encode(out)?;
                    }
                    None => false.encode(out)?,
                }
                building.production_carries.encode(out)?;
                building.method_suitability.encode(out)?;
                building.herd_birth_carries.encode(out)?;
                building.herd_death_carries.encode(out)?;
                building.recipe_state.encode(out)?;
                building.herd_product_carries.encode(out)?;
                building.herd_grazing_sums.encode(out)?;
                building.hire_carries.encode(out)?;
                building.fuel_hands.encode(out)?;
                building.wage_offers.encode(out)?;
                building.wage_arrears.encode(out)?;
                building.wage_current.encode(out)?;
                building.workers_part.encode(out)?;

                building.fee_pending.encode(out)?;
                building.last_made.encode(out)?;
                building.current_made.encode(out)?;
                building.fee_carries.encode(out)?;
                building.wage_history.encode(out)?;
                building.paid_history.encode(out)?;
                building.paid_years.encode(out)?;
                building.labour_days.encode(out)?;
                if is_craft_workshop(&building.kind) {
                    building.earnings.encode(out)?;
                }
            }
            place.market.encode(out)?;
            place.supply_year.encode(out)?;
            place.now.encode(out)?;
            place.prepared_m2.encode(out)?;
            place.development_pm.encode(out)?;
            place.dh_months.encode(out)?;
            place.dh_month_days.encode(out)?;
            place.dh_month_now.encode(out)?;
            place.dh_days_now.encode(out)?;
            place.waters.encode(out)?;
            encode_place_counters(&place.counters, out)?;
            place.trade.encode(out)?;
            place.security.encode(out)?;
            place.dug_ground.encode(out)?;
            place.salted_meat_orders.encode(out)?;
        }
        self.trade.encode(out)?;
        self.next_pop_serial.encode(out)?;
        self.culture_goods.encode(out)?;
        self.culture_samples.encode(out)?;
        self.waters.encode(out)?;
        self.contracts.encode(out)?;
        self.supper.encode(out)
    }
    #[expect(
        clippy::too_many_lines,
        reason = "The decoder follows the canonical economy field order."
    )]
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        if u32::decode(input)? != ECONOMY_STATE_SCHEMA_CK882 {
            return Err(CanonicalError::BadTag {
                ty: "economy schema",
                tag: 0,
            });
        }
        let place_count = input.length()?;
        let mut places = Vec::with_capacity(place_count);
        for _ in 0..place_count {
            let id = String::decode(input)?;
            let month_food_reference = Option::<contracts::FoodReference>::decode(input)?;
            let count = input.length()?;
            let mut pops = Vec::with_capacity(count);
            for _ in 0..count {
                pops.push(PopState {
                    leave_carry: {
                        let carry = u16::decode(input)?;
                        if carry >= 1000 {
                            return Err(CanonicalError::BadTag {
                                ty: "leave carry",
                                tag: u8::MAX,
                            });
                        }
                        carry
                    },
                    delivery_plan: births::DeliveryPlan::decode(input)?,
                    ageing: population::Ageing::decode(input)?,
                    employment_allocations: [
                        population::EmploymentAllocation::decode(input)?,
                        population::EmploymentAllocation::decode(input)?,
                    ],
                    disease_state: disease::DiseaseStates::decode(input)?,
                    clothing_state: crate::state_records::body::ClothingState::decode(input)?,
                    cold_state: cold::ColdState::decode(input)?,
                    cell_weights: weight::CellWeights::decode(input)?,
                    condition_states: Option::<conditions::ConditionStates>::decode(input)?,
                    death_plans: deaths::DeathPlans::decode(input)?,
                    demography: deaths::DemographyCounters::decode(input)?,
                    cells: population::Population::decode(input)?,
                    id: u64::decode(input)?,
                    kind: String::decode(input)?,
                    culture: String::decode(input)?,
                    religion: String::decode(input)?,
                    literacy_pm: u16::decode(input)?,
                    workers: u64::decode(input)?,
                    dependents: u64::decode(input)?,
                    employment: decode_employment(input)?,
                    stock: Vec::<u64>::decode(input)?,
                    consumption: decode_pop_consumption(input)?,
                    counters: decode_counters(input)?,
                    short_on_rent: bool::decode(input)?,
                    housed_last: bool::decode(input)?,
                    genetics: PopGenetics::decode(input)?,
                    pending_births: u64::decode(input)?,
                    pending_deaths: u64::decode(input)?,
                });
            }
            let count = input.length()?;
            let mut buildings = Vec::with_capacity(count);
            for _ in 0..count {
                let form = BuildingForm::decode(input)?;
                let condition = building_condition::StructuralCondition::decode(input)?;
                let storage = Option::<StorageIdentity>::decode(input)?;
                let owner_type = Option::<String>::decode(input)?;
                let records_version = u64::decode(input)?;
                let planned_move = Option::<PlannedMove>::decode(input)?;
                let heir = Option::<u32>::decode(input)?;
                let opening_owner = Option::<u32>::decode(input)?;
                let abandoned = bool::decode(input)?;
                let paused_owners = BTreeMap::decode(input)?;
                let kind = String::decode(input)?;
                let producing = bool::decode(input)?;
                let capacity = u32::decode(input)?;
                let is_storage = storage.is_some();
                let workshop = is_craft_workshop(&kind);
                let mut building = BuildingState {
                    form,
                    condition,
                    storage,
                    owner_type,
                    records_version,
                    planned_move,
                    paused_owners,
                    resumed: false,
                    local_tools: crate::LocalTools::default(),
                    heir,
                    opening_owner,
                    abandoned,
                    kind,
                    levels: if !producing || is_storage {
                        capacity
                    } else {
                        0
                    },
                    units: if producing && !is_storage {
                        capacity
                    } else {
                        0
                    },
                    method_levels: Vec::<u32>::decode(input)?,
                    level_records: decode_level_records(input)?.into(),
                    herds: Vec::<u64>::decode(input)?,
                    employment: decode_employment(input)?,
                    stock: Vec::<u64>::decode(input)?,
                    monthly_make: BTreeMap::decode(input)?,
                    digging: crate::Digging::decode(input)?,
                    storehouse_accounts: if bool::decode(input)? {
                        Some(StorehouseAccounts {
                            pops: Vec::<Vec<u64>>::decode(input)?,
                            communal: Vec::<u64>::decode(input)?,
                        })
                    } else {
                        None
                    },
                    production_carries: Vec::<Vec<u128>>::decode(input)?,
                    method_suitability: Vec::<Vec<u64>>::decode(input)?,
                    herd_birth_carries: Vec::<u64>::decode(input)?,
                    herd_death_carries: Vec::<u64>::decode(input)?,
                    recipe_state: RecipeState::decode(input)?,
                    herd_product_carries: Vec::<u64>::decode(input)?,
                    herd_grazing_sums: Vec::<u64>::decode(input)?,
                    hire_carries: BTreeMap::decode(input)?,
                    fuel_hands: BTreeMap::decode(input)?,
                    wage_offers: BTreeMap::decode(input)?,
                    wage_arrears: BTreeMap::decode(input)?,
                    wage_current: BTreeMap::decode(input)?,
                    workers_part: crate::WorkersPart::decode(input)?,

                    fee_pending: Vec::<u64>::decode(input)?,
                    last_made: Vec::<u64>::decode(input)?,
                    current_made: Vec::<u64>::decode(input)?,
                    fee_carries: Vec::<Vec<u64>>::decode(input)?,
                    wage_history: Vec::<u64>::decode(input)?,
                    paid_history: Vec::<u64>::decode(input)?,
                    paid_years: Vec::<u16>::decode(input)?,
                    labour_days: BTreeMap::decode(input)?,
                    earnings: if workshop {
                        WorkshopEarnings::decode(input)?
                    } else {
                        WorkshopEarnings::default()
                    },
                };
                if producing == building.storehouse_accounts.is_some() {
                    return Err(CanonicalError::BadTag {
                        ty: "building capacity",
                        tag: u8::from(producing),
                    });
                }
                if producing && building.storage.is_none() {
                    building.levels =
                        u32::try_from(building.level_records.len()).map_err(|_| {
                            CanonicalError::TooLong {
                                len: building.level_records.len(),
                            }
                        })?;
                }
                buildings.push(building);
            }
            places.push(PlaceState {
                month_food_reference,
                market: market_data::Market::decode(input)?,
                month_opening_prices_milli: Vec::new(),
                supply_cache: crate::state_records::supply::Cache::default(),
                supply_year: u16::decode(input)?,
                now: ck_sim::GameTime::decode(input)?,
                id,
                pops,
                buildings,
                prices_milli: Vec::new(),
                prepared_m2: u64::decode(input)?,
                development_pm: u32::decode(input)?,
                price_drift_carries: Vec::new(),
                dh_months: Vec::<u64>::decode(input)?,
                dh_month_days: Vec::<u8>::decode(input)?,
                dh_month_now: u64::decode(input)?,
                dh_days_now: u8::decode(input)?,
                waters: PlaceWaters::decode(input)?,
                last_market_orders: None,
                counters: decode_place_counters(input)?,
                trade: PlaceTrade::decode(input)?,
                security: security::PlaceRecord::decode(input)?,
                dug_ground: Vec::decode(input)?,
                opening_food: Vec::new(),
                food_day: crate::food_plan::FoodDay::default(),
                salted_meat_orders: u128::decode(input)?,
            });
        }
        let mut state = Self {
            places,
            trade: TradeCounters::decode(input)?,
            next_pop_serial: u64::decode(input)?,
            culture_goods: BTreeMap::decode(input)?,
            culture_samples: BTreeMap::decode(input)?,
            provisional_opening: false,
            opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
            waters: Waters::decode(input)?,
            contracts: contracts::ContractBook::decode(input)?,
            supper: crate::SupperState::decode(input)?,
        };
        state.tell_supper();
        for place in &mut state.places {
            // Locks that do not fit the place are refused where they are used.
            if let Some(locks) = contracts::PlaceEstateLocks::snapshot(place, &state.contracts) {
                place.food_day.tell_locks(locks);
            }
        }
        Ok(state)
    }
}
