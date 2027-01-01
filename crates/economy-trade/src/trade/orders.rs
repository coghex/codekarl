//! Orders given to the economy from outside: a build and a trade.

use crate::{DataError, EconomyState, Rules, trade_data::expedition::Plan};

/// The orders that a test or the application gives in place of a trader's own look.
pub trait TradeOrders {
    /// Orders a build: a job of the pop `pop` of the place `place` to build a vehicle of kind `vehicle` (the rules' vehicle id), made at
    /// game hour `now`. The order is given (by a test, and by part D's choosing); the job takes at once whatever its trader holds of
    /// what it needs (r5 3.4). Returns the job's number.
    ///
    /// # Errors
    /// An unknown place, pop or vehicle, or a pop whose culture may not build the vehicle (the currach is for Irish pops, r47),
    /// leaving the state unchanged.
    fn order_build(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        vehicle: &str,
        now: u64,
    ) -> Result<u64, DataError>;

    /// Orders a trade: a job of the pop `pop` of the place `place` to carry out `plan`, made at game hour `now`. The plan is given (by
    /// a test, and by part D's choosing); the job reserves the plan's vehicles from now on (11b.2 rule 5) and takes at once whatever its
    /// trader holds of what it needs (r5 3.4). Returns the job's number.
    ///
    /// # Errors
    /// An unknown place or pop, a plan whose shape is wrong (see the saved-state check), or a vehicle that is not free, leaving the
    /// state unchanged.
    fn order_trade(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        plan: Plan,
        now: u64,
    ) -> Result<u64, DataError>;
}

impl TradeOrders for EconomyState {
    fn order_build(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        vehicle: &str,
        now: u64,
    ) -> Result<u64, DataError> {
        super::stock::order_build_of(self, rules, place, pop, vehicle, (None, now), None)
    }

    fn order_trade(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        plan: Plan,
        now: u64,
    ) -> Result<u64, DataError> {
        crate::expedition::order_trade_at(self, rules, place, pop, plan, now, None)
    }
}
