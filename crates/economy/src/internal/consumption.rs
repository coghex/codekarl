//! What `ck-economy-consumption` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::counter_records::{add_counter_units, prepare_place_counters, record_loss};
pub use crate::herd_capacity::{herd_levels, herding_soft_maximums_exact, live_species};
pub use crate::ledger_ops::daily_ownership;
pub use crate::market_data::{TasteSnapshot, building_market_holding, pop_market_holding};
pub use crate::overflow_routes::{
    needs_draw_order, route_pop_surplus, route_pop_surplus_aged, route_pop_surplus_excluding,
    storehouses,
};
pub use crate::overflow_settlement::settle_overflow_credited;
pub use crate::ownership_shares::{is_craft_workshop, resolve_owner_shares_for};
pub use crate::rules_data::{missing_data, tools_goods};
pub use crate::satisfaction::{apportion_food, credit_benefits, drift_value};
pub use crate::seasonal_accounts::{method_suitability_pm, production_season};
pub use crate::staffed_production::good_staffing;
pub use crate::start_formulas::{fuel_credit, opening_output_for_records};
pub use crate::state_records::debit_storehouse;
pub use crate::state_records::ledgers::add_daily_good;
pub use crate::stock_ledger::{
    GoodsMovements, mul_div_floor, record_stock_change, sum_world_stock, total_herds,
    total_state_herds, total_state_stored_goods, total_stored_goods,
};
pub use crate::stock_receipts::{
    HomeSize, pop_occupied_stock, pop_store_accepts, pop_store_limits, receive_pop,
    storehouse_physical_stock_checked,
};
pub use crate::storage_capacity::{LiveCaps, ReceiptCaps, volume_used};
pub use crate::wage_payments::WAGE_HISTORY_MONTHS;

/// What the strength of workers does to their output.
pub mod body {
    pub use crate::body::{floor_g, group_grams, normal_g, record_day, strength_day};
    pub use crate::state_records::body::Activity;

    /// The exact output factor of each of a building's job pools for the morning (CK-459 section 2.4, CK-538 rule 10): 1
    /// for a light or moderate job, and for a heavy job `1 + 0.05 x gap`, held between 0.85 and 1.10, where `gap` is the
    /// mean of the man's strength less his baseline, in points, over the pops its workers come from, weighted by each
    /// pop's men and women in the job; then multiplied by 0.9 for the share of those workers from obese pops (section 3.2).
    /// Strength is as saved by the previous noon. The workers are those present in the morning's snapshot (`crews`; a job
    /// with no entry is read at its held crew). `None` for an inconsistent building.
    #[inline]
    #[must_use]
    pub fn production_factors(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        building_index: usize,
        pools: &[crate::JobPool],
        crews: &crate::daily_production::PresentCrews,
    ) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
        crate::body::production_factors(rules, place, building_index, pools, crews)
    }
}

/// Parts of `building_records`.
pub mod building_records {
    pub use crate::building_records::{BuildingState, StorehouseAccounts};
}

/// The lamps of churches.
pub mod church_light {
    pub use crate::church_light::{burn, kept_by_building, kept_from_homes};
}

/// The contracts as they are saved.
pub mod contract_data {
    pub use crate::contract_data::{LabourShift, Resource};

    /// What estates hold back.
    pub mod locks {
        pub use crate::contract_data::locks::PlaceEstateLocks;
    }

    /// The shares and allowances of a day's payments.
    pub mod stage {
        pub use crate::contract_data::stage::PlaceAssetStage;
    }
}

/// What every part of the economy refuses wrong data with.
pub mod core_errors {
    pub use crate::core_errors::DataError;
}

/// Counter records.
pub mod counter_records {
    pub use crate::counter_records::{add_counter_units, record_loss};
}

/// The workers present in the morning.
pub mod daily_production {
    pub use crate::daily_production::carry_and_day_yields::{
        CatchDay, RawYield, accrue_fraction, accrue_unpaid_daily, accrue_unpaid_daily_exact,
    };
    pub use crate::daily_production::raw_accrual_and_staffing::{
        CarryScale, accrue_raw_pooled, accrue_raw_pooled_exact, effective_manager_factor,
        herd_soft_limits, pooled_effective_days, production_days, production_days_exact,
        remaining_raw_work_share, save_shearing_work, within_the_boat,
    };
    pub use crate::ledger_ops::{DrawSource, PresentCrews, debit_building, worked_pay};
    pub use crate::state_records::{HoldSplit, split_hold};
}

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    pub use crate::daily_recipe::{
        CuttingSpeeds, MilkLot, MorningPlan, SharedMorning, level_work, level_work_exact,
        plan_morning, recipe_credit_rates, record_full_condition_value_exact,
        round_container_needs, round_level_outputs, round_level_outputs_exact,
    };

    /// Share a morning's work between the stock recipes, milking and slaughter. A level cuts carcasses at its speed in `speeds`, so
    /// a cut takes more of its work when it is short of tools (CK-783).
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn allocate_shared_morning(
        rules: &crate::rules_data::Rules,
        definition: &crate::BuildingType,
        building: &crate::BuildingState,
        building_index: usize,
        prices: &[u64],
        date: ck_sim::Date,
        estate: &[crate::daily_production::HoldSplit],
        herd_locks: &crate::contracts::PlaceEstateLocks,
        limits: &[Option<u64>],
        level_work: &[Vec<(u32, crate::fractions::Fraction)>],
        status_place: Option<&mut crate::PlaceState>,
        speeds: &CuttingSpeeds,
    ) -> Result<SharedMorning, crate::core_errors::DataError> {
        crate::daily_recipe::allocate_shared_morning(
            rules,
            definition,
            building,
            building_index,
            prices,
            date,
            estate,
            herd_locks,
            limits,
            level_work,
            status_place,
            speeds,
        )
    }

    /// The cutting that the levels can do in the work that they have left.
    #[inline]
    #[must_use]
    pub fn cutting_capacity(
        levels: &[(u32, crate::fractions::Fraction)],
        speeds: &CuttingSpeeds,
    ) -> crate::fractions::Fraction {
        crate::daily_recipe::cutting_capacity(levels, speeds)
    }

    /// Plan as [`plan_morning`] does, for a craft workshop whose store must also take the main goods already `planned` today,
    /// in thousandths by good (CK-657). With a `keeper` it is after supper: its keeping recipes alone are planned, as far as what they make finds
    /// room (CK-822).
    ///
    /// # Errors
    /// Returns an error for invalid state or a method mixing herd and stock recipes.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn plan_after(
        rules: &crate::rules_data::Rules,
        definition: &crate::BuildingType,
        building: &crate::BuildingState,
        prices: &[u64],
        month: u8,
        estate: &[crate::daily_production::HoldSplit],
        work_days: &[crate::fractions::Fraction],
        planned: &std::collections::BTreeMap<u32, u64>,
        keeper: Option<crate::daily_recipe::keeping::Keeper<'_>>,
    ) -> Result<MorningPlan, crate::core_errors::DataError> {
        crate::daily_recipe::plan_after(
            rules, definition, building, prices, month, estate, work_days, planned, keeper,
        )
    }

    /// Add full-condition recipe output at opening prices to this month's repair-value ring.
    #[inline]
    pub fn record_full_condition_value(
        rules: &crate::rules_data::Rules,
        prices: &[u64],
        building: &mut crate::BuildingState,
        outputs: &std::collections::BTreeMap<
            u32,
            std::collections::BTreeMap<String, crate::fractions::Fraction>,
        >,
        factors_pm: &std::collections::BTreeMap<u32, u16>,
    ) -> Option<()> {
        crate::daily_recipe::record_full_condition_value(
            rules, prices, building, outputs, factors_pm,
        )
    }

    /// Parts of `daily_recipe::keeping`.
    pub mod keeping {
        pub use crate::daily_recipe::keeping::{EveningSalting, Hour, Keeper, is_fresh};
    }
}

/// The steps of a day's production.
pub mod daily_stage {
    pub use crate::building_records::BuildingState;
    pub use crate::construction_rules::BuildingType;
    pub use crate::core_errors::DataError;
    pub use crate::rules_data::Rules;
}

/// The state of a place.
pub mod economy_state {
    pub use crate::economy_state::{EconomyState, PlaceState, set_clock};
}

/// The food worth of recipe goods.
pub mod food_credit {
    pub use crate::state_records::moves::CreditLot;
}

/// The arithmetic of meals.
pub mod food_energy {
    pub use crate::food_energy::rules_and_ledgers::{FoodEnergyRules, FoodHistory};
    pub use crate::population::{Sex, Stage};
    pub use crate::state_records::body::{NutrientStatus, nearest};

    /// Food energy rules, nutrient stores, and serialized history ledgers.
    pub mod rules_and_ledgers {
        pub use crate::state_records::body::FULL_STORE;
    }
}

/// The food of people on a trip.
pub mod food_expedition {
    pub use crate::food_expedition::meals::feed;
}

/// The food plans of homes.
pub mod food_plan {
    pub use crate::food_plan::{FLOUR, milling_active, ready_pantry};
    pub use crate::state_records::food::{
        AlmsDay, Delivery, Gap, GrainPlace, GrainSource, HomePlan, HomeWork, Kept, MilledBefore,
        UsableGrain,
    };

    /// The coming days of a home in runs of even days, and what the food that comes in leaves it lacking on them (CK-894).
    pub mod runs {
        pub use crate::state_records::food::{Run, Runs};
    }
}

/// What the rules say of foods, of the goods of clothing and of what burns first.
pub mod food_rules {
    pub use crate::food_rules::{
        ClothingGood, ProfileEntry, WeightEntry, class_burning_order, daily_need, is_market_food,
        profile_order, profile_weights, share_out,
    };
}

/// Fuel for homes, and what it leaves for work.
pub mod fuel {

    /// The fuel that homes can spare for work.
    pub mod after_homes {
        pub use crate::fuel::after_homes::answer;
        pub use crate::ledger_ops::{set_weighed, works_on_spare};
        pub use crate::rules_data::is_zero_procurement_input;
        pub use crate::state_records::fuel::{LookFuel, SpareFuel, SpareTallow};
    }

    /// A building's surplus fuel covers what the homes need until the fuel is made again (CK-757).
    pub mod surplus {
        pub use crate::fuel::surplus::{
            add_needs, days_to_cover, last_round_of, month_days, next_month, runs_of, seasons_of,
            surplus_shares, surplus_shares_in,
        };
        pub use crate::rules_data::is_home_fuel;
        pub use crate::state_records::fuel::{Homes, Origin, Rounds, SurplusDay};
    }
}

/// The grass of the day.
pub mod grazing {
    pub use crate::grazing::Grass;

    /// Feed every group at a place once from its grass, and let the weakest starve. The animals that the morning's butchers took
    /// have gone by now, and their part of the grass feeds the rest of their group.
    ///
    /// # Errors
    /// Returns an error for grass of another place or impossible herds.
    #[inline]
    pub fn feed(
        rules: &crate::rules_data::Rules,
        place: &mut crate::economy_state::PlaceState,
        grass: &Grass,
        date: ck_sim::Date,
    ) -> Result<crate::grazing::Hunger, crate::core_errors::DataError> {
        crate::grazing::feed(rules, place, grass, date)
    }
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::{
        Give, HerdTransfer, carcasses, herd_of_job, put_heads, share_pm, take_heads,
    };

    /// Forgets the condition of a species that a building no longer keeps.
    #[inline]
    pub fn clear_empty_herd(building: &mut crate::BuildingState, species: usize) {
        crate::herd_condition::clear_empty_herd(building, species);
    }
}

/// Household state.
pub mod household_state {
    pub use crate::household_state::PopState;
}

/// What the last person of a home leaves.
pub mod last_person_assets {
    pub use crate::last_person_assets::{
        Slot, account, check_lengths, fail, held, holds_nothing, nobody_left,
    };
}

/// Draws on stores, and what is held back of them.
pub mod ledger_ops {
    pub use crate::ledger_ops::{
        MICRO, daily_ownership, fuel_holding, fuel_year_need, fuel_year_target,
        no_building_fuel_reserves,
    };

    /// The comfort that homes want, by groups of goods.
    pub mod comfort {
        pub use crate::ledger_ops::comfort::{
            ComfortGroup, classes, comfort_groups, comfort_rows, exact_group_targets, group_of,
            known_shares, overflow, profile_rows, split,
        };
    }

    /// Parts of `night_soil`.
    pub mod night_soil {
        pub use crate::ledger_ops::night_soil::{Loads, output, overflow, shares, whole_units};
    }

    /// Opened feed that goes along with what is moved.
    pub mod open_feed {
        pub use crate::ledger_ops::open_feed::{follow, throw_away};
    }
}

/// Parts of `manure`.
pub mod manure {
    pub use crate::manure::{day_parts, good, may_gather, yearly_milli};
    pub use crate::method_rules::MANURE;
}

/// Prices, orders and wants.
pub mod market_data {
    pub use crate::market_data::{rehydrate_market_prices, resident_signals, visitor_signals};
}

/// Movement assets.
pub mod movement_assets {
    pub use crate::movement_assets::{end_worked_days, transfer_wage_claims};
}

/// Claims on local ore.
pub mod ore_claims {

    /// The longest way that the boat of a standing level goes to its cells (CK-741).
    ///
    /// # Errors
    /// Returns the rule that the level's claim or boat breaks.
    #[inline]
    pub fn standing_way(
        rules: &crate::Rules,
        land: Option<&crate::LandCounts>,
        method: &crate::Method,
        record: &crate::LevelRecord,
    ) -> Result<crate::state_records::work::BoatWay, &'static str> {
        crate::ore_claims::standing_way(rules, land, method, record)
    }
}

/// Where goods go that have no room.
pub mod overflow_routes {
    pub use crate::overflow_routes::{
        Reckoned, Rooms, alms_order, is_church, open_to_surplus, route_past_account,
        route_pop_surplus_aged, storehouse_accounts,
    };
}

/// Overflow settlement.
pub mod overflow_settlement {
    pub use crate::overflow_settlement::settle_own_output;
}

/// Who owns what part of a building.
pub mod ownership_shares {
    pub use crate::ownership_shares::{
        OwnershipRead, ReadonlyMemo, may_leave, owner_shares_readonly_all,
        owner_shares_readonly_all_into, resolve_owner_shares_for, resolved_owner_shares_readonly,
        single_owner_index, wide_shares,
    };
}

/// Parts of `population_moves`.
pub mod population_moves {
    pub use crate::population_moves::scaled_share;
}

/// Production ledgers.
pub mod production_ledgers {
    pub use crate::production_ledgers::PlaceProductionLedger;
}

/// The work of recipes.
pub mod recipe {
    pub use crate::ledger_ops::cuts_carcasses;

    /// Credits a building with what it made of a good, and carries the part of a unit.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn credit_output(
        rules: &crate::rules_data::Rules,
        building: &mut crate::building_records::BuildingState,
        output: &mut [u64],
        id: &str,
        milli: u64,
    ) -> Result<(), crate::core_errors::DataError> {
        crate::recipe::credit_output(rules, building, output, id, milli)
    }
}

/// Rules data.
pub mod rules_data {
    pub use crate::rules_data::{Rules, class_ranking, compare_effective_rate, missing_data};
}

/// The salting of meat and fish.
pub mod salting {
    pub use crate::method_rules::salts;
    pub use crate::rules_data::good;
    pub use crate::salting::room;
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::eaten_early::coming_loss;
    pub use crate::spoilage::{effective_rate, forecast_survivors, keep_days, multiplier};
    pub use crate::state_records::spoilage::{
        Ages, SCALE, daily_loss, moved_remainder, transfer_remainders,
    };

    /// `member_allowance` on whole kcal (CK-538 rule 19): whole units a ranked class member may fill in the remaining
    /// purpose room, the room held to what a perishable's keep days leave of the daily use after the lots already counted.
    #[inline]
    #[must_use]
    pub fn member_allowance_whole(
        room: u128,
        daily_use: u128,
        perishable_used: u128,
        contribution: u128,
        rate: u32,
    ) -> Option<u64> {
        crate::spoilage::member_allowance_whole(
            room,
            daily_use,
            perishable_used,
            contribution,
            rate,
        )
    }
}

/// What a place had before a move.
pub mod staged_assets {
    pub use crate::staged_assets::Snapshot;

    /// Transfer a pair inside an owned settlement transaction. On error the
    /// private economy may be partly changed; discard the transaction immediately.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn transfer_in_transaction(
        rules: &crate::rules_data::Rules,
        economy: &mut crate::economy_state::EconomyState,
        source: (usize, usize),
        destination: (usize, usize),
        snapshot: &mut Snapshot,
        people: u64,
    ) -> Result<Vec<u64>, crate::core_errors::DataError> {
        crate::staged_assets::transfer_in_transaction(
            rules,
            economy,
            source,
            destination,
            snapshot,
            people,
        )
    }
}

/// The calendar and the food of a year, as the start and the planner both reckon them.
pub mod start_formulas {
    pub use crate::start_formulas::{
        KEEPS_DAYS, MONTH_DAYS, YEAR_DAYS, fresh_goods, from_herds, month_part,
    };
}

/// The saved records of a place.
pub mod state_records {
    pub use crate::state_records::debit_storehouse;

    /// What the strength of workers does to their output.
    pub mod body {
        pub use crate::state_records::body::{
            ClothingState, StaffedActivity, delivery_effects, nearest, pooled_activity,
            scurvy_onset, shortage_fraction, vulnerability, vulnerability_validated,
        };
    }

    /// What a place knows of the goods of other cultures, as it is saved, and the rules of it.
    pub mod culture {
        pub use crate::state_records::culture::{
            Arrival, ArrivalSource, ArrivalTime, Comparison, CultureGood, CultureSample, Defaults,
            Outcome, Parameters, ProfileRow,
        };
    }

    /// The keeping work that is left for the evening, as it is saved.
    pub mod evening {
        pub use crate::state_records::evening::{
            EveningWork, Row, SavedAmount, keeps, read_rows, store,
        };
    }

    /// What a place knows today of the food and the grain of its homes.
    pub mod food {
        pub use crate::state_records::food::{
            AlmsDay, DAYS, Facts, Food, FoodDay, FoodLots, Hold, HomePlan, HomeWork, Kept, Lack,
            Lot, MilledBefore, Part, SEEN, Source, Wear, Work, daily_burn, day_of,
        };
    }

    /// Fuel for homes, and what it leaves for work.
    pub mod fuel {
        pub use crate::state_records::fuel::{Origin, SurplusDay};
    }

    /// Herd reserve, ownership and funded status orders.
    pub mod herds {
        pub use crate::state_records::herds::{Eater, Home, Mass, fail, unit_ticks};
    }

    /// What is counted of the food that homes ate and lost in a day.
    pub mod ledgers {
        pub use crate::state_records::ledgers::CellEnergy;
    }

    /// Saved records of people on the move, and of food credit on its way.
    pub mod moves {
        pub use crate::state_records::moves::CreditLot;
    }

    /// Spoilage.
    pub mod spoilage {
        pub use crate::state_records::spoilage::Ages;
    }

    /// Saved records of work: monthly rounding, orders, earnings, boats and jobs.
    pub mod work {
        pub use crate::state_records::work::{BoatWay, BoatWear};
    }
}

/// What comes into stores.
pub mod stock_receipts {
    pub use crate::stock_receipts::{
        HomeSize, building_room, pop_occupied_stock, pop_store_accepts, receive_pop,
        storehouse_room,
    };
}

/// The room of stores.
pub mod storage_capacity {
    pub use crate::storage_capacity::LiveCaps;
}

/// Feed from the stores.
pub mod stored_feed {
    pub use crate::state_records::herds::{Eater, Holder, Home, Mass, OpenFeed, fail, unit_ticks};
    pub use crate::stored_feed::Table;

    /// What the owners of a building have left of `free` units of a good, divided by their `shares` as if no animal had eaten of it.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn left_of(
        fed: Option<&std::collections::BTreeMap<u32, u64>>,
        free: u128,
        shares: &[u64],
    ) -> Result<Vec<u128>, &'static str> {
        crate::stored_feed::left_of(fed, free, shares)
    }

    /// How stored feed is divided among the animals that grazing leaves hungry, to the last whole tick of its weight (CK-887).
    pub mod ration {
        pub use crate::stored_feed::ration::{Ask, Lack, Worth, divide, eat};
    }
}

/// The suppers that a noon left to be eaten.
pub mod supper_state {
    pub use crate::supper_state::{
        PendingSupper, SupperPlace, SupperState, fail, household_pantries, pantry_interval,
    };
}

/// The inputs of recipes.
pub mod supply {
    pub use crate::state_records::supply::Input;
    pub use crate::supply::{cached_plan_arc_for_building, fill, holds_lasting_food, recipe_food};

    /// Shared reference to the cached planner result (zero-allocation hit path).
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn cached_plan_arc(
        rules: &crate::rules_data::Rules,
        place: &crate::PlaceState,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<
        std::sync::Arc<crate::state_records::supply::StockPlan>,
        crate::core_errors::DataError,
    > {
        crate::supply::cached_plan_arc(rules, place, index, prices, missing_entry)
    }

    /// The building's plan if its keeping recipes asked for nothing (CK-793), or none if its levels have no such recipe.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn plan_without_keeping(
        rules: &crate::rules_data::Rules,
        place: &crate::PlaceState,
        building: &crate::BuildingState,
        index: usize,
        prices: &[u64],
    ) -> Result<Option<crate::state_records::supply::StockPlan>, crate::core_errors::DataError>
    {
        crate::supply::plan_without_keeping(rules, place, building, index, prices)
    }

    /// What a workshop holds back.
    pub mod reserve {
        pub use crate::supply::reserve::workshop_month;
    }
}

/// Work to order.
pub mod to_order {
    pub use crate::ledger_ops::levels;
    pub use crate::state_records::work::Homes;
    pub use crate::to_order::room::{Promised, keep_what_fits, note_homes, promise, release};
    pub use crate::to_order::slow_by_condition;
}

/// The data of trade.
pub mod trade_data {
    pub use crate::trade_data::jobs::end_unstarted_jobs;
    pub use crate::trade_data::{
        JobKind, Need, PlaceTrade, good_index, let_go, number_held, take_apart, to_take_apart,
    };

    /// The trips under way.
    pub mod expedition {
        pub use crate::trade_data::expedition::cargo_and_pace::unit_load;
    }
}

/// Tools and upkeep.
pub mod upkeep {
    pub use crate::ledger_ops::wears_tools;
    pub use crate::upkeep::daily_tools::{
        DailyNeed, allocate_building_daily, forestry_own_wood_daily,
    };
    pub use crate::upkeep::tool_use::ToolUse;
    pub use crate::upkeep::{finish_daily, schedule_daily, schedule_daily_exact};
}

/// The wages that buildings offer.
pub mod wage_offers {
    pub use crate::wage_offers::business_value_at;
}

/// The plenty of waters.
pub mod water {
    pub use crate::method_rules::spread;
}

/// The workers' part of a building's stock.
pub mod workers_part {
    pub use crate::workers_part::{
        Crew, PartDay, Theirs, grow_with, growth, open_at_work, raw_growth,
    };
}

/// The earnings of workshops.
pub mod workshop_earnings {
    pub use crate::state_records::work::WorkshopEarnings;

    /// Charge the materials a workshop took from stock into its work. Its own products are not charged.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn materials(
        rules: &crate::rules_data::Rules,
        building: &mut crate::building_records::BuildingState,
        opened: &[u64],
        prices_milli: &[u64],
    ) -> Result<(), crate::core_errors::DataError> {
        crate::workshop_earnings::materials(rules, building, opened, prices_milli)
    }

    /// Units of a product an owner's household took home. Goods no household uses are not income.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn taken_home(
        rules: &crate::rules_data::Rules,
        building: &mut crate::building_records::BuildingState,
        good: usize,
        units: u64,
        price_milli: u64,
    ) -> Result<(), crate::core_errors::DataError> {
        crate::workshop_earnings::taken_home(rules, building, good, units, price_milli)
    }
}

/// The stores of workshops.
pub mod workshop_store {
    pub use crate::workshop_store::hold_room;
}
