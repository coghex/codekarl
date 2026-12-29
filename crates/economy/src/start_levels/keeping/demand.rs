//! How a place's demand counts the keeping levels: every reading of its food, its orders and its fuel follows the projection that stands.

use std::{borrow::Cow, collections::BTreeMap};

use super::{Keeping, Projection, Supply, Takes};
use crate::{
    BuildingType, DataError, PopState, Rules,
    opening_hands::{LevelHands, Levels},
    start_levels::{
        Candidate, FOOD, FUEL, Food, LevelOutput, Nourishment, StartDemand, by_month,
        production_season,
    },
};

impl StartDemand {
    /// Let levels that keep fresh food be placed from here on, for the people `pops` of a game that begins at `start` (CK-775).
    pub(crate) fn allow_keeping(
        &mut self,
        rules: &Rules,
        pops: &[PopState],
        start: ck_sim::Date,
    ) -> Result<(), DataError> {
        self.keeping = Some(Keeping::new(rules, pops, start)?);
        Ok(())
    }

    /// Begin the division of a place with these buildings, for the keeping levels.
    pub(crate) fn begin_place<'a>(
        &mut self,
        rules: &Rules,
        buildings: impl Iterator<Item = &'a BuildingType>,
    ) {
        if let (Some(keeping), Some(nourishment)) = (&mut self.keeping, &self.nourishment) {
            keeping.begin(rules, buildings, nourishment.fresh.len());
        }
    }

    /// The levels counted from here on are those of the place's building `index`.
    pub(crate) fn turn_to(&mut self, index: usize) {
        if let Some(keeping) = &mut self.keeping {
            keeping.turn_to(index);
        }
    }

    /// The building turned to has these `levels`, whose food is counted already.
    pub(crate) fn has_levels(&mut self, rules: &Rules, building: &BuildingType, levels: &Levels) {
        if let Some(keeping) = &mut self.keeping {
            let records = levels.records.iter().zip(&levels.hands);
            keeping.set_levels(
                building,
                records.map(|(record, hands)| (record.method as usize, hands)),
            );
            self.settle(rules);
        }
    }

    /// The building turned to ends with these `levels`, which make a year's `now` where those counted made `before`: a level was given up
    /// for the shearers, or its people went to a camp. The place loses the very months of fresh food that the building's store holds and gains
    /// those put in their stead, so that the stores always add up to the place.
    pub(crate) fn end_building(
        &mut self,
        rules: &Rules,
        building: &BuildingType,
        levels: &Levels,
        (before, now): (&BTreeMap<String, u64>, &BTreeMap<String, u64>),
    ) {
        // The season of a food is its own, whatever method makes it.
        if let (Some(keeping), Some(nourishment), Some(method)) = (
            &mut self.keeping,
            &mut self.nourishment,
            building.methods.first(),
        ) {
            for (output, add) in [(before, false), (now, true)] {
                let kept = output
                    .iter()
                    .filter_map(|(id, units)| {
                        let good = rules.goods.iter().position(|good| good.id == *id)?;
                        let fresh = nourishment.fresh.iter().any(|(fresh, _)| *fresh == good);
                        (rules.goods[good].kcal > 0 && !fresh).then_some((good, u128::from(*units)))
                    })
                    .collect::<LevelOutput>();
                let mut total = nourishment.food.clone();
                nourishment.change(rules, &mut total, Some(method), &kept, add);
                nourishment.food = total;
                keeping.count(rules, &nourishment.fresh, method, &kept, add);
            }
            for (position, (good, _)) in nourishment.fresh.iter().enumerate() {
                let id = &rules.goods[*good].id;
                let units = now.get(id).copied().unwrap_or(0);
                let new = by_month(rules, production_season(method, id), units.into());
                let Some(old) = keeping.replace_store(position, new) else {
                    continue;
                };
                let place = &mut nourishment.food.fresh[position];
                for (units, (old, new)) in place.iter_mut().zip(old.into_iter().zip(new)) {
                    *units = units.saturating_sub(old).saturating_add(new);
                }
            }
        }
        self.has_levels(rules, building, levels);
    }

    /// The methods of `building` whose levels keep fresh food, where they may be placed, each with what it takes.
    pub(crate) fn keepers(&self, rules: &Rules, building: &BuildingType) -> BTreeMap<usize, Takes> {
        self.keeping
            .as_ref()
            .map_or_else(BTreeMap::new, |keeping| keeping.methods(rules, building))
    }

    /// Whether a level that stands in the building turned to gives one of these fresh goods.
    pub(crate) fn has_here(&self, goods: &std::collections::BTreeSet<usize>) -> bool {
        let (Some(keeping), Some(nourishment)) = (&self.keeping, &self.nourishment) else {
            return false;
        };
        keeping.has_here(&nourishment.fresh, goods)
    }

    /// Whether the levels that stand leave some of one of these goods after the homes and the keeping levels had theirs.
    pub(crate) fn has_to_spare(&self, goods: &std::collections::BTreeSet<usize>) -> bool {
        self.kept_food().is_some_and(|made| {
            let mut spare = goods.iter().filter_map(|good| made.spare.get(good));
            spare.any(|units| *units > 0)
        })
    }

    /// Whether any keeping level of the place stands.
    pub(crate) fn keeps(&self) -> bool {
        self.keeping.as_ref().is_some_and(Keeping::stands)
    }

    /// Whether a candidate may be weighed by the food it adds. A level that burns only fuel makes no food, but beside a keeping level its
    /// goods may (CK-775).
    pub(in crate::start_levels) fn may_add_food(
        &self,
        rules: &Rules,
        candidate: &Candidate,
    ) -> bool {
        candidate
            .burnt
            .is_none_or(|burnt| self.keeps() && self.may_burn(rules, &burnt))
    }

    /// The same demand as if no keeping level stood or could be placed.
    pub(crate) fn without_keeping(&self, rules: &Rules) -> Cow<'_, Self> {
        if self.keeping.is_none() {
            return Cow::Borrowed(self);
        }
        let mut bare = self.clone();
        bare.keeping = None;
        bare.recount(rules);
        Cow::Owned(bare)
    }

    /// What the keeping levels are counted to make and use.
    pub(in crate::start_levels) fn kept_food(&self) -> Option<&Projection> {
        self.keeping.as_ref().map(|keeping| &keeping.made)
    }

    /// The food provided as it is counted: the make of the levels, with what the keeping levels take of it and make.
    pub(in crate::start_levels) fn food<'a>(&self, nourishment: &'a Nourishment) -> Cow<'a, Food> {
        let Some(made) = self.kept_food().filter(|made| !made.taken.is_empty()) else {
            return Cow::Borrowed(&nourishment.food);
        };
        let mut food = nourishment.food.clone();
        for (months, taken) in food.fresh.iter_mut().zip(&made.taken) {
            for (units, taken) in months.iter_mut().zip(taken) {
                *units = units.saturating_sub(*taken);
            }
        }
        food.besides.clone_from(&made.besides);
        for (good, units) in &made.kept {
            food.kept[*good] = food.kept[*good].saturating_add(*units);
        }
        Cow::Owned(food)
    }

    /// The fuel being worked to, with the keeping levels' fuel and the wood of their containers.
    pub(in crate::start_levels) fn fuel_target(&self) -> u128 {
        self.target_need[FUEL].saturating_add(self.kept_food().map_or(0, |made| made.fuel))
    }

    /// The containers filled in a year by the levels that burn only fuel and by the keeping levels, in thousandths.
    pub(in crate::start_levels) fn containers_filled(&self) -> Option<u128> {
        let kept = self.kept_food().map_or(0, |made| made.containers);
        self.filled_containers
            .map(|filled| filled.saturating_add(kept))
    }

    /// Reckon the keeping levels' year anew, and with it the calories counted.
    pub(in crate::start_levels) fn settle(&mut self, rules: &Rules) {
        if let (Some(keeping), Some(nourishment)) = (&self.keeping, &self.nourishment) {
            let made = if keeping.has_work() {
                let (fuel, containers) = self.held_supply(rules);
                let supply = Supply {
                    need: self.need[FOOD],
                    homes_order: &self.homes_order,
                    fuel: self.provided_need[FUEL]
                        .saturating_add(fuel)
                        .saturating_sub(self.need[FUEL]),
                    containers: self
                        .containers(rules)
                        .saturating_add(containers)
                        .saturating_sub(self.filled_containers.unwrap_or(0)),
                };
                keeping.project(rules, nourishment, &supply)
            } else {
                Projection::default()
            };
            if let Some(keeping) = &mut self.keeping {
                keeping.made = made;
            }
        }
        self.recount(rules);
    }

    pub(in crate::start_levels) fn recount(&mut self, rules: &Rules) {
        if let Some(nourishment) = &self.nourishment {
            self.provided_need[FOOD] = nourishment.count(rules, &self.food(nourishment)).kcal;
        }
    }

    /// Count the levels of a chosen candidate: what they make and burn, and what the keeping levels then do.
    pub(crate) fn place(&mut self, rules: &Rules, building: &BuildingType, candidate: &Candidate) {
        let method = &building.methods[candidate.index];
        if let Some(burnt) = &candidate.burnt {
            self.provide_by_burning(&candidate.output, burnt);
        } else {
            self.change(rules, Some(method), &candidate.removed, false);
            self.change(rules, Some(method), &candidate.output, true);
        }
        let supplier = candidate
            .keeps
            .as_ref()
            .and_then(|keeps| keeps.supplier.as_ref());
        if let Some((_, output, burnt)) = supplier {
            self.provide_by_burning(output, burnt);
        }
        if let (Some(keeping), Some(nourishment)) = (&mut self.keeping, &self.nourishment) {
            let fresh = &nourishment.fresh;
            let levels = std::iter::once(&candidate.index).chain(&candidate.accompanies);
            for (position, index) in levels.enumerate() {
                let hands: Option<&LevelHands> = candidate.crew.hands.get(position);
                keeping.add_level((*index, &building.methods[*index]), hands);
            }
            keeping.count(rules, fresh, method, &candidate.removed, false);
            keeping.count(rules, fresh, method, &candidate.output, true);
            if let Some((index, output, _)) = supplier {
                keeping.count(rules, fresh, &building.methods[*index], output, true);
            }
        }
        self.settle(rules);
    }

    /// What the keeping levels use of a good that is neither fresh nor fuel.
    pub(in crate::start_levels) fn used(&self, good: usize) -> u128 {
        self.kept_food()
            .and_then(|made| made.used.get(&good))
            .copied()
            .unwrap_or(0)
    }

    /// The food counted with a level of `candidate` placed. At a place with keeping levels, or with one in the candidate, they are placed
    /// on a copy, so that its keeping levels' year is reckoned anew.
    pub(in crate::start_levels) fn food_with(
        &self,
        rules: &Rules,
        nourishment: &Nourishment,
        building: &BuildingType,
        candidate: &Candidate,
    ) -> Food {
        if !self.keeps() && candidate.keeps.is_none() {
            return nourishment.after(rules, building, candidate);
        }
        let mut trial = self.clone();
        trial.place(rules, building, candidate);
        trial.nourishment.as_ref().map_or_else(
            || nourishment.food.clone(),
            |then| trial.food(then).into_owned(),
        )
    }

    /// Put what the keeping levels of building `index` make into its yearly `output`, and take off what they use of the fresh food. Returns
    /// its keeping methods that have a level and no work.
    pub(crate) fn keep_in_output(
        &self,
        rules: &Rules,
        index: usize,
        output: &mut BTreeMap<String, u64>,
    ) -> Vec<usize> {
        let Some(made) = self.kept_food().and_then(|made| made.buildings.get(index)) else {
            return Vec::new();
        };
        let units = |units: u128| u64::try_from(units).unwrap_or(u64::MAX);
        for (good, taken) in &made.taken {
            if let Some(held) = output.get_mut(&rules.goods[*good].id) {
                *held = held.saturating_sub(units(*taken));
            }
        }
        for (good, kept) in &made.kept {
            let held = output.entry(rules.goods[*good].id.clone()).or_default();
            *held = held.saturating_add(units(*kept));
        }
        made.idle.clone()
    }
}
