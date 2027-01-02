//! Keeping recipes: those that make food that keeps out of fresh food, which is evening work (CK-792).

use super::{Plan, Requirement, Rules};
use crate::{
    DataError, Good, Method, PlaceState, Recipe, RecipeInput,
    fractions::Fraction,
    missing_data, salting, spoilage,
    start_formulas::KEEPS_DAYS,
    stock_receipts::{own_store_room, own_store_room_without},
    workshop_store,
};
use ck_sim::exact_ratio::ExactRatio;

/// The hour of the day at which stock-backed recipes are planned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hour {
    /// The morning's plan and the pass after the market: every recipe but the keeping ones.
    Noon,
    /// After supper: the keeping recipes alone.
    Evening,
}

impl Hour {
    /// Whether a recipe belongs to this hour: the keeping of fresh food to the evening, all else to the day.
    #[must_use]
    pub fn works(self, rules: &Rules, recipe: &Recipe) -> bool {
        is_keeping(rules, recipe) == (self == Self::Evening)
    }
}

/// Whether a recipe's main input from stock is fresh food and it makes food that is not. A by-product does not decide it.
pub fn is_keeping(rules: &Rules, recipe: &Recipe) -> bool {
    let makes_kept_food = recipe.outputs_milli.keys().any(|id| {
        let made = rules.goods.iter().find(|good| good.id == *id);
        made.is_some_and(|good| good.kcal > 0 && !is_fresh(good))
    });
    if !makes_kept_food {
        return false;
    }
    let mut members = rules
        .goods
        .iter()
        .filter(|good| match &recipe.input {
            RecipeInput::Good(id) => good.id == *id,
            RecipeInput::Class(id) => good.category_supplied(id, 1) > 0,
            _ => false,
        })
        .peekable();
    members.peek().is_some() && members.all(is_fresh)
}

/// The kept food that a keeping recipe makes, worth most in one batch at base prices, and its thousandths a batch.
#[must_use]
pub fn keeping_main_good(rules: &Rules, recipe: &Recipe) -> Option<(usize, u64)> {
    workshop_store::best_output(rules, recipe, |good| good.kcal > 0 && !is_fresh(good))
}

/// How often a batch is planned again for the room that its own fresh food leaves.
const PLANS_AGAIN: usize = 4;

/// Plans a batch anew until it finds room. `room` tells what it must be cut to, if it does not fit, with or without the room of the fresh
/// food that it opens.
///
/// A smaller batch opens less, so its room is counted again. One that still does not fit after `PLANS_AGAIN` plans is cut to the room that
/// is free without what it opens. That always fits.
///
/// # Errors
/// Returns an error when `room` or `again` does.
pub fn plan_to_fit<P, W>(
    mut plan: P,
    mut room: impl FnMut(&P, bool) -> Result<Option<W>, DataError>,
    again: impl Fn(&W) -> Result<P, DataError>,
) -> Result<P, DataError> {
    let again = |cut: &W| {
        #[cfg(any(test, feature = "test-fixtures"))]
        PLANNED_AGAIN.with(|plans| plans.set(plans.get() + 1));
        again(cut)
    };
    for _ in 0..PLANS_AGAIN {
        let Some(cut) = room(&plan, true)? else {
            return Ok(plan);
        };
        plan = again(&cut)?;
    }
    if room(&plan, true)?.is_some()
        && let Some(cut) = room(&plan, false)?
    {
        plan = again(&cut)?;
    }
    Ok(plan)
}

#[cfg(any(test, feature = "test-fixtures"))]
std::thread_local! {
    /// How often this thread has planned a batch again.
    pub(crate) static PLANNED_AGAIN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many units of a building's own make past its store would find room now: the rules, the place, the building, the good and the units.
pub(crate) type RoomPastStore =
    fn(&Rules, &PlaceState, usize, usize, u64) -> Result<u64, DataError>;

/// A building at its keeping work after supper. Its recipes make no more than finds room, with the holdings as they stand when it comes
/// to work (CK-822).
pub struct Keeper<'a> {
    rules: &'a Rules,
    place: &'a PlaceState,
    index: usize,
    /// The room past the store, which the alms of the day decide.
    room_past_store: RoomPastStore,
    /// The thousandths of kept food that its recipes have planned this evening. They are not in a store yet.
    planned: Vec<(usize, Fraction)>,
    /// The pounds of salted meat that the place still wants this evening, which all its buildings share (CK-835).
    salting: Option<&'a mut ExactRatio>,
}

/// How the levels of a building salt in the evening (CK-835).
pub struct EveningSalting<'a> {
    /// The tools' part of the speed of each level that salts, by its number.
    pub speeds: &'a super::CuttingSpeeds,
    /// The pounds of salted meat that the place still wants.
    pub room: Option<&'a mut ExactRatio>,
}

impl<'a> Keeper<'a> {
    /// A keeper who has the rest of these days of work.
    pub fn new(
        rules: &'a Rules,
        place: &'a PlaceState,
        index: usize,
        room_past_store: RoomPastStore,
    ) -> Self {
        Self {
            rules,
            place,
            index,
            room_past_store,
            planned: Vec::new(),
            salting: None,
        }
    }

    /// The same keeper, who salts no more meat than there is `room` for.
    #[must_use]
    pub fn salting_within(mut self, room: Option<&'a mut ExactRatio>) -> Self {
        self.salting = room;
        self
    }

    /// The most days of work that a recipe may take for what the place wants of it. None if nothing limits it.
    pub(super) fn wanted_work(&self, method: &Method, recipe: &Recipe) -> Option<Fraction> {
        let room = self.salting.as_deref()?;
        let batches = salting::salts(method).then(|| salting::batches_for(recipe, room))??;
        let work = batches * ExactRatio::from_unsigned(recipe.work_milli.into(), 1000);
        Fraction::from_nonnegative_rational(&work)
    }

    pub(super) fn building(&self) -> &'a crate::BuildingState {
        &self.place.buildings[self.index]
    }

    /// Cuts what a recipe has `chosen` to what finds room. `within` plans it anew for fewer days of work, and `opened` tells the units
    /// that a plan opens in the building's store, by good. None if nothing is left.
    pub(super) fn fit(
        &self,
        recipe: &Recipe,
        chosen: (Vec<Requirement>, Plan),
        within: impl Fn(&Fraction) -> Result<(Vec<Requirement>, Plan), DataError>,
        opened: impl Fn(&Plan) -> Result<Vec<u64>, DataError>,
    ) -> Result<Option<(Vec<Requirement>, Plan)>, DataError> {
        let zero = Fraction::integer(0);
        let mut past = None;
        let room = |chosen: &Option<(_, Plan)>, freed| {
            let Some((_, plan)) = chosen else {
                return Ok(None);
            };
            let opened = || {
                if freed {
                    opened(plan)
                } else {
                    Ok(vec![0; self.rules.goods.len()])
                }
            };
            self.work_for_room(recipe, &plan.batches, opened, &mut past)
        };
        plan_to_fit(Some(chosen), room, |work| {
            if *work == zero {
                return Ok(None);
            }
            Ok(Some(within(work)?).filter(|(_, plan)| plan.batches != zero))
        })
    }

    /// The days of work whose main good finds room, if that is less than `batches` take. A by-product never limits it.
    ///
    /// The fresh food that the batches take out of the building's store gives its room there to what they make. The room `past` the store is
    /// reckoned once.
    pub(crate) fn work_for_room(
        &self,
        recipe: &Recipe,
        batches: &Fraction,
        opened: impl FnOnce() -> Result<Vec<u64>, DataError>,
        past: &mut Option<u64>,
    ) -> Result<Option<Fraction>, DataError> {
        let Some((good, milli)) = keeping_main_good(self.rules, recipe) else {
            return Ok(None);
        };
        let thousand = Fraction::integer(1000);
        let made = self
            .planned
            .iter()
            .filter(|(other, _)| *other == good)
            .fold(
                workshop_store::undelivered(self.rules, self.building(), good)?,
                |made, (_, planned)| made.add(planned),
            );
        let not_shown = self.not_shown(good)?;
        let all = made
            .add(&batches.mul(&Fraction::integer(u128::from(milli))))
            .div(&thousand);
        let fits = |room: u64| all.cmp(&Fraction::integer(u128::from(room))).is_le();
        let own = own_store_room(self.rules, self.building(), good)?;
        if fits(own.saturating_sub(not_shown)) {
            return Ok(None);
        }
        let mut opened = opened()?;
        for (units, item) in opened.iter_mut().zip(&self.rules.goods) {
            if !is_fresh(item) {
                *units = 0;
            }
        }
        let own = own_store_room_without(self.rules, self.building(), good, &opened)?;
        let free = own.saturating_sub(not_shown);
        if fits(free) {
            return Ok(None);
        }
        let past = if let Some(past) = *past {
            past
        } else {
            let leaving = workshop_store::rounded_up(&all)? - free;
            *past.insert((self.room_past_store)(
                self.rules, self.place, self.index, good, leaving,
            )?)
        };
        let room = past
            .checked_add(free)
            .ok_or_else(|| missing_data("production.keeping".into(), "room overflow"))?
            .saturating_sub(not_shown.saturating_sub(own));
        if fits(room) {
            return Ok(None);
        }
        let left = Fraction::integer(u128::from(room) * 1000)
            .sub(&made)
            .unwrap_or_else(|| Fraction::integer(0));
        Ok(Some(left.mul(&Fraction::ratio(
            u128::from(recipe.work_milli),
            u128::from(milli) * 1000,
        ))))
    }

    /// The units of a good whose room is taken by what the building's other recipes make this evening. The store does not show it yet.
    fn not_shown(&self, good: usize) -> Result<u64, DataError> {
        let item = &self.rules.goods[good];
        if item.stacked_outside || item.volume_ml == 0 {
            return Ok(0);
        }
        let mut others_ml = Fraction::integer(0);
        for (other, planned) in &self.planned {
            let item = &self.rules.goods[*other];
            if *other != good && !item.stacked_outside {
                let volume = Fraction::ratio(u128::from(item.volume_ml), 1000);
                others_ml = others_ml.add(&planned.mul(&volume));
            }
        }
        let volume = Fraction::integer(u128::from(item.volume_ml));
        workshop_store::rounded_up(&others_ml.div(&volume))
    }

    /// Count what a recipe has planned against the room of the next.
    pub(super) fn plan(&mut self, method: &Method, recipe: &Recipe, batches: &Fraction) {
        if let Some(room) = self.salting.as_deref_mut()
            && salting::salts(method)
        {
            *room = salting::less_batches(recipe, room, &batches.to_exact_ratio());
        }
        if let Some((good, milli)) = keeping_main_good(self.rules, recipe) {
            let made = batches.mul(&Fraction::integer(u128::from(milli)));
            self.planned.push((good, made));
        }
    }
}

/// Whether a recipe of this method turns fresh food into food that keeps.
#[must_use]
pub fn has_keeping(rules: &Rules, method: &Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| is_keeping(rules, recipe))
}

/// Food that keeps for fewer than thirty days.
#[must_use]
pub fn is_fresh(good: &Good) -> bool {
    good.kcal > 0
        && matches!(spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < KEEPS_DAYS)
}
