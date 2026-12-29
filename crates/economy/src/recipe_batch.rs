//! Exact pooled batch limits and rounded input commitments.

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{DataError, Rules, fuel, missing_data, recipe, supply};

/// One direct or class input's exact normalized units per batch.
#[derive(Clone, Debug)]
pub struct Requirement {
    /// Good or class and its method-specific qualities.
    pub input: supply::Input,
    /// Quantity of this input per batch.
    pub per_batch: ExactRatio,
}

/// A pooled batch decision, before output attribution to level records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Exact number of batches made.
    pub batches: ExactRatio,
    /// Exact physical quantity from each good, by input and good.
    pub physical: Vec<Vec<ExactRatio>>,
    /// Pooled physical debit rounded up once per good, in milli-units.
    pub debit_milli: Vec<u64>,
}

/// Exact pooled batches and their outputs before per-level output rounding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipePlan {
    /// Batch and input commitments.
    pub inputs: Plan,
    /// Exact output amounts in physical good units.
    pub outputs: std::collections::BTreeMap<String, ExactRatio>,
}

/// The goods that a recipe makes, by-products too, in data order.
///
/// # Errors
/// Returns an error for an unknown good.
pub(crate) fn makes(rules: &Rules, recipe: &crate::Recipe) -> Result<Vec<usize>, DataError> {
    let outputs = recipe.outputs_milli.keys();
    let products = &recipe.physical_byproducts;
    let mut goods = outputs
        .chain(products.iter().map(|product| &product.output_good))
        .map(|id| {
            let mut goods = rules.goods.iter();
            goods
                .position(|good| &good.id == id)
                .ok_or_else(|| missing_data("recipe.batch".into(), "unknown output"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    goods.sort_unstable();
    goods.dedup();
    Ok(goods)
}

/// Convert authored stock inputs to exact normalized requirements.
///
/// # Errors
/// Returns an error for an invalid good, input type or coefficient.
pub fn requirements(
    rules: &Rules,
    method: &crate::Method,
    recipe: &crate::Recipe,
) -> Result<Vec<Requirement>, DataError> {
    let make_input = |input: &crate::RecipeInput,
                      numerator: u64,
                      denominator: u64|
     -> Result<Requirement, DataError> {
        if numerator == 0 || denominator == 0 {
            return Err(missing_data("recipe.batch".into(), "invalid coefficient"));
        }
        let quantity = ExactRatio::from_signed(i128::from(numerator), i128::from(denominator));
        match input {
            crate::RecipeInput::Good(id) => {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| &good.id == id)
                    .ok_or_else(|| missing_data("recipe.batch".into(), "unknown good"))?;
                Ok(Requirement {
                    input: supply::Input::Good(good),
                    per_batch: quantity,
                })
            }
            crate::RecipeInput::Class(id) => Ok(Requirement {
                input: supply::Input::Class {
                    id: id.clone(),
                    quality: method.input_quality_pm.clone(),
                },
                per_batch: quantity / BigInt::from(1000),
            }),
            _ => Err(missing_data("recipe.batch".into(), "non-stock input")),
        }
    };
    let mut requirements = vec![make_input(
        &recipe.input,
        recipe.input_units,
        recipe.input_denominator,
    )?];
    for item in &recipe.extra_inputs {
        requirements.push(make_input(
            &item.input,
            item.quantity.numerator,
            item.quantity.denominator,
        )?);
    }
    Ok(requirements)
}

/// Plan an authored class or good recipe against a work budget and pantry.
///
/// # Errors
/// Returns an error for an invalid ingredient, coefficient or input ledger.
pub fn plan_recipe(
    rules: &Rules,
    prices: &[u64],
    method: &crate::Method,
    recipe: &crate::Recipe,
    available_milli: &[u64],
    work_days: &ExactRatio,
) -> Result<RecipePlan, DataError> {
    use std::collections::BTreeMap;
    let requirements = requirements(rules, method, recipe)?;
    if recipe.work_milli == 0 {
        return Err(missing_data("recipe.batch".into(), "zero recipe work"));
    }
    let max_batches = work_days * BigInt::from(1000) / BigInt::from(recipe.work_milli);
    let filtered;
    let available = if method.fuel_after_homes
        && fuel::is_zero_procurement_recipe_input(rules, method, &recipe.input)
    {
        filtered = available_milli
            .iter()
            .zip(&rules.goods)
            .enumerate()
            .map(|(good, (&amount, item))| {
                if item.category_supplied("fuel", 1) == 0
                    || matches!(&recipe.input, crate::RecipeInput::Good(id) if id == &item.id)
                    || (fuel::is_home_fuel(item)
                        && fuel::after_homes::fuel_margin_allows(
                            rules, prices, method, recipe, good,
                        ))
                {
                    amount
                } else {
                    0
                }
            })
            .collect::<Vec<_>>();
        filtered.as_slice()
    } else {
        available_milli
    };
    let inputs = plan_for(
        rules,
        prices,
        available,
        &requirements,
        &max_batches,
        method.fuel_after_homes,
    )?;
    let mut outputs = BTreeMap::<String, ExactRatio>::new();
    for (id, amount) in &recipe.outputs_milli {
        outputs.insert(
            id.clone(),
            &inputs.batches * ExactRatio::from_signed(i128::from(*amount), 1000),
        );
    }
    for product in &recipe.physical_byproducts {
        if product.quantity.denominator == 0 {
            return Err(missing_data(
                "recipe.batch".into(),
                "zero byproduct denominator",
            ));
        }
        let physical = requirements.iter().zip(&inputs.physical)
            .filter(|(requirement, _)| matches!(&requirement.input, supply::Input::Class { id, .. } if id == &product.input_class))
            .flat_map(|(_, amounts)| amounts.iter())
            .fold(ExactRatio::ZERO, |sum, amount| sum + amount);
        let made = physical
            * ExactRatio::from_signed(
                i128::from(product.quantity.numerator),
                i128::from(product.quantity.denominator),
            );
        *outputs.entry(product.output_good.clone()).or_default() += made;
    }
    Ok(RecipePlan { inputs, outputs })
}

fn members(
    rules: &Rules,
    prices: &[u64],
    input: &supply::Input,
    home_fuels_only: bool,
) -> Result<Vec<(usize, ExactRatio)>, DataError> {
    match input {
        supply::Input::Good(index) if *index < rules.goods.len() => {
            Ok(vec![(*index, ExactRatio::ONE)])
        }
        supply::Input::Good(_) => Err(missing_data("recipe.batch".into(), "unknown good")),
        supply::Input::BuildingClass(_) => Err(missing_data(
            "recipe.batch".into(),
            "building class is not a recipe input",
        )),
        supply::Input::Class { id, quality } => {
            let mut order = fuel::class_ranking(rules, prices, id, quality, false)?;
            if home_fuels_only && id == "fuel" {
                order.retain(|&index| fuel::is_home_fuel(&rules.goods[index]));
            }
            Ok(order
                .into_iter()
                .map(|index| {
                    let good = &rules.goods[index];
                    let effective = ExactRatio::new(
                        BigInt::from(good.category_supplied(id, 1))
                            * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
                        1_000_000.into(),
                    );
                    (index, effective)
                })
                .collect())
        }
    }
}

/// Limit batches by work and input requirements, then commit each good's pooled
/// debit once, rounded up to a milli-unit. Two inputs may overlap; larger sets
/// must have disjoint goods.
///
/// `available_milli` includes the input pantry and whole goods available for
/// opening. Class members draw by effective price.
/// The returned physical quantities precede rounding, for byproducts.
///
/// # Errors
/// Returns an error for invalid quantities or dimensions, unsupported ingredient
/// count, arithmetic overflow, or inconsistent pooled input commitments.
pub fn plan(
    rules: &Rules,
    prices: &[u64],
    available_milli: &[u64],
    inputs: &[Requirement],
    work_limit: &ExactRatio,
) -> Result<Plan, DataError> {
    plan_for(rules, prices, available_milli, inputs, work_limit, false)
}

#[expect(
    clippy::too_many_lines,
    reason = "The exact pooled limit and its ordered commitments share one input ledger."
)]
fn plan_for(
    rules: &Rules,
    prices: &[u64],
    available_milli: &[u64],
    inputs: &[Requirement],
    work_limit: &ExactRatio,
    home_fuels_only: bool,
) -> Result<Plan, DataError> {
    let zero = ExactRatio::ZERO;
    if prices.len() != rules.goods.len()
        || available_milli.len() != rules.goods.len()
        || inputs.is_empty()
        || work_limit < &zero
        || inputs.iter().any(|item| item.per_batch <= zero)
    {
        return Err(missing_data(
            "recipe.batch".into(),
            "invalid batch dimensions or input",
        ));
    }
    let stock: Vec<_> = available_milli
        .iter()
        .map(|&milli| ExactRatio::from_signed(i128::from(milli), 1000))
        .collect();
    let sources = inputs
        .iter()
        .map(|input| members(rules, prices, &input.input, home_fuels_only))
        .collect::<Result<Vec<_>, _>>()?;
    if sources.len() > 2
        && sources.iter().enumerate().any(|(index, source)| {
            sources[index + 1..].iter().any(|other| {
                source
                    .iter()
                    .any(|(good, _)| other.iter().any(|(candidate, _)| good == candidate))
            })
        })
    {
        return Err(missing_data(
            "recipe.batch".into(),
            "three or more inputs share a good",
        ));
    }
    let capacities: Vec<_> = sources
        .iter()
        .map(|source| {
            source.iter().fold(zero.clone(), |sum, (good, value)| {
                sum + &stock[*good] * value
            })
        })
        .collect();
    let mut limit = work_limit.clone();
    for (capacity, input) in capacities.iter().zip(inputs) {
        limit = limit.min(capacity / &input.per_batch);
    }
    if inputs.len() == 2 && limit > zero {
        // The first ingredient draws in price order. Its exhaustion boundaries
        // partition the batch count into linear intervals. On each interval,
        // solve the second ingredient's remaining-capacity inequality exactly.
        let mut other_value = vec![zero.clone(); stock.len()];
        for (good, value) in &sources[1] {
            other_value[*good] = value.clone();
        }
        let mut prior_a = zero.clone();
        let mut prior_b = zero.clone();
        let mut feasible = zero.clone();
        for (good, value_a) in &sources[0] {
            if stock[*good] == zero {
                continue;
            }
            let value_b = &other_value[*good];
            let low = &prior_a / &inputs[0].per_batch;
            if low > limit {
                break;
            }
            let high = (&prior_a + &stock[*good] * value_a) / &inputs[0].per_batch;
            let numerator = &capacities[1] - &prior_b + &prior_a * value_b / value_a;
            let denominator = &inputs[1].per_batch + &inputs[0].per_batch * value_b / value_a;
            let bound = numerator / denominator;
            let candidate = limit.clone().min(high).min(bound);
            if candidate >= low {
                feasible = feasible.max(candidate);
            }
            prior_a += &stock[*good] * value_a;
            prior_b += &stock[*good] * value_b;
        }
        limit = feasible;
    }
    let mut remaining = stock;
    let mut physical = Vec::with_capacity(inputs.len());
    for (input, source) in inputs.iter().zip(&sources) {
        let need = &limit * &input.per_batch;
        let drawn = match &input.input {
            supply::Input::BuildingClass(_) => {
                return Err(missing_data(
                    "recipe.batch".into(),
                    "building class is not a recipe input",
                ));
            }
            supply::Input::Class { id, quality } => {
                recipe::draw_class(rules, prices, &mut remaining, id, quality, &need)?
            }
            supply::Input::Good(index) => {
                let mut result = vec![zero.clone(); remaining.len()];
                if remaining[*index] < need {
                    return Err(missing_data("recipe.batch".into(), "input underflow"));
                }
                remaining[*index] -= &need;
                result[*index] = need.clone();
                result
            }
        };
        let provided = source.iter().fold(zero.clone(), |sum, (good, value)| {
            sum + &drawn[*good] * value
        });
        if provided != need {
            return Err(missing_data("recipe.batch".into(), "class input underflow"));
        }
        physical.push(drawn);
    }
    let mut debit_milli = vec![0_u64; available_milli.len()];
    for good in 0..debit_milli.len() {
        let exact = physical
            .iter()
            .fold(zero.clone(), |sum, input| sum + &input[good]);
        let milli = u64::try_from((exact * BigInt::from(1000)).ceil().to_integer())
            .map_err(|_| missing_data("recipe.batch".into(), "input debit overflow"))?;
        if milli > available_milli[good] {
            return Err(missing_data(
                "recipe.batch".into(),
                "rounded input exceeds pantry",
            ));
        }
        debit_milli[good] = milli;
    }
    Ok(Plan {
        batches: limit,
        physical,
        debit_milli,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;

    fn q(n: i64, d: i64) -> ExactRatio {
        ExactRatio::from_signed(i128::from(n), i128::from(d))
    }
    fn class(id: &str, amount: ExactRatio, quality: BTreeMap<String, u64>) -> Requirement {
        Requirement {
            input: supply::Input::Class {
                id: id.into(),
                quality,
            },
            per_batch: amount,
        }
    }
    fn fixture() -> (Rules, Vec<u64>) {
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let prices = rules.goods.iter().map(|good| good.base_price).collect();
        (rules, prices)
    }

    #[test]
    fn ck518_monthly_curer_prices_three_disjoint_inputs() {
        let (rules, prices) = fixture();
        let method = rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|m| m.id == "fish_curing")
            .unwrap();
        let fish = crate::fixtures::good(&rules, "white_fish");
        let salt = crate::fixtures::good(&rules, "sea_salt");
        let wood = crate::fixtures::good(&rules, "hardwood");
        let mut stock = vec![0; rules.goods.len()];
        stock[fish] = 3000;
        stock[salt] = 250;
        stock[wood] = 100_000;
        let whole = plan_recipe(
            &rules,
            &prices,
            method,
            &method.recipes[0],
            &stock,
            &q(30, 1000),
        )
        .unwrap();
        assert_eq!(whole.outputs["cured_fish"], q(1, 1));
        assert_eq!(whole.inputs.physical[0][fish], q(100, 37));
        assert_eq!(
            (
                whole.inputs.debit_milli[fish],
                whole.inputs.debit_milli[salt]
            ),
            (2703, 250)
        );
        stock[salt] = 125;
        let half = plan_recipe(
            &rules,
            &prices,
            method,
            &method.recipes[0],
            &stock,
            &q(30, 1000),
        )
        .unwrap();
        assert_eq!(half.outputs["cured_fish"], q(1, 2));
        assert_eq!(half.inputs.physical[0][fish], q(50, 37));
        assert_eq!(
            (half.inputs.debit_milli[fish], half.inputs.debit_milli[salt]),
            (1352, 125)
        );
    }

    /// The owner's amounts for a pound: 1/4 lb of salt and about half a pound of wood (5/1000 of a 50 kg load) for cured fish.
    #[test]
    fn a_thousand_pounds_of_each_keeping_recipe_take_salt_and_wood_as_ordered() {
        let (rules, prices) = fixture();
        for (host, id, main, salt_lb, wood_milli) in [
            ("farm", "fish_curing", "white_fish", 250, 5_000),
            ("monastery", "fish_curing", "white_fish", 250, 5_000),
            ("nunnery", "fish_curing", "white_fish", 250, 5_000),
            ("demesne", "fish_curing", "white_fish", 250, 5_000),
            ("farm", "meat_salting", "beef", 200, 0),
            ("farm", "salt_boiling", "hardwood", 0, 63_500),
        ] {
            let building = rules.buildings.iter().find(|b| b.id == host).unwrap();
            let method = building.methods.iter().find(|m| m.id == id).unwrap();
            let recipe = &method.recipes[0];
            let mut held = vec![0; rules.goods.len()];
            for good in [main, "sea_salt", "hardwood"] {
                held[crate::fixtures::good(&rules, good)] = 10_000_000;
            }
            // Work for exactly a thousand batches of a pound.
            let work = ExactRatio::from(recipe.work_milli);
            let plan = plan_recipe(&rules, &prices, method, recipe, &held, &work).unwrap();
            let made = plan.outputs.values().collect::<Vec<_>>();
            assert_eq!(made, [&q(1000, 1)], "{host} {id}");
            let taken = |good| plan.inputs.debit_milli[crate::fixtures::good(&rules, good)];
            assert_eq!(
                (taken("sea_salt"), taken("hardwood")),
                (salt_lb * 1000, wood_milli),
                "{host} {id}"
            );
        }
    }

    #[test]
    fn mixed_milk_and_salt_keep_physical_byproduct_and_round_at_the_pool() {
        let (rules, prices) = fixture();
        let find = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
        let cow = find("cow_milk");
        let sheep = find("sheep_milk");
        let salt = find("sea_salt");
        let inputs = [
            class(
                "milk",
                q(5, 2),
                BTreeMap::from([("sheep_milk".into(), 1700)]),
            ),
            class("salt", q(1, 16), BTreeMap::new()),
        ];
        let mut stock = vec![0; rules.goods.len()];
        stock[sheep] = 1000;
        stock[cow] = 800;
        stock[salt] = 125;
        let first = plan(&rules, &prices, &stock, &inputs, &q(1, 1)).unwrap();
        assert_eq!(first.batches, q(1, 1));
        assert_eq!(
            (
                first.physical[0][sheep].clone(),
                first.physical[0][cow].clone()
            ),
            (q(1, 1), q(4, 5))
        );
        assert_eq!(
            (&first.physical[0][sheep] + &first.physical[0][cow]) * q(4, 5),
            q(36, 25)
        );
        assert_eq!(
            (
                first.debit_milli[sheep],
                first.debit_milli[cow],
                first.debit_milli[salt]
            ),
            (1000, 800, 63)
        );
        stock[sheep] = 1;
        stock[cow] = 2499;
        stock[salt] = 63;
        let second = plan(&rules, &prices, &stock, &inputs, &q(1, 1)).unwrap();
        assert_eq!(second.physical[0][cow], q(24983, 10000));
        assert_eq!(second.debit_milli[cow], 2499);
        let byproduct_milli = ((&second.physical[0][sheep] + &second.physical[0][cow])
            * q(4, 5)
            * BigInt::from(1000))
        .floor()
        .to_integer();
        assert_eq!(byproduct_milli, BigInt::from(1999));
        stock[sheep] = 0;
        stock[cow] = 5000;
        stock[salt] = 125;
        let pooled = plan(&rules, &prices, &stock, &inputs, &q(2, 1)).unwrap();
        assert_eq!((pooled.batches, pooled.debit_milli[salt]), (q(2, 1), 125));
    }

    #[test]
    fn authored_butter_recipe_turns_300_gallons_into_butter_and_buttermilk() {
        let (rules, prices) = fixture();
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "butter_making")
            .unwrap();
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .unwrap();
        let mut stock = vec![0; rules.goods.len()];
        stock[cow] = 300_000;
        stock[salt] = 7_500;
        let result = plan_recipe(
            &rules,
            &prices,
            method,
            &method.recipes[0],
            &stock,
            &q(30, 1),
        )
        .unwrap();
        assert_eq!(result.inputs.batches, q(120, 1));
        assert_eq!(result.inputs.debit_milli[salt], 7500);
        assert_eq!(result.outputs["butter"], q(120, 1));
        assert_eq!(result.outputs["buttermilk"], q(240, 1));
    }

    #[test]
    fn authored_cheese_recipes_keep_cow_and_sheep_milk_separate() {
        let (rules, prices) = fixture();
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "cheese_making")
            .unwrap();
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .unwrap();
        for (recipe, (milk_id, cheese_id)) in method
            .recipes
            .iter()
            .zip([("cow_milk", "cow_cheese"), ("sheep_milk", "sheep_cheese")])
        {
            let milk = rules
                .goods
                .iter()
                .position(|good| good.id == milk_id)
                .unwrap();
            let mut stock = vec![0; rules.goods.len()];
            stock[milk] = 1000;
            stock[salt] = 32;
            let result = plan_recipe(&rules, &prices, method, recipe, &stock, &q(1, 10)).unwrap();
            assert_eq!(result.inputs.batches, q(1, 1));
            assert_eq!(result.inputs.debit_milli[salt], 32);
            assert_eq!(result.outputs[cheese_id], q(1, 1));
            assert_eq!(result.inputs.debit_milli[milk], 1000);
        }
    }

    #[test]
    fn sheep_milk_quality_gives_same_butter_as_its_cow_milk_equivalent() {
        let (rules, prices) = fixture();
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "butter_making")
            .unwrap();
        let salt = rules
            .goods
            .iter()
            .position(|good| good.id == "sea_salt")
            .unwrap();
        let make = |milk_id: &str, amount| {
            let milk = rules
                .goods
                .iter()
                .position(|good| good.id == milk_id)
                .unwrap();
            let mut stock = vec![0; rules.goods.len()];
            stock[milk] = amount;
            stock[salt] = 1000;
            plan_recipe(
                &rules,
                &prices,
                method,
                &method.recipes[0],
                &stock,
                &q(1, 1),
            )
            .unwrap()
        };
        let sheep = make("sheep_milk", 3000);
        let cow = make("cow_milk", 5100);
        assert_eq!(sheep.outputs["butter"], q(51, 25));
        assert_eq!(sheep.outputs["butter"], cow.outputs["butter"]);
        assert_ne!(sheep.outputs["buttermilk"], cow.outputs["buttermilk"]);
    }

    #[test]
    fn salt_boiling_converts_wood_peat_and_manure_by_their_heat() {
        let (rules, prices) = fixture();
        let method = rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods
            .iter()
            .find(|method| method.id == "salt_boiling")
            .unwrap();
        for (id, expected) in [
            ("hardwood", q(2000, 127)),
            ("peat", q(1400, 127)),
            ("manure", q(200, 127)),
        ] {
            let good = rules.goods.iter().position(|good| good.id == id).unwrap();
            let mut stock = vec![0; rules.goods.len()];
            stock[good] = 1000;
            let plan = plan_recipe(
                &rules,
                &prices,
                method,
                &method.recipes[0],
                &stock,
                &q(100, 1),
            )
            .unwrap();
            assert_eq!(plan.inputs.batches, expected);
            assert_eq!(plan.inputs.debit_milli[good], 1000);
            assert_eq!(plan.outputs["sea_salt"], expected);
        }
    }

    #[test]
    fn overlapping_classes_share_the_same_physical_stock() {
        let (mut rules, prices) = fixture();
        let wood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        // This generic overlap fixture deliberately supplies both classes.
        rules.goods[wood].tags.push("tools".into());
        rules.goods[wood].supplies.insert("tools".into(), 1000);
        let mut stock = vec![0; rules.goods.len()];
        stock[wood] = 1000;
        let inputs = [
            class("tools", q(1, 1), BTreeMap::new()),
            class("fuel", q(1, 1), BTreeMap::new()),
        ];
        let result = plan(&rules, &prices, &stock, &inputs, &q(1, 1)).unwrap();
        assert_eq!(result.batches, q(1, 2));
        assert_eq!(result.debit_milli[wood], 1000);
    }
}
