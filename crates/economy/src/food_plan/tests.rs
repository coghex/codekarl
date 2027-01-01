use super::*;
use crate::fixtures::{good, shipped};

const GRAINS: [&str; 2] = ["oats", "barley"];
pub(crate) const OAT_MEAL: &str = "test_oat_meal";

pub(crate) fn mark(good: &mut Good) {
    good.unmilled_kcal = std::mem::take(&mut good.kcal);
}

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
pub(crate) fn marked() -> Rules {
    let mut rules = shipped();
    add_meals(&mut rules);
    for id in GRAINS {
        let at = good(&rules, id);
        mark(&mut rules.goods[at]);
    }
    for diet in rules.diet_profiles.values_mut() {
        let grain = GRAINS.iter().filter_map(|id| diet.remove(*id)).sum();
        diet.insert("flour".to_owned(), grain);
    }
    rules.clone()
}

fn refused(rules: &Rules) -> String {
    rules.validate("economy.toml").unwrap_err().entry
}

#[test]
fn ck894_no_shipped_grain_is_marked_and_a_marked_one_is_no_meal() {
    let rules = shipped();
    assert!(!rules.milling_active());
    let value: Vec<u64> = rules.goods.iter().map(Good::food_value).collect();
    assert!(
        rules
            .goods
            .iter()
            .all(|good| good.food_value() == good.kcal)
    );
    let rules = marked();
    rules.validate("economy.toml").unwrap();
    assert!(rules.milling_active());
    for (good, value) in rules.goods.iter().zip(value) {
        let grain = GRAINS.contains(&good.id.as_str());
        assert_eq!(good.is_unmilled(), grain, "{}", good.id);
        assert_eq!(good.food_value(), value, "{}", good.id);
        assert_eq!(good.kcal, if grain { 0 } else { value }, "{}", good.id);
    }
}

#[test]
fn ck894_a_marked_grain_needs_its_mill_and_a_diet_of_flour() {
    // A diet still asks for the grain itself, or for a class that it belongs to.
    let mut rules = marked();
    let diet = rules.diet_profiles.get_mut("peasant").unwrap();
    let flour = diet.remove("flour").unwrap();
    diet.insert("oats".to_owned(), flour);
    assert_eq!(refused(&rules), "diet_profiles.peasant.oats");
    let mut rules = marked();
    let oats = good(&rules, "oats");
    rules.goods[oats].tags.push("flour".to_owned());
    assert_eq!(refused(&rules), "diet_profiles.clergy.flour");
    // No diet asks for flour.
    let mut rules = marked();
    for diet in rules.diet_profiles.values_mut() {
        let flour = diet.remove("flour").unwrap();
        *diet.get_mut("vegetables").unwrap() += flour;
    }
    assert_eq!(refused(&rules), "goods.oats.unmilled_kcal");
    // Nothing grinds it, or what is ground of it is no meal either.
    let mut rules = marked();
    let peas = good(&rules, "peas_beans");
    mark(&mut rules.goods[peas]);
    assert_eq!(refused(&rules), "goods.peas_beans.unmilled_kcal");
    let mut rules = marked();
    let oats = good(&rules, "oats");
    let flours = flours_of(&rules, &rules.goods[oats]);
    let flours: Vec<String> = flours.iter().map(|flour| flour.id.clone()).collect();
    for id in flours {
        let flour = good(&rules, &id);
        mark(&mut rules.goods[flour]);
    }
    assert_eq!(refused(&rules), "goods.oats.unmilled_kcal");
    // A good has one food value, and only food can be marked.
    let mut rules = marked();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 1;
    assert_eq!(refused(&rules), "goods.oats.unmilled_kcal");
    let mut rules = marked();
    let straw = good(&rules, "straw");
    rules.goods[straw].unmilled_kcal = 1000;
    assert_eq!(refused(&rules), "goods.straw.unmilled_kcal");
}
