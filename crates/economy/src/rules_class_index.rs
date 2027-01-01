//! Derived category, good-id, and building-definition lookup index for an immutable [`Rules`].

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use crate::trade_data::expedition::Mode;
use crate::{BuildingType, Rules};

/// Pre-sorted cargo dimensions for one packable good in [`crate::trade_data::expedition::LegFit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackedGoodTemplate {
    /// Index in `rules.goods`.
    pub(crate) good: usize,
    /// Weight per unit in grams.
    pub(crate) weight_g: u64,
    /// Cargo space per unit in millilitres (or `aboard_ml` for driven animals carried by water).
    pub(crate) space_ml: u64,
}

/// Precomputed per-[`Mode`] packer order and animal classification for [`crate::trade_data::expedition::LegFit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegFitModeTemplate {
    /// Packable goods sorted in exact `Item::placed_before` order.
    pub(crate) packed: Vec<PackedGoodTemplate>,
    /// Animal good indices driven on foot (non-empty only for [`Mode::Land`]).
    pub(crate) driven: Vec<usize>,
    /// Animal good indices that cannot be loaded on this mode.
    pub(crate) refused: Vec<usize>,
    /// All animal good indices (rejected if carried as supplies on any mode).
    pub(crate) species_goods: Vec<usize>,
}

impl LegFitModeTemplate {
    /// Build the exact packer order and animal classification for `rules` and `mode`.
    #[must_use]
    pub(crate) fn build(rules: &Rules, mode: Mode) -> Self {
        let mut sortable: Vec<(u8, u64, u64, usize)> = Vec::with_capacity(rules.goods.len());
        let mut driven = Vec::new();
        let mut refused = Vec::new();
        let mut species_goods = Vec::new();
        for (good, item) in rules.goods.iter().enumerate() {
            let species = rules
                .herd_species
                .iter()
                .position(|species| species.animal == item.id);
            if let Some(species) = species {
                species_goods.push(good);
                if mode == Mode::Land {
                    driven.push(good);
                    continue;
                }
                let animal = &rules.herd_species[species].animal;
                if let Some(info) = rules.expedition.driven(animal) {
                    sortable.push((1, info.aboard_ml, item.weight_g, good));
                } else {
                    refused.push(good);
                }
            } else {
                sortable.push((2, item.volume_ml, item.weight_g, good));
            }
        }
        sortable.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(b.1.cmp(&a.1))
                .then(b.2.cmp(&a.2))
                .then(a.3.cmp(&b.3))
        });
        let packed = sortable
            .into_iter()
            .map(|(_, space_ml, weight_g, good)| PackedGoodTemplate {
                good,
                weight_g,
                space_ml,
            })
            .collect();
        Self {
            packed,
            driven,
            refused,
            species_goods,
        }
    }
}

/// Derived lookup tables cached lazily on [`crate::supply::RulesIdentity`].
///
/// Shares the immutability contract of [`crate::supply::RulesIdentity`]: `goods` and `buildings`
/// are treated as immutable once indexed, and cloning [`Rules`] or calling
/// [`Rules::invalidate_derived_caches`] resets both this index and `supply::Cache`.
/// Building-class overrides (`rules.building_class_values`), live fuel supply values, and
/// `LegFit` cargo dimensions are validated or read live without heap allocation on the common path
/// so in-place mutations remain immediately visible.
#[derive(Debug)]
pub(crate) struct RulesClassIndex {
    goods_len: usize,
    buildings_len: usize,
    category_members: HashMap<String, Vec<(usize, u128)>>,
    good_indices_by_id: HashMap<String, Vec<usize>>,
    fuel_indices: Vec<usize>,
    is_fuel: Vec<bool>,
    tools_supply: Vec<u128>,
    market_foods: Vec<usize>,
    caloric_non_animal: Vec<usize>,
    /// Caloric non-animal goods carrying the `"fuel"` tag paired with whether their fuel supply
    /// was zero when `market_foods` was built, keeping `market_foods()` exact under live fuel edits.
    caloric_fuel_candidates: Vec<(usize, bool)>,
    /// Exact snapshot of packing-relevant fields so `leg_fit_template()` never serves stale data.
    leg_fit_goods: Vec<(String, u64, u64)>,
    leg_fit_herds: Vec<String>,
    leg_fit_animals: Vec<(String, u64)>,
    leg_fit_land: LegFitModeTemplate,
    leg_fit_water: LegFitModeTemplate,
    building_by_id: HashMap<String, usize>,
}

impl RulesClassIndex {
    /// Build the exact lookup index from `rules`.
    #[must_use]
    pub(crate) fn build(rules: &Rules) -> Self {
        let mut categories = BTreeSet::new();
        let mut good_indices_by_id: HashMap<String, Vec<usize>> =
            HashMap::with_capacity(rules.goods.len());
        for (index, good) in rules.goods.iter().enumerate() {
            good_indices_by_id
                .entry(good.id.clone())
                .or_default()
                .push(index);
            for tag in &good.tags {
                categories.insert(tag.as_str());
            }
        }

        let mut category_members = HashMap::with_capacity(categories.len());
        for &category in &categories {
            let mut members = Vec::new();
            for (index, good) in rules.goods.iter().enumerate() {
                let supply = good.category_supplied(category, 1);
                if supply != 0 {
                    members.push((index, supply));
                }
            }
            if !members.is_empty() {
                category_members.insert(category.to_owned(), members);
            }
        }

        let fuel_indices: Vec<usize> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(index, good)| good.tags.iter().any(|tag| tag == "fuel").then_some(index))
            .collect();
        let mut is_fuel = vec![false; rules.goods.len()];
        for &index in &fuel_indices {
            is_fuel[index] = true;
        }
        let mut tools_supply = vec![0_u128; rules.goods.len()];
        if let Some(members) = category_members.get("tools") {
            for &(index, supply) in members {
                tools_supply[index] = supply;
            }
        }

        let mut building_by_id = HashMap::with_capacity(rules.buildings.len());
        for (index, def) in rules.buildings.iter().enumerate() {
            building_by_id.entry(def.id.clone()).or_insert(index);
        }

        let live = crate::live_species(rules);
        let mut caloric_non_animal = Vec::new();
        let mut caloric_fuel_candidates = Vec::new();
        let mut market_foods = Vec::new();
        for good in 0..rules.goods.len() {
            if rules.goods[good].food_value() > 0 && live[good].is_none() {
                caloric_non_animal.push(good);
                let fuel_zero = rules.goods[good].category_supplied("fuel", 1) == 0;
                if is_fuel[good] {
                    caloric_fuel_candidates.push((good, fuel_zero));
                }
                if fuel_zero {
                    market_foods.push(good);
                }
            }
        }
        let leg_fit_goods = rules
            .goods
            .iter()
            .map(|g| (g.id.clone(), g.weight_g, g.volume_ml))
            .collect();
        let leg_fit_herds = rules
            .herd_species
            .iter()
            .map(|s| s.animal.clone())
            .collect();
        let leg_fit_animals = rules
            .expedition
            .animals
            .iter()
            .map(|a| (a.animal.clone(), a.aboard_ml))
            .collect();
        let leg_fit_land = LegFitModeTemplate::build(rules, Mode::Land);
        let leg_fit_water = LegFitModeTemplate::build(rules, Mode::Water);

        Self {
            goods_len: rules.goods.len(),
            buildings_len: rules.buildings.len(),
            category_members,
            good_indices_by_id,
            fuel_indices,
            is_fuel,
            tools_supply,
            market_foods,
            caloric_non_animal,
            caloric_fuel_candidates,
            leg_fit_goods,
            leg_fit_herds,
            leg_fit_animals,
            leg_fit_land,
            leg_fit_water,
            building_by_id,
        }
    }

    #[inline]
    fn matches_goods(&self, rules: &Rules) -> bool {
        self.goods_len == rules.goods.len()
    }

    #[inline]
    fn matches_goods_and_herds(&self, rules: &Rules) -> bool {
        self.goods_len == rules.goods.len()
            && self.leg_fit_herds.len() == rules.herd_species.len()
            && self
                .leg_fit_herds
                .iter()
                .zip(&rules.herd_species)
                .all(|(id, s)| s.animal == *id)
    }

    #[inline]
    fn matches_leg_fit(&self, rules: &Rules) -> bool {
        self.leg_fit_goods.len() == rules.goods.len()
            && self.leg_fit_herds.len() == rules.herd_species.len()
            && self.leg_fit_animals.len() == rules.expedition.animals.len()
            && self
                .leg_fit_goods
                .iter()
                .zip(&rules.goods)
                .all(|((id, w, v), g)| g.weight_g == *w && g.volume_ml == *v && g.id == *id)
            && self
                .leg_fit_herds
                .iter()
                .zip(&rules.herd_species)
                .all(|(id, s)| s.animal == *id)
            && self
                .leg_fit_animals
                .iter()
                .zip(&rules.expedition.animals)
                .all(|((id, ml), a)| a.aboard_ml == *ml && a.animal == *id)
    }

    #[inline]
    fn matches_buildings(&self, rules: &Rules) -> bool {
        self.buildings_len == rules.buildings.len()
    }
}

/// Merge sorted `base` members (with live `overrides` applied) and sorted `extras`
/// in canonical `good_index` order without allocating.
fn visit_merged_members<E>(
    rules: &Rules,
    base: &[(usize, u128)],
    overrides: &std::collections::BTreeMap<String, u64>,
    extras: &[(usize, u128)],
    mut f: impl FnMut(usize, u128) -> Result<(), E>,
) -> Result<(), E> {
    let mut bi = 0;
    let mut ei = 0;
    while bi < base.len() || ei < extras.len() {
        let take_base = match (base.get(bi), extras.get(ei)) {
            (Some(&(b_idx, _)), Some(&(e_idx, _))) => b_idx < e_idx,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if take_base {
            let (good_index, base_supply) = base[bi];
            bi += 1;
            let supply = overrides
                .get(&rules.goods[good_index].id)
                .map_or(base_supply, |&v| u128::from(v));
            if supply != 0 {
                f(good_index, supply)?;
            }
        } else {
            let (good_index, supply) = extras[ei];
            ei += 1;
            f(good_index, supply)?;
        }
    }
    Ok(())
}

impl Rules {
    /// Reset derived runtime caches (class lookup index, supply-cache identity and the rules for forecasts, `Self::judging`)
    /// after mutating the rules in place.
    pub fn invalidate_derived_caches(&mut self) {
        self.supply_rules_identity = crate::supply::RulesIdentity::default();
    }

    #[inline]
    pub(crate) fn class_index(&self) -> &RulesClassIndex {
        self.supply_rules_identity.class_index(self)
    }

    /// Invoke `f` for each `(good_index, supply)` member of `class` in canonical goods order.
    pub(crate) fn for_each_category_member<E>(
        &self,
        class: &str,
        mut f: impl FnMut(usize, u128) -> Result<(), E>,
    ) -> Result<(), E> {
        if class == "fuel" {
            return self.for_each_fuel_member(f);
        }
        let index = self.class_index();
        if index.matches_goods(self) {
            if let Some(members) = index.category_members.get(class) {
                for &(good_index, supply) in members {
                    f(good_index, supply)?;
                }
            }
            return Ok(());
        }
        for (good_index, good) in self.goods.iter().enumerate() {
            let supply = good.category_supplied(class, 1);
            if supply != 0 {
                f(good_index, supply)?;
            }
        }
        Ok(())
    }

    /// Invoke `f` for each `(good_index, supply)` member of building maintenance `class`
    /// in canonical goods order, merging live `building_class_values` overrides without
    /// heap allocation whenever at most 16 untagged override members exist.
    pub(crate) fn for_each_building_class_member<E>(
        &self,
        class: &str,
        mut f: impl FnMut(usize, u128) -> Result<(), E>,
    ) -> Result<(), E> {
        const STACK_EXTRAS: usize = 16;
        let overrides = self.building_class_values.get(class);
        let index = self.class_index();
        if index.matches_goods(self) {
            let base = index
                .category_members
                .get(class)
                .map_or(&[][..], Vec::as_slice);
            let Some(overrides) = overrides else {
                for &(good_index, supply) in base {
                    f(good_index, supply)?;
                }
                return Ok(());
            };
            let mut stack_extras = [(0_usize, 0_u128); STACK_EXTRAS];
            let mut stack_len = 0_usize;
            let mut spill_extras: Option<Vec<(usize, u128)>> = None;
            for (good_id, &override_value) in overrides {
                if override_value == 0 {
                    continue;
                }
                if let Some(indices) = index.good_indices_by_id.get(good_id) {
                    for &good_index in indices {
                        if base.binary_search_by_key(&good_index, |&(i, _)| i).is_err() {
                            let entry = (good_index, u128::from(override_value));
                            if let Some(vec) = &mut spill_extras {
                                vec.push(entry);
                            } else if stack_len < STACK_EXTRAS {
                                stack_extras[stack_len] = entry;
                                stack_len += 1;
                            } else {
                                let mut vec = Vec::with_capacity(STACK_EXTRAS + 4);
                                vec.extend_from_slice(&stack_extras);
                                vec.push(entry);
                                spill_extras = Some(vec);
                            }
                        }
                    }
                }
            }
            if let Some(mut extras) = spill_extras {
                extras.sort_unstable_by_key(|&(good_index, _)| good_index);
                return visit_merged_members(self, base, overrides, &extras, f);
            }
            if stack_len > 1 {
                stack_extras[..stack_len].sort_unstable_by_key(|&(good_index, _)| good_index);
            }
            return visit_merged_members(self, base, overrides, &stack_extras[..stack_len], f);
        }
        for (good_index, good) in self.goods.iter().enumerate() {
            let supply = overrides
                .and_then(|values| values.get(&good.id))
                .map_or_else(|| good.category_supplied(class, 1), |&v| u128::from(v));
            if supply != 0 {
                f(good_index, supply)?;
            }
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn for_each_fuel_member<E>(
        &self,
        mut f: impl FnMut(usize, u128) -> Result<(), E>,
    ) -> Result<(), E> {
        let index = self.class_index();
        if index.matches_goods(self) {
            for &good_index in &index.fuel_indices {
                let good = &self.goods[good_index];
                let supply = if good.supplies.is_empty() {
                    1000
                } else {
                    u128::from(*good.supplies.get("fuel").unwrap_or(&1000))
                };
                if supply != 0 {
                    f(good_index, supply)?;
                }
            }
            return Ok(());
        }
        for (good_index, good) in self.goods.iter().enumerate() {
            let supply = good.category_supplied("fuel", 1);
            if supply != 0 {
                f(good_index, supply)?;
            }
        }
        Ok(())
    }

    /// The heat that a unit of a good supplies.
    #[inline]
    #[must_use]
    pub fn fuel_supply(&self, good_index: usize) -> u128 {
        let index = self.class_index();
        if index.matches_goods(self) {
            if !index.is_fuel.get(good_index).copied().unwrap_or(false) {
                return 0;
            }
            let good = &self.goods[good_index];
            return if good.supplies.is_empty() {
                1000
            } else {
                u128::from(*good.supplies.get("fuel").unwrap_or(&1000))
            };
        }
        self.goods
            .get(good_index)
            .map_or(0, |good| good.category_supplied("fuel", 1))
    }

    #[inline]
    pub(crate) fn is_home_fuel(&self, good_index: usize) -> bool {
        self.fuel_supply(good_index) > 0
            && self
                .goods
                .get(good_index)
                .is_some_and(|good| good.category == "fuel")
    }

    #[inline]
    pub(crate) fn tools_supply(&self, good_index: usize) -> u128 {
        let index = self.class_index();
        if index.matches_goods(self) {
            return index.tools_supply.get(good_index).copied().unwrap_or(0);
        }
        self.goods
            .get(good_index)
            .map_or(0, |good| good.category_supplied("tools", 1))
    }

    #[inline]
    pub(crate) fn good_index_by_id(&self, id: &str) -> Option<usize> {
        let index = self.class_index();
        if index.matches_goods(self) {
            return index
                .good_indices_by_id
                .get(id)
                .and_then(|indices| indices.first().copied());
        }
        self.goods.iter().position(|good| good.id == id)
    }

    #[inline]
    pub(crate) fn market_foods(&self) -> Cow<'_, [usize]> {
        let index = self.class_index();
        if index.matches_goods_and_herds(self) {
            if index
                .caloric_fuel_candidates
                .iter()
                .all(|&(good, was_zero)| (self.fuel_supply(good) == 0) == was_zero)
            {
                return Cow::Borrowed(&index.market_foods);
            }
            return Cow::Owned(
                index
                    .caloric_non_animal
                    .iter()
                    .copied()
                    .filter(|&good| self.fuel_supply(good) == 0)
                    .collect(),
            );
        }
        let live = crate::live_species(self);
        Cow::Owned(
            (0..self.goods.len())
                .filter(|&good| crate::food_lots::is_market_food(self, &live, good))
                .collect(),
        )
    }

    #[inline]
    pub(crate) fn leg_fit_template(&self, mode: Mode) -> Cow<'_, LegFitModeTemplate> {
        let index = self.class_index();
        if index.matches_leg_fit(self) {
            return Cow::Borrowed(match mode {
                Mode::Land => &index.leg_fit_land,
                Mode::Water => &index.leg_fit_water,
            });
        }
        Cow::Owned(LegFitModeTemplate::build(self, mode))
    }

    /// The building type of this kind.
    #[inline]
    #[must_use]
    pub fn building_def(&self, kind: &str) -> Option<&BuildingType> {
        let index = self.class_index();
        if index.matches_buildings(self) {
            return index
                .building_by_id
                .get(kind)
                .and_then(|&idx| self.buildings.get(idx));
        }
        self.buildings.iter().find(|item| item.id == kind)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use ck_sim::exact_ratio::ExactRatio;

    use crate::{
        building_condition, fuel,
        supply::{Input, Purpose, target_cap_bounded},
    };

    fn collect_category(rules: &crate::Rules, class: &str) -> Vec<(usize, u128)> {
        let mut out = Vec::new();
        let _ = rules.for_each_category_member::<()>(class, |i, s| {
            out.push((i, s));
            Ok(())
        });
        out
    }

    fn collect_building_class(rules: &crate::Rules, class: &str) -> Vec<(usize, u128)> {
        let mut out = Vec::new();
        let _ = rules.for_each_building_class_member::<()>(class, |i, s| {
            out.push((i, s));
            Ok(())
        });
        out
    }

    #[test]
    fn clone_resets_class_index_and_in_place_building_overrides_stay_live() {
        let mut rules = crate::fixtures::rules();
        let before = collect_category(&rules, "fuel");
        assert!(!before.is_empty());

        let mut cloned = rules.clone();
        let extra_index = cloned.goods.len();
        let mut extra = cloned.goods[0].clone();
        extra.id = "test_clone_fuel".into();
        extra.tags = vec!["fuel".into()];
        extra.supplies = BTreeMap::from([("fuel".into(), 2500)]);
        cloned.goods.push(extra);
        assert_eq!(cloned.fuel_supply(extra_index), 2500);
        assert!(collect_category(&cloned, "fuel").contains(&(extra_index, 2500)));

        // Mutating building_class_values IN PLACE on already-indexed rules must take effect immediately.
        let fuel_id = cloned.goods[extra_index].id.clone();
        assert!(
            collect_building_class(&cloned, "fuel")
                .iter()
                .any(|&(idx, _)| idx == extra_index)
        );
        cloned
            .building_class_values
            .entry("fuel".into())
            .or_default()
            .insert(fuel_id, 0);
        assert!(
            !collect_building_class(&cloned, "fuel")
                .iter()
                .any(|&(idx, _)| idx == extra_index)
        );
        // Adding overrides for untagged goods also takes effect immediately in canonical order.
        let first_id = rules.goods[0].id.clone();
        let third_id = rules.goods[2].id.clone();
        let synthetic = rules
            .building_class_values
            .entry("synthetic_override_class".into())
            .or_default();
        synthetic.insert(third_id, 500);
        synthetic.insert(first_id, 750);
        assert_eq!(
            collect_building_class(&rules, "synthetic_override_class"),
            vec![(0, 750), (2, 500)]
        );
        assert_eq!(collect_category(&rules, "fuel"), before);
    }

    #[test]
    fn invalidate_derived_caches_reflects_pop_and_push_replacement() {
        let mut rules = crate::fixtures::rules();
        let last_index = rules.goods.len() - 1;
        // Warm both goods and buildings indices before replacing the last entries.
        let _ = rules.fuel_supply(last_index);
        let last_building_id = rules.buildings.last().unwrap().id.clone();
        assert!(rules.building_def(&last_building_id).is_some());

        let popped = rules.goods.pop().unwrap();
        let mut replacement = popped;
        replacement.id = "replacement_nonfuel".into();
        replacement.tags.clear();
        replacement.supplies.clear();
        rules.goods.push(replacement);

        let mut popped_building = rules.buildings.pop().unwrap();
        popped_building.id = "replacement_building".into();
        rules.buildings.push(popped_building);

        rules.invalidate_derived_caches();

        let expected_fuel: Vec<(usize, u128)> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let s = g.category_supplied("fuel", 1);
                (s != 0).then_some((i, s))
            })
            .collect();
        assert_eq!(collect_category(&rules, "fuel"), expected_fuel);
        assert_eq!(rules.fuel_supply(last_index), 0);
        let mut stock = vec![0_u64; rules.goods.len()];
        stock[last_index] = 10;
        assert_eq!(fuel::fuel_holding(&rules, &stock, 0).unwrap(), 0);
        assert!(rules.building_def(&last_building_id).is_none());
        assert!(rules.building_def("replacement_building").is_some());
    }

    #[test]
    fn class_index_matches_direct_scan_for_all_categories_and_building_classes() {
        let rules = crate::fixtures::rules();
        let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
        let mut classes = BTreeSet::from([
            "fuel".to_owned(),
            "tools".to_owned(),
            "wood".to_owned(),
            "stone".to_owned(),
            "cordage".to_owned(),
            "container".to_owned(),
            "nonexistent_class".to_owned(),
        ]);
        for class in rules.building_class_values.keys() {
            classes.insert(class.clone());
        }
        for class in &classes {
            let expected_cat: Vec<(usize, u128)> = rules
                .goods
                .iter()
                .enumerate()
                .filter_map(|(i, g)| {
                    let s = g.category_supplied(class, 1);
                    (s != 0).then_some((i, s))
                })
                .collect();
            assert_eq!(collect_category(&rules, class), expected_cat);

            let expected_bldg: Vec<(usize, u128)> = rules
                .goods
                .iter()
                .enumerate()
                .filter_map(|(i, g)| {
                    let s = building_condition::building_class_supply(&rules, g, class);
                    (s != 0).then_some((i, s))
                })
                .collect();
            assert_eq!(collect_building_class(&rules, class), expected_bldg);

            let ranked =
                fuel::class_ranking(&rules, &prices, class, &BTreeMap::new(), false).unwrap();
            let cheapest =
                fuel::cheapest_class_member(&rules, &prices, class, &BTreeMap::new()).unwrap();
            assert_eq!(cheapest.map(|(i, _)| i), ranked.first().copied());

            let bldg_ranked =
                building_condition::building_class_ranking(&rules, &prices, class).unwrap();
            let bldg_cheapest =
                building_condition::cheapest_building_class_member(&rules, &prices, class).unwrap();
            assert_eq!(bldg_cheapest.map(|(i, _)| i), bldg_ranked.first().copied());
        }
    }

    #[test]
    fn cheapest_and_target_cap_bounded_validate_quality_and_prices() {
        let rules = crate::fixtures::rules();
        let fuel_members = collect_category(&rules, "fuel");
        assert!(fuel_members.len() >= 2);
        let (first_idx, _) = fuel_members[0];
        let (second_idx, _) = fuel_members[1];
        let first_id = rules.goods[first_idx].id.clone();
        let second_id = rules.goods[second_idx].id.clone();

        let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
        prices[first_idx] = 100_000;
        prices[second_idx] = 1;

        for bad_id in [first_id, second_id] {
            let bad_quality = BTreeMap::from([(bad_id, 0_u64)]);
            assert_eq!(
                fuel::cheapest_class_member(&rules, &prices, "fuel", &bad_quality),
                Err(crate::missing_data(
                    "class.quality".to_owned(),
                    "quality must be positive",
                ))
            );
            let mut place = crate::swap_tests::place(&rules, 1);
            let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
            let purpose = Purpose {
                input: Input::Class {
                    id: "fuel".into(),
                    quality: bad_quality,
                },
                target: ExactRatio::from(10_u64),
                daily_use: None,
                backed: BTreeMap::new(),
                makes: Vec::new(),
            };
            assert_eq!(
                target_cap_bounded(
                    &rules,
                    &place.buildings[farm],
                    &prices,
                    second_idx,
                    std::slice::from_ref(&purpose),
                ),
                Err(crate::missing_data(
                    "class.quality".to_owned(),
                    "quality must be positive",
                ))
            );
        }

        // Also test a later non-winning zero-quality member after a valid cheaper first member.
        prices[first_idx] = 1;
        prices[second_idx] = 100_000;
        let later_bad = BTreeMap::from([(rules.goods[second_idx].id.clone(), 0_u64)]);
        assert_eq!(
            fuel::cheapest_class_member(&rules, &prices, "fuel", &later_bad),
            Err(crate::missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ))
        );

        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let short_prices = &prices[..prices.len() - 1];
        assert_eq!(
            fuel::cheapest_class_member(&rules, short_prices, "fuel", &BTreeMap::new()),
            Err(crate::missing_data(
                "class.prices".to_owned(),
                "price dimensions do not match goods",
            ))
        );
        assert_eq!(
            target_cap_bounded(
                &rules,
                &place.buildings[farm],
                short_prices,
                second_idx,
                &[Purpose {
                    input: Input::Class {
                        id: "fuel".into(),
                        quality: BTreeMap::new(),
                    },
                    target: ExactRatio::from(10_u64),
                    daily_use: None,
                    backed: BTreeMap::new(),
                    makes: Vec::new(),
                }],
            ),
            Err(crate::missing_data(
                "class.prices".to_owned(),
                "price dimensions do not match goods",
            ))
        );
    }

    #[test]
    fn target_cap_bounded_preserves_ranked_spoilage_error_precedence() {
        let mut rules = crate::fixtures::rules();
        let fuel_members = collect_category(&rules, "fuel");
        assert!(fuel_members.len() >= 2);
        let (first_idx, _) = fuel_members[0];
        let (second_idx, _) = fuel_members[1];
        let first_id = rules.goods[first_idx].id.clone();
        let second_id = rules.goods[second_idx].id.clone();

        let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
        prices[first_idx] = 100_000;
        prices[second_idx] = 1;

        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let farm_def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        rules.goods[first_idx].tags.push("test_conflict_a".into());
        rules.goods[first_idx].tags.push("test_conflict_b".into());
        rules.goods[second_idx].tags.push("test_conflict_a".into());
        rules.goods[second_idx].tags.push("test_conflict_b".into());
        farm_def
            .spoil_pm
            .classes
            .insert("test_conflict_a".into(), 900);
        farm_def
            .spoil_pm
            .classes
            .insert("test_conflict_b".into(), 1100);
        rules.invalidate_derived_caches();

        // Quality validation must still precede spoilage validation.
        let bad_quality_purpose = Purpose {
            input: Input::Class {
                id: "fuel".into(),
                quality: BTreeMap::from([(first_id.clone(), 0_u64)]),
            },
            target: ExactRatio::from(10_u64),
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
        };
        assert_eq!(
            target_cap_bounded(
                &rules,
                &place.buildings[farm],
                &prices,
                second_idx,
                &[bad_quality_purpose],
            ),
            Err(crate::missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ))
        );

        // With valid quality, ranked order checks cheaper second_idx before first_idx.
        let valid_purpose = Purpose {
            input: Input::Class {
                id: "fuel".into(),
                quality: BTreeMap::new(),
            },
            target: ExactRatio::from(10_u64),
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
        };
        let err = target_cap_bounded(
            &rules,
            &place.buildings[farm],
            &prices,
            second_idx,
            &[valid_purpose],
        )
        .unwrap_err();
        assert!(
            err.problem.contains(&second_id),
            "expected cheaper member {second_id} error first, got: {err}"
        );
        assert!(!err.problem.contains(&first_id));
    }

    #[test]
    fn target_cap_bounded_building_class_preserves_ranked_and_tie_error_precedence_with_live_override()
     {
        let mut rules = crate::fixtures::rules();
        let fuel_members = collect_category(&rules, "fuel");
        assert!(fuel_members.len() >= 2);
        let (first_idx, _) = fuel_members[0];
        let (second_idx, _) = fuel_members[1];
        let first_id = rules.goods[first_idx].id.clone();
        let second_id = rules.goods[second_idx].id.clone();

        // Warm index first, then add an untagged live override member into a synthetic building class.
        let _ = rules.fuel_supply(first_idx);
        let class_name = "synthetic_bldg_err";
        let overrides = rules
            .building_class_values
            .entry(class_name.into())
            .or_default();
        overrides.insert(first_id.clone(), 1000);
        overrides.insert(second_id.clone(), 1000);

        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let farm_def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        rules.goods[first_idx].tags.push("bldg_conflict_a".into());
        rules.goods[first_idx].tags.push("bldg_conflict_b".into());
        rules.goods[second_idx].tags.push("bldg_conflict_a".into());
        rules.goods[second_idx].tags.push("bldg_conflict_b".into());
        farm_def
            .spoil_pm
            .classes
            .insert("bldg_conflict_a".into(), 900);
        farm_def
            .spoil_pm
            .classes
            .insert("bldg_conflict_b".into(), 1100);

        let purpose = Purpose {
            input: Input::BuildingClass(class_name.into()),
            target: ExactRatio::from(10_u64),
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
        };

        // Reversed effective-price order: cheaper second_idx reports first.
        let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
        prices[first_idx] = 500;
        prices[second_idx] = 100;
        let err = target_cap_bounded(
            &rules,
            &place.buildings[farm],
            &prices,
            second_idx,
            std::slice::from_ref(&purpose),
        )
        .unwrap_err();
        assert!(
            err.problem.contains(&second_id),
            "expected cheaper override {second_id} error first, got: {err}"
        );

        // Equal effective-price tie: earlier canonical index first_idx reports first.
        prices[first_idx] = 200;
        prices[second_idx] = 200;
        let tie_err = target_cap_bounded(
            &rules,
            &place.buildings[farm],
            &prices,
            second_idx,
            &[purpose],
        )
        .unwrap_err();
        assert!(
            tie_err.problem.contains(&first_id),
            "expected canonical tie winner {first_id} error first, got: {tie_err}"
        );
    }

    #[test]
    fn fuel_holding_overflow_returns_exact_data_error_and_single_member_succeeds() {
        let mut rules = crate::fixtures::rules();
        let fuel_indices: Vec<usize> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| g.supplies.contains_key("fuel").then_some(i))
            .collect();
        assert!(fuel_indices.len() >= 2);
        let (first, second) = (fuel_indices[0], fuel_indices[1]);
        rules.goods[first].supplies.insert("fuel".into(), u64::MAX);
        rules.goods[second].supplies.insert("fuel".into(), u64::MAX);
        rules.invalidate_derived_caches();

        let single_expected = u128::from(u64::MAX) * u128::from(u64::MAX);
        let mut stock_first = vec![0_u64; rules.goods.len()];
        stock_first[first] = u64::MAX;
        assert_eq!(
            fuel::fuel_holding(&rules, &stock_first, 0).unwrap(),
            single_expected
        );

        let mut stock_second = vec![0_u64; rules.goods.len()];
        stock_second[second] = u64::MAX;
        assert_eq!(
            fuel::fuel_holding(&rules, &stock_second, 0).unwrap(),
            single_expected
        );

        let mut stock_both = vec![0_u64; rules.goods.len()];
        stock_both[first] = u64::MAX;
        stock_both[second] = u64::MAX;
        let err = fuel::fuel_holding(&rules, &stock_both, 0).unwrap_err();
        assert_eq!(err.entry, "fuel.holding");
        assert_eq!(err.problem, "holding overflow");
    }

    #[test]
    fn good_index_market_foods_and_leg_fit_template_track_invalidation() {
        let mut rules = crate::fixtures::rules();
        for (i, good) in rules.goods.iter().enumerate() {
            assert_eq!(rules.good_index_by_id(&good.id), Some(i));
        }
        assert_eq!(rules.good_index_by_id("__no_such_good__"), None);

        let live = crate::live_species(&rules);
        let expected_foods: Vec<usize> = (0..rules.goods.len())
            .filter(|&g| crate::food_lots::is_market_food(&rules, &live, g))
            .collect();
        assert_eq!(rules.market_foods().as_ref(), expected_foods.as_slice());

        for mode in [
            crate::trade_data::expedition::Mode::Land,
            crate::trade_data::expedition::Mode::Water,
        ] {
            let cached = rules.leg_fit_template(mode);
            let direct = super::LegFitModeTemplate::build(&rules, mode);
            assert_eq!(cached.as_ref(), &direct);
        }

        // Mutating goods in place falls back cleanly before invalidation and rebuilds after.
        let mut extra = rules.goods[0].clone();
        extra.id = "w7_extra_food".into();
        extra.kcal = 500;
        extra.tags.clear();
        extra.supplies.clear();
        let extra_idx = rules.goods.len();
        rules.goods.push(extra);
        assert_eq!(rules.good_index_by_id("w7_extra_food"), Some(extra_idx));
        assert!(rules.market_foods().contains(&extra_idx));
        assert!(
            rules
                .leg_fit_template(crate::trade_data::expedition::Mode::Land)
                .packed
                .iter()
                .any(|item| item.good == extra_idx)
        );
        rules.invalidate_derived_caches();
        assert_eq!(rules.good_index_by_id("w7_extra_food"), Some(extra_idx));
        assert!(rules.market_foods().contains(&extra_idx));
        assert!(
            rules
                .leg_fit_template(crate::trade_data::expedition::Mode::Water)
                .packed
                .iter()
                .any(|item| item.good == extra_idx)
        );
    }

    #[test]
    fn leg_fit_template_detects_compensating_in_place_weight_mutations() {
        let mut rules = crate::fixtures::rules();
        let non_animal: Vec<usize> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                (!rules.herd_species.iter().any(|s| s.animal == g.id)).then_some(i)
            })
            .collect();
        let first = non_animal[0];
        let second = non_animal[1];
        rules.goods[first].weight_g = 1000;
        rules.goods[first].volume_ml = 100;
        rules.goods[second].weight_g = 1000;
        rules.goods[second].volume_ml = 100;
        rules.expedition.pack_g = 1000;
        rules.expedition.pack_ml = 1000;
        rules.invalidate_derived_caches();

        // Warm the cache on [1000, 1000].
        let empty = vec![0_u64; rules.goods.len()];
        let mut cargo = vec![0_u64; rules.goods.len()];
        cargo[first] = 1;
        let fit_before = crate::trade_data::expedition::LegFit::new(
            &rules,
            &[],
            1,
            &empty,
            crate::trade_data::expedition::Mode::Land,
        );
        assert!(fit_before.fits(&cargo));

        // Mutate adjacent weights to [1001, 872] (which would collide under a 7-bit rotate-XOR
        // fingerprint) without calling invalidate_derived_caches().
        rules.goods[first].weight_g = 1001;
        rules.goods[second].weight_g = 872;
        let fit_after = crate::trade_data::expedition::LegFit::new(
            &rules,
            &[],
            1,
            &empty,
            crate::trade_data::expedition::Mode::Land,
        );
        assert!(!fit_after.fits(&cargo));
        assert!(
            crate::trade_data::expedition::assign_leg(
                &rules,
                &[],
                1,
                &cargo,
                &empty,
                crate::trade_data::expedition::Mode::Land
            )
            .is_none()
        );
    }

    #[test]
    fn class_burning_order_preserves_live_fuel_supply_mutations() {
        let mut rules = crate::fixtures::rules();
        let fuel_idx = rules
            .goods
            .iter()
            .position(|g| g.category_supplied("fuel", 1) > 0)
            .expect("fuel good");
        let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();

        // Warm RulesClassIndex, then zero out the fuel supply in place without invalidation.
        let before = crate::meal_energy::class_burning_order(&rules, "fuel", &prices);
        assert!(before.iter().any(|&(idx, _)| idx == fuel_idx));
        rules.goods[fuel_idx].supplies.insert("fuel".into(), 0);

        let after = crate::meal_energy::class_burning_order(&rules, "fuel", &prices);
        let direct: Vec<(usize, u128)> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let s = g.category_supplied("fuel", 1);
                (s > 0).then_some((i, s))
            })
            .collect();
        assert!(!after.iter().any(|&(idx, _)| idx == fuel_idx));
        assert_eq!(after.len(), direct.len());
        for &(i, s) in &after {
            assert_eq!(rules.goods[i].category_supplied("fuel", 1), s);
        }
    }

    #[test]
    fn market_foods_tracks_live_fuel_toggle_in_both_directions_for_lots_and_parts() {
        let mut rules = crate::fixtures::shipped();
        let oats = rules
            .goods
            .iter()
            .position(|g| g.id == "oats")
            .expect("oats good");
        // Tag a staple food as fuel so toggling `supplies["fuel"]` flips its market-food status.
        if !rules.goods[oats].tags.iter().any(|t| t == "fuel") {
            rules.goods[oats].tags.push("fuel".into());
        }
        rules.goods[oats].supplies.insert("fuel".into(), 1000);
        rules.invalidate_derived_caches();

        // Warm the index with fuel > 0 (excluded from market_foods).
        assert!(!rules.market_foods().contains(&oats));

        // Toggle positive -> 0 without invalidating: must immediately enter market_foods.
        rules.goods[oats].supplies.insert("fuel".into(), 0);
        let live = crate::live_species(&rules);
        assert!(crate::food_lots::is_market_food(&rules, &live, oats));
        assert!(rules.market_foods().contains(&oats));

        // Verify FoodLots::divide and BuildingParts::whole see the toggled good as food (with a
        // household holding part of the lot for its own food target, lowering BuildingParts spare).
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        place.buildings[0].opening_owner = Some(0);
        place.pops[0].stock.fill(0);
        let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
        place.prices_milli.clone_from(&prices);
        place.buildings[0].stock[oats] = 20;
        let lots_food = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
        assert_eq!(lots_food.of(0, 0, oats), 20);
        let food_as_food = crate::food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
        let parts_as_food = crate::swap::BuildingParts::whole(
            &rules,
            &place,
            &place,
            &prices,
            0,
            &crate::contracts::PlaceEstateLocks::default(),
            food_as_food,
        )
        .unwrap();
        assert!(
            parts_as_food.spare[0][0][oats] < 20,
            "household should retain part of the food lot while fuel supply is zero (got spare={})",
            parts_as_food.spare[0][0][oats]
        );

        // Toggle 0 -> positive without invalidating: must immediately leave market_foods and lots.
        rules.goods[oats].supplies.insert("fuel".into(), 1000);
        assert!(!crate::food_lots::is_market_food(&rules, &live, oats));
        assert!(!rules.market_foods().contains(&oats));
        let lots_fuel = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
        assert_eq!(lots_fuel.of(0, 0, oats), 0);
        let food_as_fuel = crate::food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
        let parts_as_fuel = crate::swap::BuildingParts::whole(
            &rules,
            &place,
            &place,
            &prices,
            0,
            &crate::contracts::PlaceEstateLocks::default(),
            food_as_fuel,
        )
        .unwrap();
        assert_eq!(parts_as_fuel.spare[0][0][oats], 20);
    }

    #[test]
    fn market_foods_tracks_same_length_in_place_herd_id_mutations() {
        let mut rules = crate::fixtures::shipped();
        let oats = rules
            .goods
            .iter()
            .position(|g| g.id == "oats")
            .expect("oats good");
        let orig_animal = rules.herd_species[0].animal.clone();
        let orig_idx = rules
            .goods
            .iter()
            .position(|g| g.id == orig_animal)
            .expect("original animal good");
        rules.goods[orig_idx].kcal = 500;
        rules.invalidate_derived_caches();

        // Warm index: oats is a market food, original herd species is not.
        assert!(rules.market_foods().contains(&oats));
        assert!(!rules.market_foods().contains(&orig_idx));

        // Mutate herd_species[0].animal in place (same length) to "oats" without invalidation.
        rules.herd_species[0].animal = "oats".into();
        let live = crate::live_species(&rules);
        assert!(!crate::food_lots::is_market_food(&rules, &live, oats));
        assert!(crate::food_lots::is_market_food(&rules, &live, orig_idx));
        assert!(!rules.market_foods().contains(&oats));
        assert!(rules.market_foods().contains(&orig_idx));

        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        place.buildings[0].opening_owner = Some(0);
        let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
        place.prices_milli.clone_from(&prices);
        place.buildings[0].stock[oats] = 10;
        place.buildings[0].stock[orig_idx] = 10;
        let lots_mutated = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
        assert_eq!(lots_mutated.of(0, 0, oats), 0);
        assert_eq!(lots_mutated.of(0, 0, orig_idx), 10);

        // Mutate back to original animal without invalidation: both goods flip back immediately.
        rules.herd_species[0].animal = orig_animal;
        assert!(rules.market_foods().contains(&oats));
        assert!(!rules.market_foods().contains(&orig_idx));
        let lots_restored = crate::food_lots::FoodLots::divide(&rules, &place, &prices).unwrap();
        assert_eq!(lots_restored.of(0, 0, oats), 10);
        assert_eq!(lots_restored.of(0, 0, orig_idx), 0);
    }
}
