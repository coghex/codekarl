//! Spoilage behavior tests.

use super::{
    Ages, forecast_market_payment, forecast_market_receipts, forecast_survivors, member_allowance,
    multiplier, spoil_pantry, spoil_place, spoil_pop, stock_loss_order, validate_modifiers,
};
use super::{daily_loss, effective_rate, keep_days, moved_remainder};

mod holdings;
mod keep_days_lookup;
mod rates;
