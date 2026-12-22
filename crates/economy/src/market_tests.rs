//! Market M1 (CK-473@r7) comprehensive unit and integration coverage.
//!
//! Covers every rule and coverage item of CK-473@r7:
//! - worked example step by step, price ladder, quotes at seller's valuation;
//! - non-monotone quantity (1..3 fail, 4 passes, 5 fails), infeasible runner-up dropped,
//!   earlier winner exhausting seller demand, hardwood for funded cart job beside heat order,
//!   two buyers with overlapping basket re-quoted lower, skipping cheapest incompatible sale;
//! - caravan as seller paid in two goods cut to `assigns_home`, two-good payment into funded
//!   routes, two alternative fuels sharing one heat order, save/load preserving per-pop orders;
//! - equal bids to higher status, two-surplus payment, unwanted good skipped, payment rounded up,
//!   paying from own open sale in both settle orders, pool cutting by volume then weight and
//!   stopping one place while neighbour continues, direct neighbour vs 2-hop neighbour, hungry pop
//!   food-only, tiers before gaps, head into herd, fuel in loads, caravan full lifecycle,
//!   CK-445 §5.1 receipt order;
//! - two trading groups and caravans away from home on 1 thread and 8 threads;
//! - rollback and error precedence through the public daily step on 1 thread and 8 threads.

use std::collections::BTreeMap;

use ck_sim::{Canonical, Date, Reader};

use super::expedition_tests::{at, hours, the_plan, tick, two_places};
use super::market::{
    MarketFill, ParticipantKind, PlacePool, asking_price, run_noon_market_traced, willing_price,
};
use super::swap_tests::{
    CLERGY, PEASANT, THIRD, add_building, capacity, cattle_farm, exchange, good, head, herd_rules,
    own, place, rules, set_price, settle_the_rest, small, spare, stock, target, want,
};
use super::*;

mod caravans_and_upkeep;
mod neighbours_and_save_reload;
mod prices_and_baskets;
mod settlement_and_pools;
mod support;
mod tiers_and_herds;

use support::{ample_pool, clean_market_rules, exact_pool, pl_r, place_n, run_single};
