//! The room of a store by its own yearly targets, as it stands. The modules below take the limits as [`ReceiptCaps`].

use crate::building_records::BuildingState;
use crate::contract_data::book::ContractBook;
use crate::core_errors::DataError;
use crate::household_rules::Good;
use crate::ledger_ops::made_room::{held_ml, held_units, made_room};
use crate::method_rules::RecipeInput;
use crate::ownership_shares::is_farm_like;
use crate::rules_data::{Rules, building_class_supply, missing_data};
use crate::spoilage::PlaceLoss;
use crate::spoilage::losses::spoil_place_with_caps;
use crate::state_records::supply::Purpose;
use crate::stock_receipts::{
    ProjectedStock, building_room, ordinary_make_accepts, receive_building_with_caps,
    receive_storehouse_with_caps, storehouse_room_with_caps,
};
use crate::storage_capacity::{
    ReceiptCaps, building_good_cap_with_caps, standing_places, storehouse_good_cap_with_caps,
    volume_used,
};
use crate::supply;

pub(crate) fn good_has_building_target_cap(
    rules: &Rules,
    definition: &crate::BuildingType,
    item: &Good,
) -> bool {
    let building_class = [
        "wood",
        "stone",
        "timber",
        "straw",
        "clay",
        "cut_stone",
        "lime",
        "tools",
    ]
    .iter()
    .any(|class| building_class_supply(rules, item, class) != 0);
    if building_class {
        return true;
    }
    let ordinary_class = ["tools", "container", "cordage"]
        .iter()
        .any(|class| item.category_supplied(class, 1) != 0);
    if ordinary_class {
        return true;
    }
    let matches_input = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => id == &item.id,
        RecipeInput::Class(id) => item.category_supplied(id, 1) != 0,
        RecipeInput::Butcher(_) | RecipeInput::Milk(_) | RecipeInput::Shear(_) => false,
    };
    definition
        .methods
        .iter()
        .flat_map(|method| method.recipes.iter().map(move |recipe| (method, recipe)))
        .filter(|(_, recipe)| matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)))
        .any(|(method, recipe)| {
            // Whoever orders the work brings its main input, so that no room is kept for that (CK-877).
            (method.made_to_order.is_none() && matches_input(&recipe.input))
                || recipe
                    .extra_inputs
                    .iter()
                    .any(|extra| matches_input(&extra.input))
        })
}

/// The most of a good that a building stores for its own work.
///
/// # Errors
/// Returns an error when the building does not fit the rules or a number overflows.
pub fn building_target_cap(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    target_cap(rules, building, good, |_| true)
}

/// The same cap in the year before the start, where no recipe has a target for fresh food (CK-775).
///
/// # Errors
/// Returns an error for a building or good without valid rules.
pub fn replayed_target_cap(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    target_cap(rules, building, good, |purpose| {
        !supply::is_fresh_food(&purpose.input, rules)
    })
}

pub(crate) fn target_cap(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    counts: impl Fn(&Purpose) -> bool,
) -> Result<u64, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("storage.cap".into(), "unknown building"))?;
    let item = rules
        .goods
        .get(good)
        .ok_or_else(|| missing_data("storage.cap".into(), "unknown good"))?;
    if !good_has_building_target_cap(rules, definition, item) {
        return Ok(0);
    }
    let prices = rules
        .goods
        .iter()
        .map(|item| item.base_price)
        .collect::<Vec<_>>();
    let mut targets = supply::annual_targets(rules, definition, building, 768, &prices)?;
    targets.retain(counts);
    supply::target_cap_bounded(rules, building, &prices, good, &targets)
}

/// Reusable per-building context for repeated `building_room` queries over the same building.
pub struct BuildingRoomContext<'a> {
    place: &'a crate::PlaceState,
    building_index: usize,
    definition: Option<&'a crate::BuildingType>,
    base_prices: &'a [u64],
    capacity_ml: u128,
    used_volume: Option<u128>,
    net_capacity_ml: Option<u128>,
    standing: Option<u128>,
    base_targets: Option<std::sync::Arc<Vec<Purpose>>>,
}

impl<'a> BuildingRoomContext<'a> {
    /// The room of a building of `capacity_ml`. Nothing is counted before it is asked for.
    pub fn new(
        rules: &'a Rules,
        place: &'a crate::PlaceState,
        building_index: usize,
        capacity_ml: u128,
        base_prices: &'a [u64],
    ) -> Self {
        let building = &place.buildings[building_index];
        let definition = rules.buildings.iter().find(|item| item.id == building.kind);
        Self {
            place,
            building_index,
            definition,
            base_prices,
            capacity_ml,
            used_volume: None,
            net_capacity_ml: None,
            standing: None,
            base_targets: None,
        }
    }

    fn good_cap(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        good: &Good,
        good_index: usize,
    ) -> Result<u64, DataError> {
        let definition = self
            .definition
            .ok_or_else(|| missing_data("storage.cap".into(), "unknown building"))?;
        let target_cap = if good_has_building_target_cap(rules, definition, good) {
            let targets = if let Some(targets) = &self.base_targets {
                targets
            } else {
                let computed = supply::cached_base_annual_targets(
                    rules,
                    self.place,
                    self.building_index,
                    definition,
                    self.base_prices,
                )?;
                self.base_targets.insert(computed)
            };
            supply::target_cap_bounded(rules, building, self.base_prices, good_index, targets)?
        } else {
            0
        };
        if matches!(building.kind.as_str(), "barn" | "granary") {
            if good.stacked_outside
                || rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == good.id)
            {
                return Ok(target_cap);
            }
            if building.kind == "granary" {
                let mut category = Some(good.category.as_str());
                let mut is_grain = false;
                for _ in 0..=rules.categories.len() {
                    let Some(id) = category else { break };
                    if id == "grain" {
                        is_grain = true;
                        break;
                    }
                    category = rules
                        .categories
                        .iter()
                        .find(|node| node.id == id)
                        .and_then(|node| node.parent.as_deref());
                }
                return Ok(if is_grain { u64::MAX } else { target_cap });
            }
            return Ok(u64::MAX);
        }
        let days = match building.kind.as_str() {
            kind if is_farm_like(kind) || kind == "lumber_camp" => 60_u128,
            "monastery" | "nunnery" | "demesne" => 730,
            _ => 0,
        };
        if days == 0 {
            return Ok(target_cap);
        }
        let standing = if let Some(places) = self.standing {
            places
        } else {
            let places = standing_places(rules, building)?;
            self.standing = Some(places);
            places
        };
        let cap = u128::from(good.pop_limit_milli)
            .checked_mul(standing)
            .and_then(|value| value.checked_mul(days))
            .ok_or_else(|| missing_data("storage.cap".to_owned(), "building good cap overflow"))?
            / (450 * 1000);
        let cap = u64::try_from(cap)
            .map_err(|_| missing_data("storage.cap".to_owned(), "building good cap exceeds u64"))?;
        Ok(cap
            .max(target_cap)
            .max(made_room(rules, building, good_index)?))
    }

    /// The volume still free in a building that is not a storehouse.
    ///
    /// # Errors
    /// Returns an error when an amount is too large to count.
    pub fn free_ml(&mut self, rules: &Rules) -> Result<u128, DataError> {
        let building = &self.place.buildings[self.building_index];
        let used_volume = if let Some(used) = self.used_volume {
            used
        } else {
            let used = volume_used(rules, &building.stock, None)?;
            self.used_volume = Some(used);
            used
        };
        let net_capacity_ml = *self
            .net_capacity_ml
            .get_or_insert_with(|| self.capacity_ml.saturating_sub(held_ml(rules, building)));
        Ok(net_capacity_ml.saturating_sub(used_volume))
    }

    /// How many of `units` of a good the building would take in.
    ///
    /// # Errors
    /// Returns an error for a store that does not fit the rules.
    ///
    /// # Panics
    /// It does not in practice: the room is reckoned just before it is read.
    pub fn room(&mut self, rules: &Rules, good_index: usize, units: u64) -> Result<u64, DataError> {
        let building = &self.place.buildings[self.building_index];
        if building.storehouse_accounts.is_some() {
            let mut preview = building.clone();
            return units
                .checked_sub(receive_building(rules, &mut preview, good_index, units)?)
                .ok_or_else(|| missing_data("storage.room".into(), "room overflow"));
        }
        let good = rules.goods.get(good_index).ok_or_else(|| {
            missing_data("storage.good".to_owned(), "good index is outside rules")
        })?;
        let cap = self.good_cap(rules, building, good, good_index)?;
        let good_cap = cap.saturating_sub(held_units(building, good_index));
        let stored_good = *building.stock.get(good_index).ok_or_else(|| {
            missing_data(
                "storage.stock".to_owned(),
                "stock dimensions do not match goods",
            )
        })?;
        let cap_room = good_cap.saturating_sub(stored_good);
        let volume_room = self.free_ml(rules)?;
        let by_volume = if good.stacked_outside || good.volume_ml == 0 {
            units
        } else {
            u64::try_from((volume_room / u128::from(good.volume_ml)).min(u128::from(u64::MAX)))
                .expect("bounded by u64::MAX")
        };
        Ok(units.min(cap_room).min(by_volume))
    }
}

/// The caps of a store as it stands.
pub struct LiveCaps;

impl ReceiptCaps for LiveCaps {
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        building_target_cap(rules, building, good)
    }

    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        crate::daily_capacity::good_cap(rules, building, good)
    }
}

/// The most of a good that a building stores.
///
/// # Errors
/// Returns an error when the good or the building does not fit the rules, or a number overflows.
pub fn building_good_cap(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
) -> Result<u64, DataError> {
    building_good_cap_with_caps(rules, building, good_index, &LiveCaps)
}

/// The most of a good that a storehouse stores.
///
/// # Errors
/// Returns an error when the good or the storehouse does not fit the rules, or a number overflows.
pub fn storehouse_good_cap(
    rules: &Rules,
    building: &BuildingState,
    good_index: usize,
) -> Result<u64, DataError> {
    storehouse_good_cap_with_caps(rules, building, good_index, &LiveCaps)
}

/// Put a good into the store of a building and give what found no room.
///
/// # Errors
/// Returns an error when the good or the store does not fit the rules, or a number overflows.
pub fn receive_building(
    rules: &Rules,
    building: &mut BuildingState,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    receive_building_with_caps(rules, building, good_index, offered, &LiveCaps)
}

/// The units of a good that an ordinary building's store would take now from outside, as `receive_building` takes them.
///
/// # Errors
/// Returns an error for a store that does not fit the rules.
pub fn receipt_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    building_room(rules, building, good, u64::MAX, &LiveCaps)
}

/// The units of its own `good` that an ordinary building's store would take now.
pub(crate) fn own_make_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    ordinary_make_accepts(rules, building, &building.stock, good, u64::MAX, &LiveCaps)
}

/// How many of `offered` units of its own make an ordinary building would keep if it held `stock`.
pub(crate) fn own_make_accepts(
    rules: &Rules,
    building: &BuildingState,
    stock: &[u64],
    good: usize,
    offered: u64,
) -> Result<u64, DataError> {
    ordinary_make_accepts(rules, building, stock, good, offered, &LiveCaps)
}

/// The units that a storehouse would take now for a pop's account, or for its common stock.
///
/// # Errors
/// Returns an error for a storehouse that does not fit the rules.
pub fn storehouse_room(
    rules: &Rules,
    building: &BuildingState,
    account_pop: Option<usize>,
    good: usize,
) -> Result<u64, DataError> {
    storehouse_room_with_caps(rules, building, account_pop, good, &LiveCaps)
}

/// The units of its own `good` that a building of any kind would keep now.
pub(crate) fn own_store_room(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    if building.storehouse_accounts.is_some() {
        storehouse_room(rules, building, None, good)
    } else {
        own_make_room(rules, building, good)
    }
}

/// As [`own_store_room`], once the units in `opened`, by good, have left the store.
pub(crate) fn own_store_room_without(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    opened: &[u64],
) -> Result<u64, DataError> {
    let mut left = ProjectedStock {
        stock: building.stock.clone(),
        communal: building
            .storehouse_accounts
            .as_ref()
            .map(|accounts| accounts.communal.clone()),
    };
    left.take_out(opened)?;
    left.own_make_accepts(rules, building, good, u64::MAX, &LiveCaps)
}

/// Put a good into a storehouse, on the account of a pop or on the common one, and give what found no room.
///
/// # Errors
/// Returns an error when the accounts are missing or do not fit the rules, or a number overflows.
pub fn receive_storehouse(
    rules: &Rules,
    building: &mut BuildingState,
    account_pop: Option<usize>,
    good_index: usize,
    offered: u64,
) -> Result<u64, DataError> {
    receive_storehouse_with_caps(rules, building, account_pop, good_index, offered, &LiveCaps)
}

/// Route newly produced units into their own building and mark only those that fit as make.
///
/// Returns the overflow, which remains available for the normal routing order.
///
/// # Errors
/// Returns an error for invalid saved stock, an unknown good or overflowing balances.
pub fn receive_own_make(
    rules: &Rules,
    building: &mut BuildingState,
    good: usize,
    offered: u64,
) -> Result<u64, DataError> {
    crate::receive_own_make_with_caps(rules, building, good, offered, &LiveCaps)
}

/// Apply a place's spoilage pass with the limits of its stores as they stand, and reconcile its estate and repair claims.
///
/// # Errors
/// Returns an error for inconsistent stock, ages or claims.
pub fn spoil_place(
    rules: &Rules,
    place: &mut crate::PlaceState,
    contracts: &mut ContractBook,
) -> Result<PlaceLoss, DataError> {
    spoil_place_with_caps(rules, place, contracts, &LiveCaps)
}

#[cfg(test)]
mod building_room_context_tests {
    use super::*;
    use crate::receipt_capacity_ml;

    #[test]
    fn cap_overflow_reports_storage_cap_before_volume_overflow_and_retains_targets() {
        let mut rules = crate::fixtures::shipped();
        let oats = crate::fixtures::good(&rules, "oats");
        let barley = crate::fixtures::good(&rules, "barley");
        let straw = crate::fixtures::good(&rules, "straw");
        let mut place = crate::fixtures::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let method_idx = def.methods.iter().position(|m| !m.jobs.is_empty()).unwrap();
        place.buildings[farm].method_levels = vec![0; def.methods.len()];
        place.buildings[farm].method_levels[method_idx] = 8_000;
        place.buildings[farm].stock[oats] = u64::MAX;
        place.buildings[farm].stock[barley] = u64::MAX;
        rules.goods[oats].stacked_outside = false;
        rules.goods[barley].stacked_outside = false;
        rules.goods[oats].volume_ml = u64::MAX;
        rules.goods[barley].volume_ml = u64::MAX;
        rules.goods[oats].pop_limit_milli = u64::MAX;

        let base_prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
        let mut ctx = BuildingRoomContext::new(&rules, &place, farm, u128::MAX, &base_prices);
        // Cap overflow must fire before stored-volume overflow (`storage.cap`, not `storage.volume`).
        let err = ctx.room(&rules, oats, 1).unwrap_err();
        assert_eq!(err.entry, "storage.cap");
        assert!(ctx.used_volume.is_none());

        // For an eligible good with normal stock/cap, base_targets is lazily cached and retained.
        let mut normal_rules = crate::fixtures::shipped();
        let mut normal_place = crate::fixtures::place(&normal_rules, 1);
        let normal_farm =
            crate::swap_tests::add_building(&normal_rules, &mut normal_place, "farm", 1);
        let normal_prices: Vec<u64> = normal_rules.goods.iter().map(|g| g.base_price).collect();
        let cap = receipt_capacity_ml(&normal_rules, &normal_place.buildings[normal_farm]).unwrap();
        let mut ok_ctx = BuildingRoomContext::new(
            &normal_rules,
            &normal_place,
            normal_farm,
            cap,
            &normal_prices,
        );
        assert!(ok_ctx.base_targets.is_none());
        let _ = ok_ctx.room(&normal_rules, oats, 1).unwrap();
        assert!(ok_ctx.base_targets.is_none());
        let _ = ok_ctx.room(&normal_rules, straw, 1).unwrap();
        let first_arc = std::sync::Arc::clone(ok_ctx.base_targets.as_ref().unwrap());
        let _ = ok_ctx.room(&normal_rules, straw, 2).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &first_arc,
            ok_ctx.base_targets.as_ref().unwrap()
        ));
        normal_rules.goods[oats].pop_limit_milli = 0;
    }
}
