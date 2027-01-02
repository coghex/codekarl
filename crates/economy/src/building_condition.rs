//! Exact structural calculations shared by building upkeep and collapse.

use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

mod collapse;
mod condition_state;
mod condition_value;
pub(crate) mod repair_economics;
mod repair_planning;
pub(crate) mod repair_progress;
mod repair_reserves;
mod ruins;
mod tool_allocation;
mod upkeep_draw;

pub use collapse::CollapseGeometry;
pub use collapse::CollapsePlan;
pub use collapse::collapsing_storehouse_group;
pub use collapse::plan_collapse;
pub use collapse::plan_downsize;
pub use collapse::prepare_collapse_geometry;
pub use collapse::prepare_downsize_geometry;

pub use condition_state::ConditionUpdate;
pub use condition_state::StructuralCondition;
pub(crate) use condition_state::apply_month;
pub(crate) use condition_state::book_repair;
pub use condition_state::condition_factor;
pub use condition_state::update_condition;

pub use condition_value::ProductionValueRing;
pub use condition_value::UpkeepValue;
pub use condition_value::building_class_ranking;
pub(crate) use condition_value::building_class_ranking_with_supply;
pub use condition_value::building_class_supply;
pub(crate) use condition_value::cheapest_building_class_member;
pub(crate) use condition_value::class_reference_price;
pub(crate) use condition_value::compare_class_rate;
pub use condition_value::forecast_annual_maintenance_cost;
pub use condition_value::structural_tool_reference_price;

pub use repair_economics::RepairEconomics;
pub use repair_economics::has_filled_producer;
pub(crate) use repair_economics::producer_pool_indices;
pub use repair_economics::producer_workday_price;
pub use repair_economics::refresh_repair_intent;
pub use repair_economics::repair_economics;
pub use repair_economics::repair_economics_for_building;
pub use repair_economics::standing_units;

pub use repair_planning::RepairAmount;
pub use repair_planning::RepairCommitment;
pub use repair_planning::RepairIntent;
pub use repair_planning::RepairInventory;
pub use repair_planning::RepairPlan;
pub use repair_planning::RepairSource;
pub use repair_planning::RepairSources;
pub(crate) use repair_planning::commitment;
pub use repair_planning::eligible_repair_sources;
pub use repair_planning::install_repair_plan;
pub use repair_planning::plan_repair_from_classes;
pub use repair_planning::plan_repair_from_selected_goods;
pub use repair_planning::remaining_repair_materials;
pub use repair_planning::reserve_repair_good;
pub use repair_planning::reserve_repair_needs;
pub(crate) use repair_planning::take_day;

pub use repair_progress::RepairProgress;
pub use repair_progress::RepairRequirements;
pub use repair_progress::clip_repair_to_stock;
pub use repair_progress::repair_progress;
pub use repair_progress::repair_requirements;
pub use repair_progress::repair_reserve_milli;
pub use repair_progress::repair_work_take;
pub use repair_progress::take_daily_repair_work;

pub use repair_reserves::RepairDebit;
pub use repair_reserves::RepairReserveLot;
pub(crate) use repair_reserves::apply_estate_capture;
pub(crate) use repair_reserves::commit_repair_building;
pub(crate) use repair_reserves::reserved_building_pantry;
pub use repair_reserves::split_repair_debits;

pub use ruins::Ruin;
pub use ruins::decay_ruins;
pub use ruins::ruin_expired;
pub use ruins::ruin_has_away_reference;

pub use tool_allocation::PreferredTool;
pub use tool_allocation::ProductionTools;
pub use tool_allocation::StructuralTools;
pub use tool_allocation::allocate_production_tools;
pub use tool_allocation::combine_production_factors;
pub use tool_allocation::compare_production_tool_alternatives;
pub use tool_allocation::draw_structural_tools;
pub use tool_allocation::preferred_production_tool;
pub use tool_allocation::production_level_factor;
pub use tool_allocation::production_tool_factor;

pub use upkeep_draw::BuildingMaintenanceIngredient;
pub use upkeep_draw::MaintenanceDraw;
pub use upkeep_draw::PlaceStructuralMaterials;
pub use upkeep_draw::PreparedStructuralUpkeep;
pub use upkeep_draw::StructuralClassDraw;
pub use upkeep_draw::StructuralDraw;
pub use upkeep_draw::StructuralMaterials;
pub use upkeep_draw::StructuralUpkeepOutcome;
pub use upkeep_draw::UpkeepPrepaid;
pub use upkeep_draw::draw_building_maintenance;
pub use upkeep_draw::draw_building_structural_class;
pub use upkeep_draw::draw_building_structural_materials;
pub use upkeep_draw::draw_building_structural_upkeep;
pub use upkeep_draw::draw_place_structural_materials;
pub use upkeep_draw::prepare_place_structural_upkeep;
