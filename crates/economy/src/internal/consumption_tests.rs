//! What the moves of workers in `ck-economy-consumption` read of the private parts of this crate. Only tests make these moves, so it is in no production build.

pub use crate::local_employment::{JobBudget, fill_monthly_hiring, hiring_cap, leave_allowance};

/// Gives a worker of a pop to a job.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn assign_worker(
    place: &mut crate::economy_state::PlaceState,
    building_index: usize,
    pop_index: usize,
    count: u64,
) -> Result<(), crate::core_errors::DataError> {
    crate::local_employment::assign_worker(place, building_index, pop_index, count)
}

/// Lets one job with an offer hire in its turn.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
#[expect(
    clippy::too_many_arguments,
    reason = "It passes on the arguments of the function it opens."
)]
pub fn hire_offer_turn(
    rules: &crate::rules_data::Rules,
    place: &mut crate::economy_state::PlaceState,
    building: usize,
    job: &crate::method_rules::ProductionJob,
    offer: u64,
    open: u64,
    budget: u64,
    leave: &mut [u64],
) -> Result<(u64, u64), crate::core_errors::DataError> {
    crate::local_employment::hire_offer_turn(
        rules, place, building, job, offer, open, budget, leave,
    )
}

/// Lets one job of a special kind hire in its turn.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn hire_special_turn(
    place: &mut crate::economy_state::PlaceState,
    building: usize,
    job: &crate::method_rules::ProductionJob,
    open: u64,
    budget: u64,
) -> Result<(u64, u64), crate::core_errors::DataError> {
    crate::local_employment::hire_special_turn(place, building, job, open, budget)
}

/// Releases those who hold a job that is no longer there.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn release_excess_employment(
    place: &mut crate::economy_state::PlaceState,
) -> Result<(), crate::core_errors::DataError> {
    crate::local_employment::release_excess_employment(place)
}

/// Marks the job of those who moved.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn tag_moved_job(
    place: &mut crate::economy_state::PlaceState,
    building: usize,
    pop: usize,
    id: &str,
    count: u64,
) -> Result<(), crate::core_errors::DataError> {
    crate::local_employment::tag_moved_job(place, building, pop, id, count)
}
pub use crate::ownership_shares::{ForgottenOwner, resolve_emptied_pop};
pub use crate::population_moves::ensure_pop;

/// The average of two groups by their people, rounded down.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn weighted_average(
    old: u16,
    old_people: u64,
    moved: u16,
    moved_people: u64,
) -> Result<u16, crate::core_errors::DataError> {
    crate::population_moves::weighted_average(old, old_people, moved, moved_people)
}
pub use crate::recruitment::source_order;

/// How many people of a pop can be recruited.
#[inline]
#[must_use]
pub fn recruitable(requested: u64, workers: u64, dependents: u64, removable: u64) -> u64 {
    crate::recruitment::recruitable(requested, workers, dependents, removable)
}
pub use crate::rules_data::missing_data;
pub use crate::wages::pop_minimum_wage;

/// The holds on a building's goods, in goods order.
#[must_use]
pub fn building_rows(
    locks: &crate::contracts::PlaceEstateLocks,
    building: usize,
    goods: usize,
) -> Option<Vec<crate::state_records::HoldSplit>> {
    locks.building_rows(building, goods)
}

/// What tests call of the module of this name.
pub mod church_light {
    /// The units of a good that fill what a church's month of light lacks.
    #[must_use]
    pub fn month_lacks(lamps: u64, opened: u64, year: u16, supply: u128) -> u128 {
        crate::church_light::Month::new(lamps, opened, year).lacks(supply)
    }
}

/// What tests call of the module of this name.
pub mod after_homes {
    /// The home fuels that `building` holds free, less what its own purposes claim of whole and opened stock.
    ///
    /// `building` is the building as its estate locks leave it.
    ///
    /// # Errors
    /// Returns an error for invalid rules, records, prices or stock.
    #[inline]
    pub fn spare_fuel(
        rules: &crate::Rules,
        building: &crate::BuildingState,
        year: u16,
        prices: &[u64],
    ) -> Result<crate::state_records::fuel::SpareFuel, crate::DataError> {
        crate::fuel::after_homes::spare_fuel(rules, building, year, prices)
    }
}

/// What tests call of the module of this name.
pub mod daily_rounding {
    /// Post one level's exact output milliunits, rounding down over the month.
    #[inline]
    #[must_use]
    pub fn post_daily_output_fraction(
        state: &mut crate::RecipeState,
        level: u32,
        good: u32,
        amount: &crate::fractions::Fraction,
    ) -> Option<u64> {
        crate::daily_rounding::post_daily_output_fraction(state, level, good, amount)
    }
}

/// What tests call of the module of this name.
pub mod herds {
    /// The parts of one bundle: a year's bundle gathered over 365 or 366 days, in thousandths of full care.
    pub const BUNDLE: u64 = crate::state_records::herds::BUNDLE;

    /// Days between gathering and burning.
    pub const DRYING_DAYS: usize = crate::state_records::herds::DRYING_DAYS;
}

/// What tests call of the module of this name.
pub mod ledger_ops {
    /// Splits a fraction by weights.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn split_fraction(
        value: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<(u64, Option<crate::RecipeFraction>), crate::DataError> {
        crate::ledger_ops::split_fraction(value)
    }
}

/// What tests call of the module of this name.
pub mod local_employment {
    /// The workers of a home without a job.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn unemployed_workers(
        place: &crate::PlaceState,
        pop_index: usize,
    ) -> Result<u64, crate::DataError> {
        crate::local_employment::unemployed_workers(place, pop_index)
    }
}

/// What tests call of the module of this name.
pub mod ownership_shares {
    /// Memoized read-only equivalent of `resolve_owner_shares` sharing resolved entries and
    /// cumulative storehouse coverage across one immutable `PlaceState`.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn resolved_owner_shares_cached<'a>(
        place: &crate::PlaceState,
        building_index: usize,
        memo: &'a mut crate::ownership_shares::ReadonlyMemo,
    ) -> Result<&'a [u64], crate::DataError> {
        crate::ownership_shares::resolved_owner_shares_cached(place, building_index, memo)
    }
}

/// What tests call of the module of this name.
pub mod payday_credits {
    /// Pays one class of claims on a store.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "It passes on the arguments of the function it opens."
    )]
    pub fn settle_claim_class(
        rules: &crate::Rules,
        prices: &[u64],
        pops: &mut [crate::PopState],
        building: &mut crate::BuildingState,
        output: &mut [u64],
        claims: &mut [u64],
        allow_stock: bool,
        building_index: usize,
        overflow: &mut crate::state_records::moves::PendingOverflow,
    ) -> Result<(), crate::DataError> {
        crate::payday_credits::settle_claim_class(
            rules,
            prices,
            pops,
            building,
            output,
            claims,
            allow_stock,
            building_index,
            overflow,
        )
    }
}

/// What tests call of the module of this name.
pub mod repair_progress {
    /// Take the repair quota from producer pools, preserving every exact remainder.
    /// Manager pools retain their days. The plan records only work actually taken.
    ///
    /// # Errors
    /// Rejects inconsistent pools, staffing, saved plan or calendar data.
    #[inline]
    pub fn take_daily_repair_work(
        definition: &crate::BuildingType,
        building: &mut crate::BuildingState,
        pools: &[crate::JobPool],
        staffed_micro: &[u64],
        days_in_month: u8,
    ) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, crate::DataError> {
        crate::building_condition::repair_progress::take_daily_repair_work(
            definition,
            building,
            pools,
            staffed_micro,
            days_in_month,
        )
    }
}

/// What tests call of the module of this name.
pub mod room {
    /// Holds the room that the building's store has for these units by good when of its stock only `left` is still there.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn hold(
        rules: &crate::Rules,
        building: &mut crate::BuildingState,
        units: &std::collections::BTreeMap<u32, u64>,
        left: &[u64],
    ) -> Result<(), crate::DataError> {
        crate::to_order::room::hold(rules, building, units, left)
    }
}

/// What tests call of the module of this name.
pub mod stock_receipts {
    /// How many of `offered` units of its own make an ordinary building would keep if it held `stock`.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn own_make_accepts(
        rules: &crate::Rules,
        building: &crate::BuildingState,
        stock: &[u64],
        good: usize,
        offered: u64,
    ) -> Result<u64, crate::DataError> {
        crate::stock_receipts::own_make_accepts(rules, building, stock, good, offered)
    }

    /// The units of its own `good` that a building of any kind would keep now.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn own_store_room(
        rules: &crate::Rules,
        building: &crate::BuildingState,
        good: usize,
    ) -> Result<u64, crate::DataError> {
        crate::stock_receipts::own_store_room(rules, building, good)
    }
}

/// What tests call of the module of this name.
pub mod supply {
    /// What a building keeps of each good.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn building_targets(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        index: usize,
        prices: &[u64],
        missing_entry: &str,
    ) -> Result<Vec<crate::state_records::supply::Purpose>, crate::DataError> {
        crate::supply::building_targets(rules, place, index, prices, missing_entry)
            .map(|targets| targets.purposes)
    }
}

/// What tests call of the module of this name.
pub mod to_order {
    /// Whether what the building has begun to order fits its rules.
    #[inline]
    #[must_use]
    pub fn valid(
        rules: &crate::Rules,
        definition: &crate::BuildingType,
        building: &crate::BuildingState,
    ) -> bool {
        crate::to_order::valid(rules, definition, building)
    }
}

/// What tests call of the module of this name.
pub mod work {
    /// What is under one unit is counted in billionths.
    pub const UNIT: u64 = crate::state_records::work::UNIT;
}

/// What tests call of the module of this name.
pub mod workshop_earnings {
    /// Charge a month's structural upkeep, rounded once, half away from zero.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn upkeep(
        building: &mut crate::BuildingState,
        cost: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<(), crate::DataError> {
        crate::workshop_earnings::upkeep(building, cost)
    }
}

/// What tests call of the module of this name.
pub mod yearly_projection {
    /// Project all recipe methods together for business value, holding the herd at today's heads.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    #[inline]
    pub fn yearly_recipe_value(
        rules: &crate::Rules,
        definition: &crate::BuildingType,
        building: &crate::BuildingState,
        year: u16,
        month: u8,
        prices: &[u64],
    ) -> Result<ck_sim::exact_ratio::ExactRatio, crate::DataError> {
        crate::recipe::yearly_projection::yearly_recipe_value(
            rules, definition, building, year, month, prices,
        )
    }
}

/// The part of a unit that waits for the evening.
#[must_use]
pub fn saved_amount(
    saved: &crate::state_records::evening::SavedAmount,
) -> Option<crate::fractions::Fraction> {
    saved.value()
}

/// The work that fills the room of a store that keeps food.
///
/// # Errors
/// Returns an error for a recipe or a stock that does not fit the rules.
pub fn work_for_room(
    keeper: &crate::daily_recipe::keeping::Keeper<'_>,
    recipe: &crate::method_rules::Recipe,
    batches: &crate::fractions::Fraction,
    opened: impl FnOnce() -> Result<Vec<u64>, crate::DataError>,
    past: &mut Option<u64>,
) -> Result<Option<crate::fractions::Fraction>, crate::DataError> {
    keeper.work_for_room(recipe, batches, opened, past)
}

/// A lot with some units set aside, which go on losing beside it.
#[must_use]
pub fn lot_without(
    lot: &crate::state_records::food::Lot,
    units: u64,
) -> Option<crate::state_records::food::Lot> {
    lot.without(units)
}

/// How many buildings a memo has resolved.
#[must_use]
pub const fn memo_resolutions(memo: &crate::ownership_shares::ReadonlyMemo) -> usize {
    memo.resolutions
}

/// The shares of every building, and whether it is abandoned.
#[must_use]
pub fn memo_entries(memo: crate::ownership_shares::ReadonlyMemo) -> Vec<(Vec<u64>, bool)> {
    memo.into_entries()
}

/// The dry parts of a bundle, and what each of the coming days has dry.
#[must_use]
pub fn drying_parts(drying: &crate::state_records::herds::Drying) -> (u64, &[u64]) {
    (drying.carry, &drying.due)
}

/// Dung that dries, as it is given.
#[must_use]
pub const fn drying(carry: u64, due: Vec<u64>) -> crate::state_records::herds::Drying {
    crate::state_records::herds::Drying { due, carry }
}

/// A saved amount as an exact one.
#[must_use]
pub fn round_fraction(
    round: &crate::state_records::work::MonthlyRound,
) -> Option<crate::fractions::Fraction> {
    round.as_fraction()
}

/// How often a place has worked out its targets and its plans. None if a panic has poisoned the lock.
#[must_use]
pub fn cache_counts(cache: &crate::state_records::supply::Cache) -> Option<(usize, usize)> {
    let state = cache.0.lock().ok()?;
    Some((state.target_computations, state.plan_computations))
}

/// Makes a place work out its targets and plans each time. None if a panic has poisoned the lock.
#[must_use]
pub fn disable_cache(cache: &crate::state_records::supply::Cache) -> Option<()> {
    cache.0.lock().ok()?.disabled = true;
    Some(())
}

/// Whether a home with this much food ready and this daily burn lacks a meal of the coming sixty days.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn in_need(
    alms: &crate::state_records::food::AlmsDay,
    index: usize,
    food: u128,
    burn: u128,
) -> Result<bool, crate::DataError> {
    crate::state_records::food::in_need(alms, index, food, burn)
}

/// The units begun, by good and by whom they are for.
pub type Begun =
    std::collections::BTreeMap<u32, std::collections::BTreeMap<Option<u32>, crate::RecipeFraction>>;

/// The units that work to order has begun.
#[must_use]
pub const fn unfinished(orders: &crate::state_records::work::ToOrder) -> &Begun {
    &orders.unfinished
}

/// Sets the units that work to order has begun.
pub fn set_unfinished(orders: &mut crate::state_records::work::ToOrder, begun: Begun) {
    orders.unfinished = begun;
}

/// Books what the morning has planned to make to order.
///
/// # Errors
/// Returns an error for a plan that does not fit the building.
pub fn book_orders(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    state: &mut crate::RecipeState,
) -> Result<(), crate::DataError> {
    plan.book_orders(rules, definition, state)
}

/// What the morning's plan takes of each good.
///
/// # Errors
/// Returns an error for a plan that does not fit the building.
pub fn debits(
    plan: &crate::daily_recipe::MorningPlan,
    rules: &crate::Rules,
    building: &crate::BuildingState,
) -> Result<Vec<u64>, crate::DataError> {
    plan.debits(rules, building)
}

/// Gives a pop back the work that lapsed with it.
pub fn restore_lapsed(
    lapsed: &crate::state_records::deaths::LapsedWork,
    place: &mut crate::PlaceState,
    pop: usize,
) {
    lapsed.restore(place, pop);
}

/// Takes the whole team out of a vehicle, by herd species.
///
/// # Errors
/// Returns an error when their fleece is impossible.
pub fn take_team(
    vehicle: &mut crate::Vehicle,
    rules: &crate::Rules,
) -> Result<Vec<crate::herd_condition::HerdTransfer>, crate::DataError> {
    vehicle.take_team(rules)
}

/// Opened feed.
pub mod open_feed {
    use crate::state_records::herds::OpenFeed;

    /// The room that it takes.
    ///
    /// # Errors
    /// Returns an error for feed that does not fit the rules.
    pub fn volume_ml(feed: &OpenFeed, rules: &crate::Rules) -> Result<u128, crate::DataError> {
        feed.volume_ml(rules)
    }

    /// Opens feed of an age.
    pub fn set(feed: &mut OpenFeed, good: u32, ticks: u64, age: u128) {
        feed.set(good, ticks, age);
    }

    /// The loss that is still under one tick.
    #[must_use]
    pub fn age(feed: &OpenFeed, good: u32) -> u128 {
        feed.ages.get(good)
    }

    /// Whether a home may hold it.
    #[must_use]
    pub fn valid_at_home(feed: &OpenFeed, rules: &crate::Rules) -> bool {
        feed.valid_at_home(rules)
    }
}
