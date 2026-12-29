//! Simple tools from a place's own ground: a stone and a stick that people pick up when they lack iron (CK-778).
//!
//! Nobody owns, stores, orders or pays for them.

use crate::{
    BTreeMap, EconomyState, LandCounts, Method, PlaceState, Rules,
    building_condition::building_class_supply,
};

#[cfg(test)]
mod tests;

/// What people can pick up on their place's own ground. It is worked out from the land and the rules, is not saved and does not
/// participate in state equality. Every building of a place has the same answer.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalTools {
    /// Some stone can be dug from the ground.
    pub stone: bool,
    /// Some wood grows on the ground.
    pub wood: bool,
}

impl PartialEq for LocalTools {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for LocalTools {}

impl LocalTools {
    /// What a place's own ground gives. It counts no stock, level, digging right or outside reach.
    #[must_use]
    pub fn of(rules: &Rules, land: &LandCounts) -> Self {
        let supplies = |id: &str, class: &str| {
            rules
                .goods
                .iter()
                .find(|good| good.id == id)
                .is_some_and(|good| building_class_supply(rules, good, class) > 0)
        };
        let stone = rules.dug_goods.iter().any(|dug| {
            building_class_supply(rules, &rules.goods[dug.good], "stone") > 0
                && crate::digging::ground_limit(dug, land) > 0
        });
        let wood = rules
            .buildings
            .iter()
            .flat_map(|building| &building.methods)
            // A method dug by the day yields its dug good alone.
            .filter(|method| method.dug_by_the_day.is_none())
            .any(|method| {
                method
                    .annual_output
                    .iter()
                    .chain(&method.byproducts)
                    .any(|(id, &amount)| {
                        amount > 0 && supplies(id, "wood") && grows(rules, method, id, land)
                    })
            });
        Self { stone, wood }
    }

    /// Whether people can make do with a stone and a stick.
    #[must_use]
    pub const fn both(self) -> bool {
        self.stone && self.wood
    }
}

/// Whether some of the place's own ground suits a method that yields `good`, even if it is taken or too small for a level.
fn grows(rules: &Rules, method: &Method, good: &str, land: &LandCounts) -> bool {
    if !crate::water_access(land, &method.id) {
        return false;
    }
    // A by-product comes with any of the method's products.
    let suits = |terrain: &String| {
        let Some(values) = rules.suitability.get(terrain) else {
            return false;
        };
        let suits = |id: &String| {
            values
                .get(id)
                .or_else(|| values.get(&method.suitability))
                .is_some_and(|&value| value > 0)
        };
        if let Some((good, _)) = method.annual_output.get_key_value(good) {
            suits(good)
        } else {
            method.annual_output.keys().any(suits)
        }
    };
    match method.resource.as_str() {
        // The water itself is the ground of a method that no dry place can use.
        "none" | "sea" => !crate::water_access(&LandCounts::default(), &method.id),
        "usable_land" => land
            .fertility_pm
            .iter()
            .any(|(terrain, &fertility)| fertility > 0 && suits(terrain)),
        "forest" | "bog" => {
            land.land_cells.get(&method.resource).copied().unwrap_or(0) > 0
                && suits(&method.resource)
        }
        material => land.material_pm.get(material).copied().unwrap_or(0) > 0,
    }
}

/// Gives every building of the place its ground's answer; a place without land has neither.
pub(crate) fn fill_place(rules: &Rules, land: Option<&LandCounts>, place: &mut PlaceState) {
    let local = land.map_or_else(LocalTools::default, |land| LocalTools::of(rules, land));
    for building in &mut place.buildings {
        building.local_tools = local;
    }
}

/// Works out every place's answer again from its land: at the game's start, at its loading, and before each noon.
pub fn fill(rules: &Rules, land_by_place: &BTreeMap<String, LandCounts>, state: &mut EconomyState) {
    for place in &mut state.places {
        fill_place(rules, land_by_place.get(&place.id), place);
    }
}
