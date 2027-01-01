//! Normal-year level earnings, class-need selection, pooled goods settlement, and largest-remainder distribution.

use super::standing_and_decision::Signs;
use super::{
    BTreeMap, BigInt, BuildingState, CrewFactors, DataError, Earnings, Fraction, Frame,
    LevelRecord, R, RecordFigure, Rules, Span, Wanted, as_rational, method_units, missing_data,
    paid_share, paid_units, structural_upkeep,
};

/// Work-days a place gives in a year at full staffing (CK-541 §3.0, the r4 note §1.3).
const YEAR_DAYS: i64 = 365;

/// The share of a mature year a record makes over the twelve months from `month`, given the paydays it has completed: the same
/// maturity weight daily production gives each month (`paydays - 1` of 12), so a newly opened growing level earns its developing
/// yield (CK-541 §3.0, the normal-year note §1.1).
pub(super) fn development(rules: &Rules, season: &str, paydays: u8, month: u8) -> R {
    let Some(table) = rules.seasons.get(season) else {
        return R::from_integer(1.into());
    };
    let total = table.iter().map(|share| u128::from(*share)).sum::<u128>();
    if total == 0 || table.len() != 12 {
        return R::from_integer(1.into());
    }
    let mut weight = 0_u128;
    for next in 1..=12_u8 {
        let count = paydays.saturating_add(next).min(13);
        let at = usize::from((month - 1 + (next - 1)) % 12);
        weight += u128::from(count - 1) * u128::from(table[at]);
    }
    R::new(BigInt::from(weight), BigInt::from(12 * total))
}

pub(super) fn zero() -> R {
    R::from_integer(0.into())
}

pub(super) fn ratio(numerator: u64, denominator: u64) -> R {
    R::new(numerator.into(), denominator.into())
}

/// A rational rounded half away from zero to a whole number.
pub(crate) fn round_half_away(value: &R) -> BigInt {
    let twice: BigInt = value.denom() * 2;
    if value.numer().is_neg() {
        let up: BigInt = -value.numer() * 2 + value.denom();
        -(up / twice)
    } else {
        let up: BigInt = value.numer() * 2 + value.denom();
        up / twice
    }
}

fn price_of(prices: &[u64], good: usize) -> R {
    R::from_integer(prices[good].into())
}

fn good_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .ok_or_else(|| missing_data(format!("goods.{id}"), "missing good"))
}

#[cfg(test)]
/// The opening price of one class unit at the cheapest member, and that member's class units per physical unit.
pub(super) fn class_price(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
) -> Result<Option<(usize, R, R)>, DataError> {
    let ranking = crate::fuel::class_ranking(rules, prices, class, quality, false)?;
    Ok(ranking.first().map(|&index| {
        let good = &rules.goods[index];
        let effective = R::new(
            (good.category_supplied(class, 1)
                * u128::from(quality.get(&good.id).copied().unwrap_or(1000)))
            .into(),
            1_000_000.into(),
        );
        (index, price_of(prices, index) / &effective, effective)
    }))
}

/// A class need of one level: what it needs of a class in class units, by its own method's quality map (CK-541 §3.0).
#[derive(Clone)]
pub(super) struct ClassNeed {
    pub(super) class: String,
    pub(super) units: R,
    pub(super) quality: BTreeMap<String, u64>,
    /// The goods made of each physical unit drawn, as the level's recipe makes them (buttermilk).
    pub(super) byproducts: Vec<(usize, R)>,
}

/// The kind (0 milk, 1 shear, 2 butcher) and the species animal a head recipe works.
fn head_kind(recipe: &crate::Recipe) -> Option<(u8, &str)> {
    match &recipe.input {
        crate::RecipeInput::Milk(id) => Some((0, id.as_str())),
        crate::RecipeInput::Shear(id) => Some((1, id.as_str())),
        crate::RecipeInput::Butcher(id) => Some((2, id.as_str())),
        _ => None,
    }
}

/// The members of a class with their effective class units a physical unit supplies by one method's quality map.
fn class_members(rules: &Rules, class: &str, quality: &BTreeMap<String, u64>) -> Vec<(usize, R)> {
    rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(index, good)| {
            let supplied = good.category_supplied(class, 1);
            let quality = u128::from(quality.get(&good.id).copied().unwrap_or(1000));
            (supplied > 0 && quality > 0).then(|| {
                (
                    index,
                    R::new(BigInt::from(supplied * quality), BigInt::from(1_000_000)),
                )
            })
        })
        .collect()
}

/// What a building's work on spare fuel may burn of each home fuel, in units (CK-809).
pub(super) fn spare_units(building: &BuildingState) -> BTreeMap<usize, R> {
    let held = building.recipe_state.spare_fuel.iter().flatten();
    held.filter(|(_, held)| held.left > 0)
        .filter_map(|(&good, held)| Some((usize::try_from(good).ok()?, ratio(held.left, 1000))))
        .collect()
}

/// What a building's spare soap boiling may take of tallow, in units (CK-820).
fn spare_tallow_units(building: &BuildingState) -> Option<(usize, R)> {
    let held = building.recipe_state.spare_tallow?;
    let good = usize::try_from(held.good).ok()?;
    Some((good, ratio(held.left, 1000)))
}

/// The spare fuels with their heat by unit, the cheapest by heat first, as the day's work ranks them.
fn spare_members(
    rules: &Rules,
    prices: &[u64],
    spare: &BTreeMap<usize, R>,
    quality: &BTreeMap<String, u64>,
) -> Vec<(usize, R)> {
    let mut members = class_members(rules, "fuel", quality);
    members.retain(|(good, _)| {
        spare.contains_key(good) && crate::fuel::is_home_fuel(&rules.goods[*good])
    });
    members.sort_by(|a, b| {
        let (left, right) = (price_of(prices, a.0) * &b.1, price_of(prices, b.0) * &a.1);
        left.cmp(&right).then(a.0.cmp(&b.0))
    });
    members
}

/// Take from the spare fuel what the building's other work uses in the year beyond what it makes and what it claims already.
pub(super) fn less_other_use(
    building: &BuildingState,
    made: &[BTreeMap<usize, R>],
    used: &[BTreeMap<usize, R>],
    spare: &mut BTreeMap<usize, R>,
) {
    let sum = |flows: &[BTreeMap<usize, R>], good: usize| {
        let amounts = flows.iter().filter_map(|flow| flow.get(&good));
        amounts.fold(zero(), |sum, amount| sum + amount)
    };
    let held = building.recipe_state.spare_fuel.as_ref();
    for (&good, left) in spare {
        let key = u32::try_from(good).ok();
        let claimed = key
            .and_then(|key| held?.get(&key))
            .map_or(0, |held| held.claimed);
        let beyond = sum(used, good) - sum(made, good) - ratio(claimed, 1000);
        if beyond.is_pos() {
            *left = (&*left - beyond).max(zero());
        }
    }
}

struct BoilerTallow {
    left: Option<(usize, R)>,
    opening_used: Vec<R>,
}

/// The level figures of one state of a building (CK-541 §3.0).
///
/// # Errors
/// Returns a data error for an inconsistent building, rules or prices.
#[expect(
    clippy::too_many_lines,
    reason = "One yearly figure values crops, herds, pooled recipes, wages and gear together."
)]
pub(crate) fn earnings(
    frame: &Frame<'_>,
    building: &BuildingState,
    heads: &[u64],
) -> Result<Earnings, DataError> {
    let rules = frame.rules;
    let prices = frame.prices;
    let def = crate::staffed_production::definition(rules, building)?;
    crate::to_order::refuse_real(def, &building.level_records);
    let working = building
        .level_records
        .iter()
        // Work to order has no figure, not even one of nothing (CK-877).
        .filter(|record| !record.paused && crate::to_order::judges(def, record))
        .collect::<Vec<_>>();
    let goods = rules.goods.len();
    let mut made = vec![BTreeMap::<usize, R>::new(); working.len()];
    // The part of what each level makes that it cuts from carcasses.
    let mut cut = made.clone();
    let mut own_used = vec![BTreeMap::<usize, R>::new(); working.len()];
    let crew = CrewFactors::of(rules, &frame.place.pops, building, def)?;

    // Crops, gathering and fixed by-products: the year's output at full staffing.
    for (at, record) in working.iter().enumerate() {
        let method = &def.methods[record.method as usize];
        if method.annual_output.is_empty() && method.byproducts.is_empty() {
            continue;
        }
        let units = method_units(
            rules,
            def,
            method,
            record.ground.as_deref(),
            frame.quality,
            &frame.place.waters,
            Span::Year,
        )?;
        // The goods made of the weight of the grain (straw) follow the grain as scaled by staffing and development, as the accepted
        // output does, so the physical ratio of grain to straw holds in a developing year too.
        let weight_goods = method
            .weight_byproducts
            .iter()
            .map(|item| item.good.as_str())
            .collect::<Vec<_>>();
        let mut scaled = vec![Fraction::integer(0); rules.goods.len()];
        for (good, amount) in units.iter().enumerate() {
            if amount.numerator == crate::switching::Big::default()
                || weight_goods.contains(&rules.goods[good].id.as_str())
            {
                continue;
            }
            let mut amount = as_rational(amount)
                * as_rational(&crew.good_factor(method, &rules.goods[good].id, record))
                * development(
                    rules,
                    crate::production_season(method, &rules.goods[good].id),
                    record.paydays,
                    frame.month,
                );
            if record.ore_factor_pm != 1000 {
                amount *= ratio(u64::from(record.ore_factor_pm), 1000);
            }
            scaled[good] = Fraction::from_nonnegative_rational(&amount)
                .unwrap_or_else(|| Fraction::integer(0));
        }
        crate::forecast::monthly_forecasts::add_weight_byproducts(rules, method, &mut scaled)?;
        for (good, amount) in scaled.iter().enumerate() {
            if amount.numerator != crate::switching::Big::default() {
                *made[at].entry(good).or_insert_with(zero) += as_rational(amount);
            }
        }
    }

    // Herds: the heads held (and bought) up to the room, and their natural increase by grazing room (§3.0).
    let maximums = crate::herd_maximums(rules, building)?;
    let mut herd_heads = vec![0_u64; rules.herd_species.len()];
    // The natural increase of each species alone: the quota butchering may take. Fixed by-products and raw output of the animal good
    // are made goods like any other and stay in the per-good valuation.
    let mut natural = vec![zero(); rules.herd_species.len()];
    for (species, item) in rules.herd_species.iter().enumerate() {
        let held = heads.get(species).copied().unwrap_or(0);
        herd_heads[species] = maximums
            .get(species)
            .copied()
            .flatten()
            .map_or(held, |maximum| held.min(maximum));
        let Ok(animal) = good_index(rules, &item.animal) else {
            continue;
        };
        let herding = working
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                def.methods[record.method as usize].herding.as_deref() == Some(item.animal.as_str())
            })
            .collect::<Vec<_>>();
        if herding.is_empty() {
            continue;
        }
        let room = |record: &LevelRecord| {
            let grazing = record
                .ground
                .as_ref()
                .and_then(|ground| rules.grazing.get(ground))
                .and_then(|values| values.get(&item.animal))
                .copied()
                .unwrap_or(0);
            let maximum = def
                .herds
                .get(&item.animal)
                .map_or(0, |capacity| capacity.maximum);
            u128::from(maximum) * u128::from(grazing)
        };
        let total = herding.iter().map(|(_, record)| room(record)).sum::<u128>();
        let condition = building.recipe_state.conditions.points(species);
        let net = crate::herd_condition::net_births(item, condition);
        let year = R::new(
            (i128::from(herd_heads[species]) * net).into(),
            1_000_000.into(),
        );
        for (at, record) in &herding {
            let share = if total == 0 {
                ratio(1, herding.len() as u64)
            } else {
                R::new(
                    room(record)
                        .to_string()
                        .parse::<BigInt>()
                        .unwrap_or_default(),
                    total.to_string().parse::<BigInt>().unwrap_or_default(),
                )
            };
            let part = &year * share;
            if part.is_neg() {
                // A natural decline is a physical direct use of the head good, settled once with every other flow of it.
                *own_used[*at].entry(animal).or_insert_with(zero) += -part;
            } else {
                natural[species] += &part;
                *made[*at].entry(animal).or_insert_with(zero) += part;
            }
        }
    }

    // Every working level runs at its full work (§3.0): the work budget is its places times 365 days, and nothing is ordered across
    // methods. Each step below reads only the step before it.
    let mut class_needs = vec![Vec::<ClassNeed>::new(); working.len()];
    let places_of = |record: &LevelRecord| {
        let method = &def.methods[record.method as usize];
        method
            .jobs
            .iter()
            .filter(|job| method.producer.as_ref().is_none_or(|id| *id == job.id))
            .map(|job| record.places_of(job.places))
            .sum::<u64>()
    };
    let budgets = working
        .iter()
        .map(|record| R::from_integer(BigInt::from(places_of(record)) * BigInt::from(YEAR_DAYS)))
        .collect::<Vec<_>>();
    let species_of = |id: &str| rules.herd_species.iter().position(|item| item.animal == id);
    // The recipes of a method, split into head recipes (milk, shear, butcher) and goods recipes.
    let is_head = |recipe: &crate::Recipe| {
        matches!(
            recipe.input,
            crate::RecipeInput::Butcher(_)
                | crate::RecipeInput::Milk(_)
                | crate::RecipeInput::Shear(_)
        )
    };

    // Heads are never bought: the standing heads are shared by places among the milking levels and among the shearing levels, and
    // the natural increase among the butchering levels.
    let mut head_share = vec![BTreeMap::<(u8, usize), R>::new(); working.len()];
    for kind in 0..3_u8 {
        for (species, item) in rules.herd_species.iter().enumerate() {
            let users = working
                .iter()
                .enumerate()
                .filter(|(_, record)| {
                    def.methods[record.method as usize]
                        .recipes
                        .iter()
                        .any(|recipe| head_kind(recipe) == Some((kind, item.animal.as_str())))
                })
                .map(|(at, record)| (at, places_of(record)))
                .collect::<Vec<_>>();
            if users.is_empty() {
                continue;
            }
            let total = if kind == 2 {
                natural[species].clone()
            } else {
                R::from_integer(herd_heads[species].into())
            };
            let places = users.iter().map(|(_, places)| *places).sum::<u64>();
            for (at, mine) in &users {
                let share = if places == 0 {
                    ratio(1, users.len() as u64)
                } else {
                    ratio(*mine, places)
                };
                head_share[*at].insert((kind, species), &total * share);
            }
        }
    }

    // Step 1, head recipes: the level works every head of its share whose work fits the budget; if the heads need more work than
    // the budget, each species gets the budget in proportion to the work its heads need.
    let mut remainder = budgets.clone();
    for (at, record) in working.iter().enumerate() {
        let method = &def.methods[record.method as usize];
        let mut needs = Vec::new();
        for (index, recipe) in method.recipes.iter().enumerate() {
            let Some((kind, id)) = head_kind(recipe) else {
                continue;
            };
            let Some(species) = species_of(id) else {
                continue;
            };
            let heads = head_share[at]
                .get(&(kind, species))
                .cloned()
                .unwrap_or_else(zero);
            let per_work = ratio(recipe.work_milli, 1000);
            let months = match kind {
                0 => {
                    let season = recipe.season.as_deref().unwrap_or("");
                    rules.seasons.get(season).map_or(12, |table| {
                        table.iter().filter(|share| **share > 0).count().max(1)
                    })
                }
                1 if rules.herd_species[species].shearing_months.is_empty() => continue,
                _ => 1,
            };
            let need =
                &heads * &per_work * R::from_integer(i64::try_from(months).unwrap_or(12).into());
            needs.push((index, kind, species, heads, need));
        }
        let wanted = needs.iter().fold(zero(), |sum, item| sum + &item.4);
        if !wanted.is_pos() {
            continue;
        }
        let scale = if wanted > budgets[at] {
            &budgets[at] / &wanted
        } else {
            R::from_integer(1.into())
        };
        for (index, kind, species, heads, need) in needs {
            let recipe = &method.recipes[index];
            let done = heads * &scale;
            remainder[at] -= need * &scale;
            for (id, amount) in &recipe.outputs_milli {
                let good = good_index(rules, id)?;
                let amount = &done * ratio(*amount, 1000);
                if kind == 2 {
                    *cut[at].entry(good).or_insert_with(zero) += &amount;
                }
                *made[at].entry(good).or_insert_with(zero) += amount;
            }
            if kind == 2 {
                let animal = good_index(rules, &rules.herd_species[species].animal)?;
                *own_used[at].entry(animal).or_insert_with(zero) += done;
            }
        }
    }

    // Steps 2 and 3, goods recipes share only what step 1 leaves. A level with one goods recipe spends its remainder on it; a
    // level with alternatives (cheese: cow or sheep milk) first spends it on the batches its home-made main inputs support.
    let goods_recipes = |record: &LevelRecord| {
        def.methods[record.method as usize]
            .recipes
            .iter()
            .enumerate()
            .filter(|(_, recipe)| !is_head(recipe))
            .map(|(index, _)| index)
            .collect::<Vec<_>>()
    };
    // The fuel and soap tallow that work on spare fuel may take in the whole year (CK-809, CK-820).
    let mut free_fuel = spare_units(building);
    let mut boiler_tallow = BoilerTallow {
        left: spare_tallow_units(building),
        opening_used: vec![zero(); working.len()],
    };
    // The salters share the building's room in record order (CK-835).
    let salting = std::cell::RefCell::new(crate::salting::Forecast::within(frame.salting.cloned()));
    let batches_of = |at: usize,
                      index: usize,
                      batches: &R,
                      made: &mut Vec<BTreeMap<usize, R>>,
                      own_used: &mut Vec<BTreeMap<usize, R>>,
                      class_needs: &mut Vec<Vec<ClassNeed>>,
                      free_fuel: &mut BTreeMap<usize, R>,
                      boiler_tallow: &mut BoilerTallow|
     -> Result<R, DataError> {
        if !batches.is_pos() {
            return Ok(zero());
        }
        let method = &def.methods[working[at].method as usize];
        let recipe = &method.recipes[index];
        let requirements = crate::recipe_batch::requirements(rules, method, recipe)?;
        let mut batches = batches.clone();
        let salts = crate::salting::salts(method);
        if let Some(most) = salting.borrow().batches_left(recipe).filter(|_| salts) {
            batches = batches.min(most);
        }
        for requirement in &requirements {
            if crate::fuel::only_spare_fuel(method, &requirement.input)
                && requirement.per_batch.is_pos()
            {
                let heat = spare_members(rules, prices, free_fuel, &method.input_quality_pm)
                    .into_iter()
                    .filter(|(good, _)| {
                        crate::fuel::after_homes::fuel_margin_allows(
                            rules, prices, method, recipe, *good,
                        )
                    })
                    .fold(zero(), |sum, (good, effective)| {
                        sum + &free_fuel[&good] * effective
                    });
                batches = batches.min(heat / &requirement.per_batch);
            } else if crate::fuel::is_zero_procurement_input(rules, method, &requirement.input)
                && requirement.per_batch.is_pos()
            {
                let available = match (&requirement.input, boiler_tallow.left.as_ref()) {
                    (crate::supply::Input::Good(good), Some((tallow_good, left)))
                        if good == tallow_good =>
                    {
                        left.clone()
                    }
                    _ => zero(),
                };
                batches = batches.min(available / &requirement.per_batch);
            }
        }
        if !batches.is_pos() {
            return Ok(zero());
        }
        let settled = batches.clone();
        let batches = &settled;
        if salts {
            salting.borrow_mut().make(recipe, batches);
        }
        for (id, amount) in &recipe.outputs_milli {
            let good = good_index(rules, id)?;
            *made[at].entry(good).or_insert_with(zero) += batches * ratio(*amount, 1000);
        }
        for requirement in requirements {
            let amount = batches * &requirement.per_batch;
            let only_spare = crate::fuel::only_spare_fuel(method, &requirement.input);
            match requirement.input {
                crate::supply::Input::Good(good) => {
                    if method.fuel_after_homes
                        && let Some((tallow_good, left)) = boiler_tallow.left.as_mut()
                        && good == *tallow_good
                    {
                        *left = (&*left - &amount).max(zero());
                        // Soap draws from opening tallow, kept separate so it never offsets newly boiled tallow.
                        boiler_tallow.opening_used[at] += amount;
                    } else {
                        *own_used[at].entry(good).or_insert_with(zero) += amount;
                    }
                }
                crate::supply::Input::Class { id, quality } => {
                    let byproducts = recipe
                        .physical_byproducts
                        .iter()
                        .filter(|item| item.input_class == id)
                        .map(|item| {
                            Ok((
                                good_index(rules, &item.output_good)?,
                                ratio(item.quantity.numerator, item.quantity.denominator),
                            ))
                        })
                        .collect::<Result<Vec<_>, DataError>>()?;
                    if only_spare {
                        // It burns and pays for what is spare and profitable, never what the building will make.
                        let mut heat = amount;
                        for (good, effective) in spare_members(rules, prices, free_fuel, &quality) {
                            if !crate::fuel::after_homes::fuel_margin_allows(
                                rules, prices, method, recipe, good,
                            ) {
                                continue;
                            }
                            let left = free_fuel.get_mut(&good).expect("a member is spare");
                            let burnt = (&heat / &effective).min(left.clone());
                            heat -= &burnt * &effective;
                            *left -= &burnt;
                            for (output, per_unit) in &byproducts {
                                *made[at].entry(*output).or_insert_with(zero) += &burnt * per_unit;
                            }
                            *own_used[at].entry(good).or_insert_with(zero) += burnt;
                        }
                        continue;
                    }
                    class_needs[at].push(ClassNeed {
                        class: id,
                        units: amount,
                        quality,
                        byproducts,
                    });
                }
                crate::supply::Input::BuildingClass(_) => {}
            }
        }
        Ok(settled)
    };
    for (at, record) in working.iter().enumerate() {
        let goods_of = goods_recipes(record);
        let method = &def.methods[record.method as usize];
        if goods_of.len() != 1 {
            continue;
        }
        let recipe = &method.recipes[goods_of[0]];
        if method.fuel_after_homes || recipe.work_milli == 0 || !remainder[at].is_pos() {
            continue;
        }
        let batches = &remainder[at] / ratio(recipe.work_milli, 1000);
        batches_of(
            at,
            goods_of[0],
            &batches,
            &mut made,
            &mut own_used,
            &mut class_needs,
            &mut free_fuel,
            &mut boiler_tallow,
        )?;
    }
    // The home quantity of a main input is what the levels that are not alternative goods recipes make of it.
    let mut home = vec![zero(); goods];
    for flow in &made {
        for (good, amount) in flow {
            home[*good] += amount;
        }
    }
    for (at, record) in working.iter().enumerate() {
        let goods_of = goods_recipes(record);
        let method = &def.methods[record.method as usize];
        if method.fuel_after_homes || goods_of.len() < 2 || !remainder[at].is_pos() {
            continue;
        }
        let siblings = working
            .iter()
            .filter(|other| other.method == record.method)
            .map(|other| places_of(other))
            .sum::<u64>();
        let share = if siblings == 0 {
            R::from_integer(1.into())
        } else {
            ratio(places_of(record), siblings)
        };
        let mut supported = Vec::new();
        for &index in &goods_of {
            let recipe = &method.recipes[index];
            if recipe.work_milli == 0 {
                continue;
            }
            let requirements = crate::recipe_batch::requirements(rules, method, recipe)?;
            let batches = match &requirements[0].input {
                crate::supply::Input::Good(good) => {
                    &home[*good] * &share / &requirements[0].per_batch
                }
                _ => zero(),
            };
            supported.push((index, batches, ratio(recipe.work_milli, 1000)));
        }
        let need = supported
            .iter()
            .fold(zero(), |sum, (_, batches, work)| sum + batches * work);
        let scale = if need > remainder[at] {
            &remainder[at] / &need
        } else {
            R::from_integer(1.into())
        };
        let mut left = remainder[at].clone();
        for (index, batches, work) in &supported {
            let batches = batches * &scale;
            left -= &batches * work;
            batches_of(
                at,
                *index,
                &batches,
                &mut made,
                &mut own_used,
                &mut class_needs,
                &mut free_fuel,
                &mut boiler_tallow,
            )?;
        }
        // What work is still left goes to the first goods recipe in data order, which buys its main input.
        if left.is_pos() {
            let first = goods_of[0];
            let work = ratio(method.recipes[first].work_milli, 1000);
            if work.is_pos() {
                let batches = &left / &work;
                batches_of(
                    at,
                    first,
                    &batches,
                    &mut made,
                    &mut own_used,
                    &mut class_needs,
                    &mut free_fuel,
                    &mut boiler_tallow,
                )?;
            }
        }
    }

    // Work on spare fuel comes last: what the other work burns beyond its claim is not spare.
    if !free_fuel.is_empty() || boiler_tallow.left.is_some() {
        let (mut makes, mut uses) = (made.clone(), own_used.clone());
        pick_class_needs(rules, prices, &class_needs, &mut makes, &mut uses);
        less_other_use(building, &makes, &uses, &mut free_fuel);
        if let (Some(spare_tallow), Some((_, left))) = (
            building.recipe_state.spare_tallow,
            boiler_tallow.left.as_mut(),
        ) {
            let sum = |flows: &[BTreeMap<usize, R>], good: usize| {
                flows
                    .iter()
                    .filter_map(|flow| flow.get(&good))
                    .fold(zero(), |acc, amount| acc + amount)
            };
            let good = usize::try_from(spare_tallow.good).unwrap_or(usize::MAX);
            if good < rules.goods.len() {
                let beyond =
                    sum(&uses, good) - sum(&makes, good) - ratio(spare_tallow.claimed, 1000);
                if beyond.is_pos() {
                    *left = (&*left - beyond).max(zero());
                }
            }
        }
    }
    for (at, record) in working.iter().enumerate() {
        let method = &def.methods[record.method as usize];
        let goods_of = goods_recipes(record);
        if !method.fuel_after_homes || goods_of.is_empty() || !remainder[at].is_pos() {
            continue;
        }
        let mut order = crate::daily_recipe::recipe_order(rules, prices, method)?;
        order.retain(|index| goods_of.contains(index));
        let mut left = remainder[at].clone();
        for recipe_index in order {
            if !left.is_pos() {
                break;
            }
            let work = ratio(method.recipes[recipe_index].work_milli, 1000);
            if !work.is_pos() {
                continue;
            }
            let max_batches = &left / &work;
            let settled = batches_of(
                at,
                recipe_index,
                &max_batches,
                &mut made,
                &mut own_used,
                &mut class_needs,
                &mut free_fuel,
                &mut boiler_tallow,
            )?;
            left -= settled * work;
        }
    }

    // Containers, gear and tools are class needs of the level too; the worker tools and the gear follow the places staffed
    // (CK-519: per staffed day), shared among the records that offer each job by their places.
    let mut offered = BTreeMap::<String, u64>::new();
    for record in &working {
        for job in &def.methods[record.method as usize].jobs {
            *offered.entry(job.id.clone()).or_default() += record.places_of(job.places);
        }
    }
    let filled = |id: &str| {
        building
            .employment
            .iter()
            .map(|entry| entry.jobs.get(id).copied().unwrap_or(0))
            .sum::<u64>()
    };
    let mut wages = vec![zero(); working.len()];
    for (at, record) in working.iter().enumerate() {
        let method = &def.methods[record.method as usize];
        let mut workers = 0_u64;
        let mut staffed = zero();
        for job in &method.jobs {
            let places = record.places_of(job.places);
            workers += places;
            let all = offered.get(&job.id).copied().unwrap_or(0);
            if all > 0 {
                staffed += ratio(filled(&job.id).min(all) * places, all);
            }
            let offer = building.wage_offers.get(&job.id).copied().unwrap_or(0);
            let paid = as_rational(&paid_share(&frame.place.pops, building, job, frame.owners));
            wages[at] += R::from_integer(BigInt::from(places) * BigInt::from(offer) * 12) * paid;
        }
        if workers > 0 {
            for class in ["tools", "cordage"] {
                let gear = method.gear_annual_milli.get(class).copied().unwrap_or(0);
                let tools = if class == "tools" {
                    &staffed
                        * ratio(
                            method.worker_tools_milli * u64::from(record.ore_factor_pm),
                            1000,
                        )
                } else {
                    zero()
                };
                // CK-519 §4.2 rates gear and worker tools per staffed day: both follow the staffed share of the crew.
                let crew = &staffed / R::from_integer(workers.into());
                let need =
                    (R::from_integer(gear.into()) * crew + tools) / R::from_integer(1000.into());
                if need.is_pos() {
                    class_needs[at].push(ClassNeed {
                        class: class.to_owned(),
                        units: need,
                        quality: method.input_quality_pm.clone(),
                        byproducts: Vec::new(),
                    });
                }
            }
        }
        let mut containers = zero();
        for (id, coefficient) in &method.containers_per_output {
            let good = good_index(rules, id)?;
            if let Some(amount) = made[at].get(&good) {
                containers += amount * ratio(coefficient.numerator, coefficient.denominator);
            }
        }
        if containers.is_pos() {
            class_needs[at].push(ClassNeed {
                class: "container".to_owned(),
                units: containers,
                quality: method.input_quality_pm.clone(),
                byproducts: Vec::new(),
            });
        }
    }

    pick_class_needs(rules, prices, &class_needs, &mut made, &mut own_used);
    let numbers = working
        .iter()
        .map(|record| record.number)
        .collect::<Vec<_>>();
    let (credit, mut debit) =
        settle_values(rules, prices, frame.want, &made, &cut, &own_used, &numbers);
    if let Some((tallow_good, _)) = boiler_tallow.left {
        let weights = boiler_tallow
            .opening_used
            .iter()
            .enumerate()
            .filter(|(_, amount)| amount.is_pos())
            .map(|(at, amount)| (at, amount.clone()))
            .collect::<Vec<_>>();
        let total_opening = weights.iter().fold(zero(), |sum, (_, amount)| sum + amount);
        if total_opening.is_pos() {
            let direct = round_half_away(&(&total_opening * price_of(prices, tallow_good)));
            for (at, part) in largest_remainder(&direct, &weights, &numbers) {
                debit[at] += part;
            }
            for (at, amount) in weights {
                *own_used[at].entry(tallow_good).or_insert_with(zero) += amount;
            }
        }
    }

    let mut figures = Vec::with_capacity(working.len());
    let mut total = BigInt::from(0);
    for (at, record) in working.iter().enumerate() {
        let size = def.methods[record.method as usize].size_units;
        let earnings = &credit[at] - &debit[at] - round_half_away(&wages[at]);
        total += &earnings;
        figures.push(RecordFigure {
            number: record.number,
            size,
            earnings,
            made: made[at].clone(),
            used: own_used[at].clone(),
        });
    }
    let upkeep = structural_upkeep(rules, def, building, prices)?;
    total -= &upkeep;
    Ok(Earnings {
        figures,
        upkeep,
        total,
    })
}

/// Class needs become direct needs, one member per user (CK-541 §3.0). Every user reads the same pre-pick surplus (made less the
/// direct uses), so the picks do not depend on the order the users are taken in. Each picks the member cheapest per class unit among
/// those the building makes in surplus, or if none the cheapest overall (ties in data order), converts by its own quality map and
/// makes the by-products of its own physical draw.
pub(super) fn pick_class_needs(
    rules: &Rules,
    prices: &[u64],
    class_needs: &[Vec<ClassNeed>],
    made: &mut [BTreeMap<usize, R>],
    own_used: &mut [BTreeMap<usize, R>],
) {
    let mut surplus = vec![zero(); rules.goods.len()];
    for flow in made.iter() {
        for (good, amount) in flow {
            surplus[*good] += amount;
        }
    }
    for flow in own_used.iter() {
        for (good, amount) in flow {
            surplus[*good] -= amount;
        }
    }
    for (at, needs) in class_needs.iter().enumerate() {
        for need in needs {
            let members = class_members(rules, &need.class, &need.quality);
            let cheaper = |a: &(usize, R), b: &(usize, R)| {
                // price per class unit: price / effective, compared across.
                let left = price_of(prices, a.0) * &b.1;
                let right = price_of(prices, b.0) * &a.1;
                left.cmp(&right).then(a.0.cmp(&b.0))
            };
            let pick = members
                .iter()
                .filter(|(good, _)| surplus[*good].is_pos())
                .min_by(|a, b| cheaper(a, b))
                .or_else(|| members.iter().min_by(|a, b| cheaper(a, b)));
            let Some((good, effective)) = pick else {
                continue;
            };
            let physical = &need.units / effective;
            *own_used[at].entry(*good).or_insert_with(zero) += &physical;
            for (output, per_unit) in &need.byproducts {
                *made[at].entry(*output).or_insert_with(zero) += &physical * per_unit;
            }
        }
    }
}

/// The makers' and the users' whole-number shares of each record (CK-541 §3.0): per good, the internal transfer, the sale and the
/// purchase are each rounded once. The sale is one want-capped call over the whole surplus vector, with one shared heat balance.
/// What of the surplus is `cut` from carcasses is worth its price whether wanted or not. A cutter is credited for all that he
/// cuts, and the other makers share what is left of the credited units (CK-783).
pub(super) fn settle_values(
    rules: &Rules,
    prices: &[u64],
    want: &Wanted,
    made: &[BTreeMap<usize, R>],
    cut: &[BTreeMap<usize, R>],
    own_used: &[BTreeMap<usize, R>],
    numbers: &[u32],
) -> (Vec<BigInt>, Vec<BigInt>) {
    let goods = rules.goods.len();
    let records = made.len();
    let mut credit = vec![BigInt::from(0); records];
    let mut debit = vec![BigInt::from(0); records];
    let total = |flows: &[BTreeMap<usize, R>], good: usize| {
        flows
            .iter()
            .filter_map(|flow| flow.get(&good))
            .fold(zero(), |sum, item| sum + item)
    };
    let exact = |value: &R| Fraction::from_nonnegative_rational(value).unwrap_or_default();
    let mut cut_left = vec![Fraction::integer(0); goods];
    let mut left = vec![Fraction::integer(0); goods];
    let mut internal = vec![zero(); goods];
    for good in 0..goods {
        let (made_g, used_g) = (total(made, good), total(own_used, good));
        internal[good] = made_g.clone().min(used_g);
        let sold = made_g - &internal[good];
        if sold.is_pos() {
            left[good] = exact(&sold);
        }
        // What the building uses itself comes off the cutting first.
        let cut_sold = total(cut, good) - &internal[good];
        if cut_sold.is_pos() {
            cut_left[good] = exact(&cut_sold);
        }
    }
    let paid = paid_units(rules, &left, &cut_left, want);
    for good in 0..goods {
        let (made_g, used_g) = (total(made, good), total(own_used, good));
        if made_g.is_nil() && used_g.is_nil() {
            continue;
        }
        let spent = round_half_away(&(&internal[good] * price_of(prices, good)));
        let sold = as_rational(&paid[good]);
        let sale = round_half_away(&(&sold * price_of(prices, good)));
        let bought = round_half_away(&((&used_g - &internal[good]) * price_of(prices, good)));
        let weights = |flows: &[BTreeMap<usize, R>]| {
            (0..records)
                .filter_map(|at| {
                    flows[at]
                        .get(&good)
                        .filter(|amount| amount.is_pos())
                        .map(|amount| (at, amount.clone()))
                })
                .collect::<Vec<_>>()
        };
        let mut makers = weights(made);
        let cut_g = total(cut, good);
        let others = &made_g - &cut_g;
        if cut_g.is_pos() && others.is_pos() {
            let share = (&internal[good] + &sold - &cut_g) / others;
            for (at, weight) in &mut makers {
                let own = cut[*at].get(&good).cloned().unwrap_or_else(zero);
                *weight = (&*weight - &own) * &share + own;
            }
        }
        for (at, part) in largest_remainder(&(&spent + &sale), &makers, numbers) {
            credit[at] += part;
        }
        for (at, part) in largest_remainder(&(&spent + &bought), &weights(own_used), numbers) {
            debit[at] += part;
        }
    }
    (credit, debit)
}

/// Split a whole total among weights by the largest remainder, ties to the lower position.
/// Split a whole total among weights by the largest remainder, ties to the lower stable record number (`numbers[at]`), never the
/// position in the working vector.
pub(super) fn largest_remainder(
    total: &BigInt,
    weights: &[(usize, R)],
    numbers: &[u32],
) -> Vec<(usize, BigInt)> {
    let sum = weights.iter().fold(zero(), |sum, (_, weight)| sum + weight);
    if weights.is_empty() || !sum.is_pos() {
        return Vec::new();
    }
    let mut parts = weights
        .iter()
        .map(|(at, weight)| {
            let exact = R::from_integer(total.clone()) * weight / &sum;
            let floor = exact.floor().to_integer();
            let remainder = exact - R::from_integer(floor.clone());
            (*at, floor, remainder)
        })
        .collect::<Vec<_>>();
    let assigned = parts
        .iter()
        .fold(BigInt::from(0), |sum, (_, floor, _)| sum + floor);
    let mut leftover = i64::try_from(total - assigned).unwrap_or(0);
    let mut by_remainder = (0..parts.len()).collect::<Vec<_>>();
    by_remainder.sort_by(|a, b| {
        parts[*b]
            .2
            .cmp(&parts[*a].2)
            .then(numbers[parts[*a].0].cmp(&numbers[parts[*b].0]))
    });
    for index in by_remainder {
        if leftover <= 0 {
            break;
        }
        parts[index].1 += 1;
        leftover -= 1;
    }
    parts.into_iter().map(|(at, part, _)| (at, part)).collect()
}
