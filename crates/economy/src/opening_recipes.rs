//! The opening's shared-processor food projection, at full staffing or with the hands that the start counts (CK-815).

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{
    BuildingType, DataError, LevelRecord, RecipeInput, Rules, missing_data,
    opening_hands::{self, LevelHands},
    recipe,
};

fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

/// Project a 70%-of-room herd through one year's milk and growth processing.
#[cfg(test)]
pub(crate) fn project(
    rules: &Rules,
    definition: &BuildingType,
    records: &[LevelRecord],
    culture: &str,
    start_year: u16,
    start_month: u8,
) -> Result<Vec<ExactRatio>, DataError> {
    let start = (start_year, start_month);
    project_herds(rules, definition, (records, None), None, culture, start)
}

/// As `project`, with the `given` herds, the heads of each kind of animal, in place of 70% of their room, and with the hands that each
/// of the levels has: a herd without its herders gives less, and milkers and butchers work the days they have.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
///
/// # Panics
/// Panics for an input that the rules do not allow.
#[expect(
    clippy::too_many_lines,
    reason = "The projection follows each opening month in settlement order"
)]
pub fn project_herds(
    rules: &Rules,
    definition: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    given: Option<&[u64]>,
    culture: &str,
    (start_year, start_month): (u16, u8),
) -> Result<Vec<ExactRatio>, DataError> {
    let mut heads = vec![zero(); rules.herd_species.len()];
    let mut room = heads.clone();
    let mut producers = vec![0_u64; definition.methods.len()];
    for (number, record) in records.iter().enumerate() {
        let index = record.method as usize;
        let method = definition
            .methods
            .get(index)
            .ok_or_else(|| missing_data("opening.recipes".into(), "unknown method"))?;
        let full;
        let level = if let Some(hands) = hands {
            hands
                .get(number)
                .ok_or_else(|| missing_data("opening.recipes".into(), "a level has no hands"))?
        } else {
            full = opening_hands::crew(&mut None, method, Some(record));
            &full
        };
        producers[index] += level.producing(method).0;
        let Some(name) = &method.herding else {
            continue;
        };
        let species = rules
            .herd_species
            .iter()
            .position(|species| species.animal == *name)
            .ok_or_else(|| missing_data("opening.recipes".into(), "unknown species"))?;
        let capacity = definition
            .herds
            .get(name)
            .ok_or_else(|| missing_data("opening.recipes".into(), "species not kept"))?
            .maximum;
        let grazing = record
            .ground
            .as_ref()
            .and_then(|ground| rules.grazing.get(ground))
            .and_then(|values| values.get(name))
            .copied()
            .unwrap_or(0);
        let grazed = ExactRatio::new(
            BigInt::from(capacity) * BigInt::from(grazing) * 7,
            10_000.into(),
        );
        heads[species] += &grazed * opening_hands::share(level.working(method));
        room[species] += grazed;
    }
    if let Some(given) = given {
        for ((heads, room), given) in heads.iter_mut().zip(room).zip(given) {
            // The herders have the part of the given herd that they have of its room.
            *heads = if room == zero() {
                room
            } else if *heads == room {
                ExactRatio::from(*given)
            } else {
                ExactRatio::from(*given) * &*heads / room
            };
        }
    }
    let mut growth = vec![zero(); heads.len()];
    for (index, species) in rules.herd_species.iter().enumerate() {
        let net = i128::from(species.births_pm_year) - i128::from(species.deaths_pm_year);
        if net > 0 {
            growth[index] = &heads[index] * ExactRatio::from_signed(net, 12_000);
        }
    }
    let mut available = vec![zero(); heads.len()];
    let mut output = vec![zero(); rules.goods.len()];
    for offset in 0..12_u16 {
        let absolute = u16::from(start_month.saturating_sub(1)) + offset;
        let year = start_year
            .checked_add(absolute / 12)
            .ok_or_else(|| missing_data("opening.recipes".into(), "calendar overflow"))?;
        let calendar_month = u8::try_from(absolute % 12 + 1).expect("calendar month fits");
        let days = ck_sim::days_in_month(year, calendar_month)
            .map_err(|error| missing_data("opening.recipes".into(), &error.to_string()))?;
        let month = usize::from(calendar_month - 1);
        for (amount, add) in available.iter_mut().zip(&growth) {
            *amount += add;
        }
        let mut milked = heads.clone();
        for (method_index, method) in definition.methods.iter().enumerate() {
            if producers[method_index] == 0 || method.recipes.is_empty() {
                continue;
            }
            let capacity = ExactRatio::from_integer(
                BigInt::from(producers[method_index]) * BigInt::from(days),
            );
            let mut candidates = Vec::new();
            let mut mapped = Vec::new();
            let mut ledger = milked.clone();
            ledger.extend(available.iter().cloned());
            for item in &method.recipes {
                let (name, milk) = match &item.input {
                    RecipeInput::Milk(name) if rules.peoples.milks(culture, name) => (name, true),
                    RecipeInput::Butcher(name) if rules.peoples.eats(culture, name) => {
                        (name, false)
                    }
                    _ => continue,
                };
                let species = rules
                    .herd_species
                    .iter()
                    .position(|entry| entry.animal == *name)
                    .ok_or_else(|| missing_data("opening.recipes".into(), "unknown species"))?;
                let season = if milk {
                    item.season
                        .as_ref()
                        .and_then(|key| rules.seasons.get(key))
                        .and_then(|months| months.get(month))
                        .copied()
                        .unwrap_or(1000)
                } else {
                    1000
                };
                if season == 0 {
                    continue;
                }
                let mut value = BigInt::from(0);
                let mut outputs = Vec::new();
                for (id, quantity) in &item.outputs_milli {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == *id)
                        .ok_or_else(|| missing_data("opening.recipes".into(), "unknown output"))?;
                    let per_unit = ExactRatio::new(
                        BigInt::from(*quantity) * BigInt::from(season),
                        1_000_000.into(),
                    );
                    value += BigInt::from(*quantity)
                        * BigInt::from(season)
                        * BigInt::from(rules.goods[good].base_price);
                    outputs.push((good, per_unit));
                }
                if !milk {
                    let live = rules
                        .goods
                        .iter()
                        .find(|good| good.id == *name)
                        .ok_or_else(|| {
                            missing_data("opening.recipes".into(), "animal good missing")
                        })?;
                    if value <= BigInt::from(live.base_price) * 1_000_000 {
                        continue;
                    }
                }
                let input_index = if milk { species } else { species + heads.len() };
                candidates.push(recipe::Candidate {
                    input: Some(input_index),
                    limit: ledger[input_index].clone(),
                    work_per_unit: ExactRatio::from_signed(i128::from(item.work_milli), 1000),
                    output_value: ExactRatio::from_integer(value),
                });
                mapped.push(outputs);
            }
            let used = recipe::allocate(capacity, &candidates, &mut ledger)?;
            milked.clone_from_slice(&ledger[..heads.len()]);
            available.clone_from_slice(&ledger[heads.len()..]);
            for (quantity, outputs) in used.into_iter().zip(mapped) {
                for (good, amount) in outputs {
                    output[good] += &quantity * amount;
                }
            }
        }
    }
    Ok(output)
}
