//! A farm with one level of querns (CK-877).

use crate::daily_recipe::plan_morning;
use crate::fixtures::to_order::{BARLEY_BAGS, OAT_BAGS};
use crate::fixtures::{
    add_building, building_wants, good, own, place, prepare_test_people, shipped, sync_levels,
    world,
};
use crate::internal::testing::own_make_room;
use crate::to_order::close_month;
use crate::workers_part::growth;
use ck_economy::fractions::Fraction;
use ck_economy::internal::production::state_records::HoldSplit;
use ck_economy::{EconomyState, Order, PlaceState, RecipeState, Rules, store_capacity_ml};
use ck_sim::Canonical;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// A farm with one level of querns and nothing else.
pub struct Mill {
    pub rules: Rules,
    pub place: PlaceState,
    pub method: usize,
}

impl Mill {
    /// A mill and homes with room for all that is made, for the cases that count what is used and made.
    pub fn new(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for good in &mut rules.goods {
            good.stacked_outside = true;
            if [OAT_BAGS, BARLEY_BAGS, "husks"].contains(&good.id.as_str()) {
                good.pop_limit_milli = 1_000_000;
            }
        }
        Self::with(rules, stock)
    }

    /// A mill whose store is limited by its space alone, with two homes.
    pub fn cramped(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for id in [OAT_BAGS, BARLEY_BAGS, "husks", "straw", "oats", "barley"] {
            let good = good(&rules, id);
            rules.goods[good].stacked_outside = false;
            rules.goods[good].pop_limit_milli = 1_000_000;
        }
        // Straw in bundles as large as a bag of barley flour, to leave room for so many bags.
        let straw = good(&rules, "straw");
        rules.goods[straw].volume_ml = 7600;
        Self::of(rules, stock, 2)
    }

    pub fn with(rules: Rules, stock: &[(&str, u64)]) -> Self {
        Self::of(rules, stock, 1)
    }

    pub fn of(rules: Rules, stock: &[(&str, u64)], homes: usize) -> Self {
        let farm = rules.building_def("farm").unwrap();
        let mut methods = farm.methods.iter();
        let method = methods.position(|item| item.id == "hand_milling").unwrap();
        let mut place = place(&rules, homes);
        let at = add_building(&rules, &mut place, "farm", 1);
        assert_eq!(at, 0);
        own(&mut place, at, 0, 1);
        let building = &mut place.buildings[at];
        building.employment[0].jobs = BTreeMap::from([("miller".into(), 1)]);
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        sync_levels(&rules, building);
        building.stock.fill(0);
        for &(id, units) in stock {
            building.stock[good(&rules, id)] = units;
        }
        prepare_test_people(&mut place);
        Self {
            rules,
            place,
            method,
        }
    }

    /// Straw up to the roof, so that the store takes no flour.
    pub fn fill_store(&mut self) {
        let (straw, barley) = (good(&self.rules, "straw"), self.key(BARLEY_BAGS));
        self.rules.goods[straw].stacked_outside = false;
        let building = &self.place.buildings[0];
        let capacity = store_capacity_ml(&self.rules, building).unwrap();
        let units = capacity / u128::from(self.rules.goods[straw].volume_ml) + 1;
        self.place.buildings[0].stock[straw] = u64::try_from(units).unwrap();
        assert_eq!(self.room(barley), 0);
    }

    /// The units of a flour that the store takes now.
    pub fn room(&self, good: u32) -> u64 {
        let building = &self.place.buildings[0];
        own_make_room(&self.rules, building, good as usize).unwrap()
    }

    pub fn key(&self, id: &str) -> u32 {
        u32::try_from(good(&self.rules, id)).unwrap()
    }

    pub fn state(&mut self) -> &mut RecipeState {
        &mut self.place.buildings[0].recipe_state
    }

    pub fn stock(&self, id: &str) -> u64 {
        self.place.buildings[0].stock[good(&self.rules, id)]
    }

    /// Bags by good for one home or for sale, the first first.
    pub fn wants(&mut self, orders: &[(&str, Option<u32>, u64)]) {
        let orders = self.orders(orders);
        self.state().to_order.orders = orders;
    }

    pub fn orders(&self, orders: &[(&str, Option<u32>, u64)]) -> Vec<Order> {
        let orders = orders.iter().map(|&(id, recipient, wanted)| Order {
            good: self.key(id),
            recipient,
            wanted,
            made: 0,
        });
        orders.collect()
    }

    /// One pass over this many days of a miller's work. Returns the whole units it finished, by good.
    pub fn grinds(&mut self, work: Fraction) -> BTreeMap<u32, u64> {
        self.pass(work).0
    }

    /// As `grinds`, and with the workers' share of the barley flour, in billionths.
    pub fn pass(&mut self, work: Fraction) -> (BTreeMap<u32, u64>, u64) {
        let definition = self.rules.building_def("farm").unwrap().clone();
        let prices = self.place.prices_milli.clone();
        let none = vec![HoldSplit::default(); self.rules.goods.len()];
        let mut days = vec![Fraction::integer(0); definition.methods.len()];
        days[self.method] = work;
        let building = &mut self.place.buildings[0];
        let plan =
            plan_morning(&self.rules, &definition, building, &prices, 6, &none, &days).unwrap();
        let taken = plan.reservation.stock.iter();
        let split: Vec<_> = taken.map(|&old| HoldSplit { old, made: 0 }).collect();
        let (_, theirs) = plan
            .consume_shared(&self.rules, &definition, building, &split, &none)
            .unwrap();
        let barley = good(&self.rules, BARLEY_BAGS);
        let mut bag = vec![0; self.rules.goods.len()];
        bag[barley] = 1000;
        let share = growth(&self.rules, &definition, &bag, &theirs).unwrap();
        let share = share[&u32::try_from(barley).unwrap()];
        let finished = std::mem::take(&mut building.recipe_state.to_order.finished);
        (finished, share)
    }

    pub fn payday(&mut self) {
        close_month(&self.rules, &mut self.place.buildings[0]).unwrap();
    }

    pub fn reload(&mut self) {
        let saved = world(vec![self.place.clone()]).to_bytes().unwrap();
        let mut read = EconomyState::from_bytes(&saved).unwrap();
        // Prices are worked out again after loading.
        let prices = std::mem::take(&mut self.place.prices_milli);
        self.place = read.places.remove(0);
        self.place.prices_milli = prices;
    }

    /// The stone in the pantry that no work has worn yet, in thousandths of a load.
    pub fn stone_open(&self) -> ExactRatio {
        let state = &self.place.buildings[0].recipe_state;
        let stone = good(&self.rules, "stone");
        let credit = state
            .monthly_inputs
            .get(&u32::try_from(self.method).unwrap())
            .and_then(|goods| goods.get(&u32::try_from(stone).unwrap()))
            .map_or(ExactRatio::ZERO, |round| {
                round.prepaid().unwrap().to_exact_ratio()
            });
        credit + ExactRatio::from(state.pantry_milli.get("stone").copied().unwrap_or(0))
    }

    pub fn orders_stone(&self) -> u64 {
        building_wants(&self.rules, &self.place, 0).wants[good(&self.rules, "stone")]
    }
}
