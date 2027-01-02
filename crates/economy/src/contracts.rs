//! Contract timing and the whole-unit part of recurring payments.

#[cfg(test)]
use ck_sim::{Canonical, Reader};
use ck_sim::{Date, GameTime};

#[cfg(test)]
mod tests;

pub(crate) mod asset_stage;
mod closeout;
mod contract_book;
pub(crate) mod contract_records;
mod credit_and_rewards;
mod estate_locks;
pub(crate) mod estate_settlement;
pub(crate) mod keeper_payments;
mod kinds;
pub(crate) mod noon_stage;
mod other_food;
mod schedules;
mod settlement_book;
mod term_end;
mod world_assets;
mod world_settlement;

pub use crate::animal_lots::{AnimalLot, Arrivals, Stand};
pub use crate::herd_condition::HerdTransfer;
pub use asset_stage::HerdReceipt;
pub use asset_stage::PlaceAssetStage;
pub use asset_stage::Receipt;
pub use asset_stage::StageAllowances;
pub use asset_stage::estate_lock;

pub use closeout::ClosedDirection;
pub use closeout::CloseoutHost;
pub use closeout::DebtResolution;
pub use closeout::NamedRemainder;
pub use closeout::Substitute;
pub use closeout::SubstitutePayment;
pub use closeout::allocate_substitutes;
pub use closeout::base_from_value;
pub use closeout::book_principal;
pub use closeout::close_direction;
pub use closeout::contract_price_milli;
pub use closeout::pay_named_closeout;
pub use closeout::pay_substitutes;
pub use closeout::quantity_value;
pub use closeout::resolve_debt;
pub use closeout::rounding_tolerance;
pub use closeout::settle_estate_direction;
pub use closeout::successor_loan;
pub use closeout::whole_share;

pub use contract_records::BundleItem;
pub use contract_records::Contract;
pub use contract_records::ContractBook;
pub use contract_records::Direction;
pub use contract_records::OrderedBundle;
pub use contract_records::PrincipalPart;
pub use contract_records::Resource;
pub use contract_records::TermItem;

pub use credit_and_rewards::CleanYear;
pub use credit_and_rewards::Credit;
pub use credit_and_rewards::FoodReference;
pub use credit_and_rewards::completion_reward;
pub use credit_and_rewards::month_food_reference;
pub use credit_and_rewards::opening_credit;

pub use estate_locks::EstateHold;
pub use estate_locks::PlaceEstateLocks;

pub use estate_settlement::EstateAssets;
pub use estate_settlement::release_settled_estates;
pub use estate_settlement::release_settled_estates_in_world;
pub(crate) use estate_settlement::release_vehicles;
pub use estate_settlement::settle_held_contracts;
pub use estate_settlement::settle_held_contracts_in_world;

pub use keeper_payments::pay_keeper_debts;
pub use keeper_payments::pay_keeper_wages;
#[cfg(test)]
pub(crate) use keeper_payments::{pay_keeper_debts_traced, pay_keeper_wages_traced};

pub use kinds::ContractKind;
pub use kinds::ForcedEnd;
pub use kinds::LimitWindow;
pub use kinds::MatchTiming;
pub use kinds::NewCounter;
pub use kinds::NewLimit;
pub use kinds::Protection;
pub use kinds::RenderShare;

pub use noon_stage::MatchPolicy;
pub use noon_stage::Offer;
pub use noon_stage::match_in_world;
pub use noon_stage::run_noon_stage;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use noon_stage::run_noon_stage_owned;
#[cfg(test)]
pub(crate) use noon_stage::run_noon_stage_traced;
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) use noon_stage::run_noon_stage_traced_with_stages;

pub use schedules::Period;
pub use schedules::Schedule;
pub use schedules::TermCarry;
pub use schedules::first_monthly_due;
pub use schedules::next_monthly_due;

pub use world_assets::WorldAssets;

#[cfg(test)]
pub(crate) use contract_book::commit_initial;
pub(crate) use contract_book::match_offers;
pub(crate) use contract_book::pending_forced_ends;
pub(crate) use contract_book::reconcile_good_locks;
pub use contract_book::reconcile_herd_step;
pub use world_settlement::InitialPaymentHost;
pub use world_settlement::SettlementHost;
pub use world_settlement::run_due_and_close_stage;
pub use world_settlement::run_due_stage;
pub use world_settlement::settle_existing_in_world;
pub use world_settlement::settle_pending_in_world;
