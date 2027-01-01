//! Recipe food credit, derived from authored batch quantities.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{DataError, Method, Recipe, RecipeInput, Rules, missing_data};

fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

/// The minimum food gain of one nominal batch over its eligible class members.
#[expect(
    clippy::too_many_lines,
    reason = "All member combinations and their physical byproducts must be valued together."
)]
pub(crate) fn recipe_gain(
    rules: &Rules,
    method: &Method,
    recipe: &Recipe,
) -> Result<ExactRatio, DataError> {
    // Each candidate is its input kcal and the physical amount of each class consumed.
    let mut candidates = vec![(zero(), BTreeMap::<String, ExactRatio>::new())];
    let ingredients =
        std::iter::once((&recipe.input, recipe.input_units, recipe.input_denominator)).chain(
            recipe.extra_inputs.iter().map(|item| {
                (
                    &item.input,
                    item.quantity.numerator,
                    item.quantity.denominator,
                )
            }),
        );
    for (input, numerator, denominator) in ingredients {
        if denominator == 0 {
            return Err(missing_data("food.credit".into(), "zero input denominator"));
        }
        let amount = ExactRatio::from_signed(i128::from(numerator), i128::from(denominator));
        let mut options = Vec::new();
        match input {
            RecipeInput::Good(id) => {
                let good = rules
                    .goods
                    .iter()
                    .find(|good| &good.id == id)
                    .ok_or_else(|| missing_data("food.credit".into(), "unknown input good"))?;
                let is_herd = rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == *id);
                options.push((
                    if is_herd {
                        zero()
                    } else {
                        &amount * BigInt::from(good.kcal)
                    },
                    None,
                ));
            }
            RecipeInput::Class(class) => {
                for good in &rules.goods {
                    let contribution = good.category_supplied(class, 1);
                    let quality = method
                        .input_quality_pm
                        .get(&good.id)
                        .copied()
                        .unwrap_or(1000);
                    if contribution == 0 || quality == 0 {
                        continue;
                    }
                    let effective = ExactRatio::new(
                        BigInt::from(contribution) * BigInt::from(quality),
                        1_000_000.into(),
                    );
                    let physical = (&amount / BigInt::from(1000)) / effective;
                    let is_herd = rules
                        .herd_species
                        .iter()
                        .any(|species| species.animal == good.id);
                    let kcal = if is_herd {
                        zero()
                    } else {
                        &physical * BigInt::from(good.kcal)
                    };
                    options.push((kcal, Some((class.clone(), physical))));
                }
                if options.is_empty() {
                    return Err(missing_data(
                        "food.credit".into(),
                        "class has no eligible members",
                    ));
                }
            }
            RecipeInput::Butcher(_) | RecipeInput::Milk(_) | RecipeInput::Shear(_) => {
                options.push((zero(), None));
            }
        }
        let mut next = Vec::new();
        for (kcal, classes) in candidates {
            for (added, physical) in &options {
                let mut classes = classes.clone();
                if let Some((class, quantity)) = physical {
                    *classes.entry(class.clone()).or_insert_with(zero) += quantity;
                }
                next.push((&kcal + added, classes));
            }
        }
        candidates = next;
    }
    let mut main = zero();
    for (id, milli) in &recipe.outputs_milli {
        let good = rules
            .goods
            .iter()
            .find(|good| &good.id == id)
            .ok_or_else(|| missing_data("food.credit".into(), "unknown output good"))?;
        main += ExactRatio::new(BigInt::from(*milli) * BigInt::from(good.kcal), 1000.into());
    }
    let mut best = None;
    for (input, classes) in candidates {
        let mut output = main.clone();
        for byproduct in &recipe.physical_byproducts {
            if byproduct.quantity.denominator == 0 {
                return Err(missing_data(
                    "food.credit".into(),
                    "zero byproduct denominator",
                ));
            }
            let good = rules
                .goods
                .iter()
                .find(|good| good.id == byproduct.output_good)
                .ok_or_else(|| missing_data("food.credit".into(), "unknown byproduct"))?;
            let amount = classes
                .get(&byproduct.input_class)
                .cloned()
                .unwrap_or_else(zero);
            output += amount
                * ExactRatio::new(
                    BigInt::from(byproduct.quantity.numerator) * BigInt::from(good.kcal),
                    byproduct.quantity.denominator.into(),
                );
        }
        let gain = (output - input).max(zero());
        best = Some(best.map_or(gain.clone(), |old: ExactRatio| old.min(gain)));
    }
    Ok(best.unwrap_or_else(zero))
}

/// Rates per recipe output good across every method of the building kind; `None` denotes raw output.
///
/// # Errors
/// Returns an error for a recipe good outside the rules.
pub fn building_recipe_rates(
    rules: &Rules,
    definition: &crate::BuildingType,
) -> Result<Vec<Option<ExactRatio>>, DataError> {
    let mut rates: Vec<Option<ExactRatio>> = vec![None; rules.goods.len()];
    for method in &definition.methods {
        for recipe in &method.recipes {
            let mut main = zero();
            for (id, milli) in &recipe.outputs_milli {
                let good = rules
                    .goods
                    .iter()
                    .find(|good| &good.id == id)
                    .ok_or_else(|| missing_data("food.credit".into(), "unknown output good"))?;
                main +=
                    ExactRatio::new(BigInt::from(*milli) * BigInt::from(good.kcal), 1000.into());
            }
            let gain = if main == zero() {
                zero()
            } else {
                recipe_gain(rules, method, recipe)?
            };
            for id in recipe.outputs_milli.keys() {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| &good.id == id)
                    .ok_or_else(|| missing_data("food.credit".into(), "unknown output good"))?;
                let rate = if main == zero() {
                    zero()
                } else {
                    gain.clone().min(main.clone()) * BigInt::from(rules.goods[index].kcal) / &main
                };
                rates[index] = Some(
                    rates[index]
                        .take()
                        .map_or(rate.clone(), |old| old.min(rate)),
                );
            }
            for product in &recipe.physical_byproducts {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == product.output_good)
                    .ok_or_else(|| missing_data("food.credit".into(), "unknown byproduct"))?;
                rates[index] = Some(zero());
            }
        }
    }
    Ok(rates)
}

/// A contiguous run of units with the step's whole-kcal credit divided by largest remainder.
#[derive(Clone, Debug)]
pub struct CreditLot {
    pub(crate) units: u64,
    pub(crate) per_unit: u64,
    pub(crate) extra: u64,
    /// Spoilage remainder carried by this lot, in millionths of a whole unit.
    pub(crate) spoilage_age: u128,
    /// An owner's wage from its building's saved make, still being routed.
    /// Holds the good's price that day (CK-655).
    pub(crate) owner_move: Option<u64>,
    /// A daily output lot becomes make only if its source building retains it.
    pub(crate) own_make: bool,
}

impl CreditLot {
    pub(crate) fn new(units: u64, kcal: u64) -> Option<Self> {
        if units == 0 {
            return (kcal == 0).then_some(Self {
                units: 0,
                per_unit: 0,
                extra: 0,
                spoilage_age: 0,
                owner_move: None,
                own_make: false,
            });
        }
        Some(Self {
            units,
            per_unit: kcal / units,
            extra: kcal % units,
            spoilage_age: 0,
            owner_move: None,
            own_make: false,
        })
    }

    pub(crate) fn take(&mut self, units: u64) -> Option<Self> {
        if units > self.units {
            return None;
        }
        let extra = units.min(self.extra);
        let age = crate::spoilage::moved_remainder(self.units, self.spoilage_age, units)?;
        self.spoilage_age = self.spoilage_age.checked_sub(age)?;
        self.units -= units;
        self.extra -= extra;
        Some(Self {
            units,
            per_unit: self.per_unit,
            extra,
            spoilage_age: age,
            owner_move: self.owner_move,
            own_make: self.own_make,
        })
    }

    pub(crate) fn kcal(&self) -> Option<u64> {
        self.units
            .checked_mul(self.per_unit)?
            .checked_add(self.extra)
    }
}

/// Build per-good credit lots for the whole emitted recipe and raw units.
pub(crate) fn output_lots(
    rules: &Rules,
    rates: Option<&[Option<ExactRatio>]>,
    output: &[u64],
    recipe_output: Option<&[u64]>,
) -> Result<Vec<std::collections::VecDeque<CreditLot>>, DataError> {
    if output.len() != rules.goods.len()
        || recipe_output.is_some_and(|values| values.len() != output.len())
    {
        return Err(missing_data(
            "food.credit".into(),
            "output dimensions differ",
        ));
    }
    if rates.is_some_and(|rates| rates.len() != output.len()) {
        return Err(missing_data("food.credit".into(), "rate dimensions differ"));
    }
    let mut result = Vec::with_capacity(output.len());
    for (good, units) in output.iter().copied().enumerate() {
        let recipe = recipe_output.map_or(0, |values| values[good]);
        let raw = units
            .checked_sub(recipe)
            .ok_or_else(|| missing_data("food.credit".into(), "recipe output exceeds total"))?;
        let mut lots = std::collections::VecDeque::new();
        if recipe > 0 {
            let rate = rates
                .and_then(|rates| rates[good].as_ref())
                .cloned()
                .unwrap_or_else(zero);
            let total = u64::try_from((rate * BigInt::from(recipe)).to_integer())
                .map_err(|_| missing_data("food.credit".into(), "recipe credit overflow"))?;
            lots.push_back(
                CreditLot::new(recipe, total)
                    .ok_or_else(|| missing_data("food.credit".into(), "invalid recipe lot"))?,
            );
        }
        if raw > 0 {
            // Keep the per-unit rate until the lot is routed: most of an enormous
            // output may overflow storage and never become anyone's receipt.
            lots.push_back(CreditLot {
                units: raw,
                per_unit: rules.goods[good].kcal,
                extra: 0,
                spoilage_age: 0,
                owner_move: None,
                own_make: false,
            });
        }
        result.push(lots);
    }
    Ok(result)
}

pub(crate) fn take_lots(
    pool: &mut std::collections::VecDeque<CreditLot>,
    mut units: u64,
) -> Option<Vec<CreditLot>> {
    let mut result = Vec::new();
    while units > 0 {
        let first = pool.front_mut()?;
        let take = units.min(first.units);
        result.push(first.take(take)?);
        units -= take;
        if first.units == 0 {
            pool.pop_front();
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_credit_uses_effective_units_and_the_smallest_member_gain() {
        let mut rules = crate::fixtures::rules();
        let honey = crate::fixtures::good(&rules, "honey");
        let apples = crate::fixtures::good(&rules, "apples");
        for index in [honey, apples] {
            rules.goods[index].tags.push("test_sweetener".into());
            rules.goods[index]
                .supplies
                .insert("test_sweetener".into(), 1000);
        }
        rules.goods[apples].kcal = 1000;
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let mut method = farm
            .methods
            .iter()
            .find(|method| method.id == "mead_making")
            .unwrap()
            .clone();
        method.recipes[0].input = RecipeInput::Class("test_sweetener".into());
        method.recipes[0].input_units = 3000;
        assert_eq!(
            recipe_gain(&rules, &method, &method.recipes[0]).unwrap(),
            ExactRatio::from(1360)
        );
        rules.goods[apples]
            .tags
            .retain(|tag| tag != "test_sweetener");
        rules.goods[honey]
            .supplies
            .insert("test_sweetener".into(), 500);
        assert_eq!(
            recipe_gain(&rules, &method, &method.recipes[0]).unwrap(),
            zero()
        );
    }

    #[test]
    fn building_uses_the_lowest_rate_for_a_shared_output() {
        let rules = crate::fixtures::rules();
        let farm_index = rules
            .buildings
            .iter()
            .position(|building| building.id == "farm")
            .unwrap();
        let mut definition = rules.buildings[farm_index].clone();
        let mead_index = definition
            .methods
            .iter()
            .position(|method| method.id == "mead_making")
            .unwrap();
        let mut grain_method = definition.methods[mead_index].clone();
        grain_method.recipes[0].input = RecipeInput::Good("barley".into());
        grain_method.recipes[0].input_units = 1;
        let mead = crate::fixtures::good(&rules, "mead");
        assert_eq!(
            building_recipe_rates(&rules, &definition).unwrap()[mead],
            Some(ExactRatio::from(1360))
        );
        definition.methods.push(grain_method);
        assert_eq!(
            building_recipe_rates(&rules, &definition).unwrap()[mead],
            Some(zero())
        );
    }

    #[test]
    fn gain_considers_every_combination_of_two_input_classes() {
        let mut rules = crate::fixtures::rules();
        let honey = crate::fixtures::good(&rules, "honey");
        let apples = crate::fixtures::good(&rules, "apples");
        let oats = crate::fixtures::good(&rules, "oats");
        let barley = crate::fixtures::good(&rules, "barley");
        for (index, class, kcal) in [
            (honey, "first", 1000),
            (apples, "first", 2000),
            (oats, "second", 500),
            (barley, "second", 300),
        ] {
            rules.goods[index].tags.push(class.into());
            rules.goods[index].supplies.insert(class.into(), 1000);
            rules.goods[index].kcal = kcal;
        }
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let mut method = farm
            .methods
            .iter()
            .find(|method| method.id == "mead_making")
            .unwrap()
            .clone();
        method.recipes[0].input = RecipeInput::Class("first".into());
        method.recipes[0].input_units = 1000;
        method.recipes[0].extra_inputs = vec![crate::RecipeIngredient {
            input: RecipeInput::Class("second".into()),
            quantity: crate::ProductionRatio {
                numerator: 1000,
                denominator: 1,
            },
        }];
        assert_eq!(
            recipe_gain(&rules, &method, &method.recipes[0]).unwrap(),
            ExactRatio::from(3000)
        );
    }

    #[test]
    fn byproduct_gain_cannot_credit_main_output_above_its_own_kcal() {
        let mut rules = crate::fixtures::rules();
        let honey = crate::fixtures::good(&rules, "honey");
        let mead = crate::fixtures::good(&rules, "mead");
        let apples = crate::fixtures::good(&rules, "apples");
        rules.goods[honey].kcal = 2000;
        rules.goods[honey].tags.push("test_input".into());
        rules.goods[honey]
            .supplies
            .insert("test_input".into(), 1000);
        rules.goods[mead].kcal = 1000;
        rules.goods[apples].kcal = 3000;
        let mut definition = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .clone();
        let mut method = definition
            .methods
            .iter()
            .find(|method| method.id == "mead_making")
            .unwrap()
            .clone();
        method.recipes[0].input = RecipeInput::Class("test_input".into());
        method.recipes[0].input_units = 1000;
        method.recipes[0].physical_byproducts = vec![crate::PhysicalByproduct {
            input_class: "test_input".into(),
            output_good: "apples".into(),
            quantity: crate::ProductionRatio {
                numerator: 1,
                denominator: 1,
            },
        }];
        assert_eq!(
            recipe_gain(&rules, &method, &method.recipes[0]).unwrap(),
            ExactRatio::from(2000)
        );
        definition.methods = vec![method];
        let rates = building_recipe_rates(&rules, &definition).unwrap();
        assert_eq!(rates[mead], Some(ExactRatio::from(1000)));
        assert_eq!(rates[apples], Some(zero()));
    }

    #[test]
    fn unit_credit_follows_split_lots_without_repeating_the_remainder() {
        let mut lot = CreditLot::new(3, 4).unwrap();
        assert_eq!(lot.take(1).unwrap().kcal(), Some(2));
        assert_eq!(lot.take(1).unwrap().kcal(), Some(1));
        assert_eq!(lot.take(1).unwrap().kcal(), Some(1));
        assert!(lot.take(1).is_none());
    }

    #[test]
    fn shipped_recipe_gains_include_class_quality_and_byproducts() {
        let rules = crate::fixtures::rules();
        let farm = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap();
        let method = |id: &str| farm.methods.iter().find(|method| method.id == id).unwrap();
        let mead = method("mead_making");
        assert_eq!(
            recipe_gain(&rules, mead, &mead.recipes[0]).unwrap(),
            ExactRatio::from(1360)
        );
        let cheese = method("cheese_making");
        for recipe in &cheese.recipes {
            assert_eq!(recipe_gain(&rules, cheese, recipe).unwrap(), zero());
        }
        let butter = method("butter_making");
        assert_eq!(
            recipe_gain(&rules, butter, &butter.recipes[0]).unwrap(),
            zero()
        );
    }
}
