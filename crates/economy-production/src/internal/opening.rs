//! What `ck-economy-opening` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::live_caps::LiveCaps;
pub use crate::live_caps::building_good_cap;
pub use crate::live_caps::building_target_cap;
pub use crate::live_caps::receive_building;
pub use crate::live_caps::receive_storehouse;
pub use crate::live_caps::storehouse_good_cap;
pub use crate::opening_recipes::project_herds;
pub use crate::recipe::monthly_projection::MonthlyRecipeProjection;
pub use crate::recipe::monthly_projection::monthly_recipe_projection;
pub use crate::seasonal_accounts::seed_unpaid_work;
pub use crate::start_formulas::BuildingAssignment;
pub use crate::start_formulas::LevelOutput;
pub use crate::start_formulas::Short;
pub use crate::start_formulas::burns_only_fuel;
pub use crate::start_formulas::camp_building;
pub use crate::start_formulas::carried;
pub use crate::start_formulas::food_shares;
pub use crate::start_formulas::fuel_credit;
pub use crate::start_formulas::makes_clothing;
pub use crate::start_formulas::opening_output_for_records;
pub use crate::start_formulas::opening_output_of_herds;
pub use crate::start_formulas::starting_method_output;
pub use crate::supply::group::groups;
pub use crate::wage_offers::paid_share;
pub use ck_economy_herds_upkeep::internal::opening::*;

/// Parts of `daily_recipe`.
pub mod daily_recipe {
    pub use crate::daily_recipe::recipe_order;
    pub use ck_economy::internal::opening::daily_recipe::*;
}

/// Parts of `opening_hands`.
pub mod opening_hands {
    pub use crate::opening_hands::Crew;
    pub use crate::opening_hands::FreeHands;
    pub use crate::opening_hands::JobHands;
    pub use crate::opening_hands::LevelHands;
    pub use crate::opening_hands::Levels;
    pub use crate::opening_hands::crew;
    pub use crate::opening_hands::work_output;
    pub use crate::opening_hands::working_crew;
}

/// Parts of `recipe`.
pub mod recipe {
    pub use crate::recipe::Candidate;
    pub use crate::recipe::allocate;
}

/// Parts of `start_formulas`.
pub mod start_formulas {
    pub use crate::start_formulas::Division;
    pub use crate::start_formulas::FOOD;
    pub use crate::start_formulas::FUEL;
    pub use crate::start_formulas::LevelOutput;
    pub use crate::start_formulas::MONTH_DAYS;
    pub use crate::start_formulas::YEAR_DAYS;
    pub use crate::start_formulas::YEAR_KCAL;
    pub use crate::start_formulas::contribution;
    pub use crate::start_formulas::fresh_goods;
    pub use crate::start_formulas::from_herds;
    pub use crate::start_formulas::fuel_credit;
    pub use crate::start_formulas::month_part;
}

/// Parts of `supply`.
pub mod supply {
    pub use crate::supply::Walked;
    pub use crate::supply::walk_purposes;
}

/// Parts of `wage_offers`.
pub mod wage_offers {
    pub use crate::wage_offers::commit_wage_offers_for_days;
}
