//! Homes whose grain must be milled, and what they count on of it (CK-894, CK-895).
//!
//! The tests of the food plan, of the swap and of the noon market share these with the tests of trade in the crates above (CK-925).

use std::collections::BTreeMap;

use ck_sim::{Canonical, Reader};

use crate::fixtures::{good, mark_unmilled, shipped};
use crate::food_plan::GrainPlace;
use crate::trade_data::{Job, JobKind};
use crate::{EconomyState, PlaceState, RecipeInput, Rules, fixtures};

pub(crate) const GRAINS: [&str; 2] = ["oats", "barley"];

pub const OAT_MEAL: &str = "test_oat_meal";

/// Adds a flour of each grain, a fifth of its food in each bag, and its recipe wherever ale is brewed.
fn add_meals(rules: &mut Rules) {
    for (grain, meal) in GRAINS.into_iter().zip([OAT_MEAL, "test_barley_meal"]) {
        let mut flour = rules.goods[good(rules, grain)].clone();
        meal.clone_into(&mut flour.id);
        flour.kcal /= 5;
        flour.tags.push("flour".to_owned());
        flour.tags.retain(|tag| tag != "animal_feed");
        rules.goods.push(flour);
        for method in rules
            .buildings
            .iter_mut()
            .flat_map(|kind| &mut kind.methods)
        {
            let ale = |recipe: &&crate::Recipe| recipe.outputs_milli.contains_key("ale");
            if let Some(mut recipe) = method.recipes.iter().find(ale).cloned() {
                recipe.input = RecipeInput::Good(grain.to_owned());
                recipe.outputs_milli = std::iter::once((meal.to_owned(), 5000)).collect();
                method.recipes.push(recipe);
            }
        }
    }
}

/// The shipped rules with both grains marked, and every diet asking for flour in their place.
pub fn marked() -> Rules {
    let mut rules = shipped();
    add_meals(&mut rules);
    for id in GRAINS {
        let at = good(&rules, id);
        mark_unmilled(&mut rules.goods[at]);
    }
    for diet in rules.diet_profiles.values_mut() {
        let grain = GRAINS.iter().filter_map(|id| diet.remove(*id)).sum();
        diet.insert("flour".to_owned(), grain);
    }
    rules.clone()
}

pub fn reload(place: &PlaceState) -> PlaceState {
    let mut bytes = Vec::new();
    fixtures::world(vec![place.clone()])
        .encode(&mut bytes)
        .unwrap();
    let mut state = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    let mut loaded = state.places.remove(0);
    // The prices are reckoned again when a game is loaded.
    loaded.prices_milli.clone_from(&place.prices_milli);
    loaded
}

pub const STORE: GrainPlace = GrainPlace::Store;

/// A job of the first home that waits for so many units.
pub fn waits(rules: &Rules, place: &mut PlaceState, good: usize, units: u64) {
    let mut need_goods = vec![0; rules.goods.len()];
    need_goods[good] = units;
    place.trade.jobs.push(Job {
        number: place.trade.jobs.len() as u64 + 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
}

pub fn key(index: usize) -> u32 {
    u32::try_from(index).unwrap()
}

pub const HOME: usize = 0;

pub const SELLER: usize = 1;
