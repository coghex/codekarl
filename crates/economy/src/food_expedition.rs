//! Expedition food and per-cell weight accounting for CK-458.
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{
    food_energy,
    population::{Sex, Stage},
    weight::Weight,
};

/// Members from one contributing pop and one sex/stage cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterCell {
    /// Source pop slot.
    pub pop: u32,
    /// Death-plan cell index, stage then sex.
    pub cell: u8,
    /// People who departed in this cell.
    pub people: u64,
    /// Their mean baseline-relative weight and exact carry.
    pub weight: Weight,
    /// Genetic baseline weight in thousandths of a kilogram at departure.
    pub baseline_kg_milli: u64,
    /// Dispatch-frozen floor in billionths of the saved baseline.
    pub floor_billionths: i64,
}

impl Canonical for RosterCell {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.pop.encode(out)?;
        self.cell.encode(out)?;
        self.people.encode(out)?;
        self.weight.encode(out)?;
        self.baseline_kg_milli.encode(out)?;
        self.floor_billionths.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let result = Self {
            pop: u32::decode(input)?,
            cell: u8::decode(input)?,
            people: u64::decode(input)?,
            weight: Weight::decode(input)?,
            baseline_kg_milli: u64::decode(input)?,
            floor_billionths: i64::decode(input)?,
        };
        if result.cell >= 10
            || result.people == 0
            || result.baseline_kg_milli == 0
            || result.floor_billionths < 0
        {
            return Err(CanonicalError::BadTag {
                ty: "food expedition roster",
                tag: 0,
            });
        }
        Ok(result)
    }
}

/// A trip's saved roster and per-good opened food, independent of trade cargo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoodRoster {
    /// The actual people selected at dispatch, in contributing pop and cell order.
    pub cells: Vec<RosterCell>,
    /// Per-good kcal already opened but uneaten.
    pub pantry_kcal: Vec<u64>,
    /// Fractional planned kcal carried to the next meal.
    pub meal_carry: u32,
}

impl Canonical for FoodRoster {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.cells.len(), out)?;
        for cell in &self.cells {
            cell.encode(out)?;
        }
        self.pantry_kcal.encode(out)?;
        self.meal_carry.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let count = input.length()?;
        let mut cells = Vec::with_capacity(count);
        for _ in 0..count {
            cells.push(RosterCell::decode(input)?);
        }
        let pantry_kcal = Vec::<u64>::decode(input)?;
        let meal_carry = u32::decode(input)?;
        let mut keys = std::collections::BTreeSet::new();
        if meal_carry >= 1_000_000 || cells.iter().any(|cell| !keys.insert((cell.pop, cell.cell))) {
            return Err(CanonicalError::BadTag {
                ty: "food expedition roster",
                tag: 0,
            });
        }
        Ok(Self {
            cells,
            pantry_kcal,
            meal_carry,
        })
    }
}

/// Select the cells a planned trip would draw from the current population.
/// Selection runs against a clone, so planning never reserves or removes anyone.
#[must_use]
pub fn planning_roster(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    groups: &[(u32, u64)],
) -> Option<FoodRoster> {
    let mut work = place.clone();
    let mut cells = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &(pop_id, count) in groups {
        if !seen.insert(pop_id) {
            return None;
        }
        let pop_index = usize::try_from(pop_id).ok()?;
        let (_, rows) = crate::trade::reserve_hands(rules, &mut work, pop_index, count).ok()?;
        let mut sexes = [0_u64; 2];
        for row in rows {
            let sex = usize::from(row.sex == Sex::Woman);
            sexes[sex] = sexes[sex].checked_add(row.count)?;
        }
        if sexes[0].checked_add(sexes[1])? != count {
            return None;
        }
        let pop = work.pops.get(pop_index)?;
        for (sex_index, people) in sexes.into_iter().enumerate() {
            if people == 0 {
                continue;
            }
            let sex = if sex_index == 0 { Sex::Man } else { Sex::Woman };
            let cell = crate::deaths::DeathPlans::index(sex, Stage::Adult);
            let offset = if sex == Sex::Woman {
                rules.genetics.female_offset(1)
            } else {
                0
            };
            let baseline =
                crate::genetics::clamp_attribute(1, pop.genetics.mean[1].checked_add(offset)?);
            let height_offset = if sex == Sex::Woman {
                rules.genetics.female_offset(0)
            } else {
                0
            };
            let height = crate::genetics::clamp_attribute(
                0,
                pop.genetics.mean[0].checked_add(height_offset)?,
            );
            let floor =
                crate::weight::minimum_ratio(rules.food_energy.minimum_bmi, height, baseline)?;
            cells.push(RosterCell {
                pop: pop_id,
                cell: u8::try_from(cell).ok()?,
                people,
                weight: pop.cell_weights.cells[cell].clone(),
                baseline_kg_milli: u64::try_from(baseline).ok()?,
                floor_billionths: floor,
            });
        }
    }
    Some(FoodRoster {
        cells,
        ..FoodRoster::default()
    })
}

/// Capture the actual per-cell roster after dispatch has selected its hands.
#[must_use]
pub fn dispatched_roster(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    groups: &[crate::Group],
) -> Option<FoodRoster> {
    let mut cells = Vec::new();
    for group in groups {
        let pop = place.pops.get(usize::try_from(group.pop).ok()?)?;
        let mut counts = [0_u64; 2];
        for row in &group.rows {
            let sex = usize::from(row.sex == Sex::Woman);
            counts[sex] = counts[sex].checked_add(row.count)?;
        }
        if counts[0].checked_add(counts[1])? != group.count {
            return None;
        }
        for (sex_index, people) in counts.into_iter().enumerate() {
            if people == 0 {
                continue;
            }
            let sex = if sex_index == 0 { Sex::Man } else { Sex::Woman };
            let cell = crate::deaths::DeathPlans::index(sex, Stage::Adult);
            let offset = if sex == Sex::Woman {
                rules.genetics.female_offset(1)
            } else {
                0
            };
            let baseline =
                crate::genetics::clamp_attribute(1, pop.genetics.mean[1].checked_add(offset)?);
            let height_offset = if sex == Sex::Woman {
                rules.genetics.female_offset(0)
            } else {
                0
            };
            let height = crate::genetics::clamp_attribute(
                0,
                pop.genetics.mean[0].checked_add(height_offset)?,
            );
            let floor =
                crate::weight::minimum_ratio(rules.food_energy.minimum_bmi, height, baseline)?;
            cells.push(RosterCell {
                pop: group.pop,
                cell: u8::try_from(cell).ok()?,
                people,
                weight: pop.cell_weights.cells[cell].clone(),
                baseline_kg_milli: u64::try_from(baseline).ok()?,
                floor_billionths: floor,
            });
        }
    }
    Some(FoodRoster {
        cells,
        ..FoodRoster::default()
    })
}

impl RosterCell {
    /// A walker's daily external burn, including basal and 5 MET for eight hours.
    #[must_use]
    pub fn burn(&self, rules: &food_energy::FoodEnergyRules) -> Option<BigRational> {
        let stage = match self.cell / 2 {
            0 => Stage::Infant,
            1 => Stage::Child,
            2 => Stage::Adult,
            3 => Stage::Disabled,
            4 => Stage::Elder,
            _ => return None,
        };
        let sex = if self.cell.is_multiple_of(2) {
            Sex::Man
        } else {
            Sex::Woman
        };
        let kg = self.weight.exact_value() * BigInt::from(self.baseline_kg_milli)
            / BigInt::from(1_000_000_000_u64);
        food_energy::daily_burn(
            rules,
            stage,
            sex,
            &kg,
            &BigRational::from_integer(rules.expedition_met.into()),
            u32::from(rules.expedition_hours),
        )
    }
}

impl FoodRoster {
    /// The food roster must describe the same adult hands as the trip's held rows.
    #[must_use]
    pub fn matches_groups(&self, groups: &[crate::Group]) -> bool {
        let mut expected = std::collections::BTreeMap::new();
        for group in groups {
            for row in &group.rows {
                let cell = crate::deaths::DeathPlans::index(row.sex, Stage::Adult);
                let Some(total) = expected
                    .get(&(group.pop, cell))
                    .copied()
                    .unwrap_or(0_u64)
                    .checked_add(row.count)
                else {
                    return false;
                };
                expected.insert((group.pop, cell), total);
            }
        }
        let mut actual = std::collections::BTreeMap::new();
        for cell in &self.cells {
            if cell.people == 0
                || cell.baseline_kg_milli == 0
                || actual
                    .insert((cell.pop, usize::from(cell.cell)), cell.people)
                    .is_some()
            {
                return false;
            }
        }
        actual == expected
    }

    /// Validate the saved opened-food amounts against the goods table.
    #[must_use]
    pub fn valid_pantry(&self, rules: &crate::Rules) -> bool {
        self.pantry_kcal.is_empty()
            || (self.pantry_kcal.len() == rules.goods.len()
                && self
                    .pantry_kcal
                    .iter()
                    .zip(&rules.goods)
                    .all(|(&amount, good)| {
                        if good.kcal == 0 {
                            amount == 0
                        } else {
                            amount < good.kcal
                        }
                    }))
    }

    /// Merge a returning pop's travellers into their own home cells, converting
    /// frozen departure kilograms to the home's current genetic baseline.
    /// `residents` excludes the returning members and other travellers away.
    pub fn merge_home(
        &self,
        rules: &crate::Rules,
        pop_index: u32,
        pop: &mut crate::PopState,
        mut residents: [u64; 10],
    ) -> bool {
        let mut next = pop.cell_weights.clone();
        for cell in self.cells.iter().filter(|c| c.pop == pop_index) {
            let index = usize::from(cell.cell);
            if index >= 10 || cell.people == 0 {
                return false;
            }
            let home = match index / 2 {
                0 => i64::from(rules.food_energy.infant_baseline_kg) * 1000,
                1 => i64::from(rules.food_energy.child_baseline_kg) * 1000,
                _ => {
                    let offset = if index % 2 == 1 {
                        rules.genetics.female_offset(1)
                    } else {
                        0
                    };
                    let Some(value) = pop.genetics.mean[1].checked_add(offset) else {
                        return false;
                    };
                    crate::genetics::clamp_attribute(1, value)
                }
            };
            if home <= 0 {
                return false;
            }
            let converted = cell.weight.exact_value() * BigInt::from(cell.baseline_kg_milli)
                / BigInt::from(home);
            let Some(weight) = Weight::from_exact(converted) else {
                return false;
            };
            if !next.cells[index].mix(residents[index], &weight, cell.people) {
                return false;
            }
            let Some(count) = residents[index].checked_add(cell.people) else {
                return false;
            };
            residents[index] = count;
        }
        pop.cell_weights = next;
        true
    }

    /// Total walking burn in kcal for the current roster weights.
    #[must_use]
    pub fn burn(&self, rules: &food_energy::FoodEnergyRules) -> Option<BigRational> {
        self.cells
            .iter()
            .try_fold(BigRational::from_integer(0.into()), |sum, cell| {
                Some(sum + cell.burn(rules)? * BigInt::from(cell.people))
            })
    }

    /// Consume supplies only and update each source cell's weight from its burn share.
    /// Returns actual kcal eaten; leaves both inputs unchanged on invalid data or overflow.
    pub fn feed(&mut self, rules: &crate::Rules, supplies: &mut [u64]) -> Option<u128> {
        if supplies.len() != rules.goods.len() {
            return None;
        }
        let mut next = self.clone();
        let mut stock = supplies.to_vec();
        if next.pantry_kcal.is_empty() {
            next.pantry_kcal = vec![0; rules.goods.len()];
        }
        if next.pantry_kcal.len() != rules.goods.len() {
            return None;
        }
        let mut held = Vec::with_capacity(stock.len());
        for (i, good) in rules.goods.iter().enumerate() {
            if good.kcal == 0 && next.pantry_kcal[i] != 0 {
                return None;
            }
            held.push(
                u128::from(stock[i])
                    .checked_mul(u128::from(good.kcal))?
                    .checked_add(u128::from(next.pantry_kcal[i]))?,
            );
        }
        let burn = next.burn(&rules.food_energy)?;
        if burn < BigRational::from_integer(0.into()) {
            return None;
        }
        if next.meal_carry >= 1_000_000 {
            return None;
        }
        let requested = &burn + BigRational::new(next.meal_carry.into(), 1_000_000.into());
        let want = u128::try_from(requested.to_integer()).ok()?;
        next.meal_carry = u32::try_from(
            ((requested - BigRational::from_integer(want.into())) * BigInt::from(1_000_000))
                .to_integer(),
        )
        .ok()?;
        let have = held
            .iter()
            .try_fold(0_u128, |sum, &amount| sum.checked_add(amount))?;
        let total = want.min(have);
        let eaten = crate::apportion_food(total, &held).ok()?;
        for (i, amount) in eaten.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let pantry = u128::from(next.pantry_kcal[i]);
            let units = u64::try_from(
                amount
                    .saturating_sub(pantry)
                    .div_ceil(u128::from(rules.goods[i].kcal)),
            )
            .ok()?;
            stock[i] = stock[i].checked_sub(units)?;
            next.pantry_kcal[i] = u64::try_from(
                pantry
                    .checked_add(u128::from(units) * u128::from(rules.goods[i].kcal))?
                    .checked_sub(amount)?,
            )
            .ok()?;
        }
        if burn > BigRational::from_integer(0.into()) {
            let share = BigRational::from_integer(total.into()) / &burn;
            for cell in &mut next.cells {
                let personal_burn = cell.burn(&rules.food_energy)?;
                let personal_intake = &personal_burn * &share;
                let baseline = BigRational::new(cell.baseline_kg_milli.into(), 1000.into());
                if !cell.weight.energy_day_with_floor(
                    &rules.food_energy,
                    &personal_intake,
                    &personal_burn,
                    &baseline,
                    cell.floor_billionths,
                ) {
                    return None;
                }
            }
        }
        supplies.clone_from_slice(&stock);
        *self = next;
        Some(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r8_quarter_kcal_weight_moves_in_roster_through_reload() {
        let rules = food_energy::FoodEnergyRules::default();
        let mut roster = FoodRoster {
            cells: vec![RosterCell {
                pop: 0,
                cell: 4,
                people: 1,
                weight: Weight::default(),
                baseline_kg_milli: 68_000,
                floor_billionths: 0,
            }],
            ..FoodRoster::default()
        };
        let mut home = Weight::default();
        let intake = BigRational::new(8001.into(), 4.into());
        let burn = BigRational::from_integer(2000.into());
        let baseline = BigRational::from_integer(68.into());
        for day in 0..10 {
            assert!(home.energy_day(&rules, &intake, &burn, &baseline));
            assert!(
                roster.cells[0]
                    .weight
                    .energy_day(&rules, &intake, &burn, &baseline)
            );
            assert_eq!(roster.cells[0].weight, home);
            assert_eq!(home.billionths(), 1_000_000_000 + 354 * (day + 1));
            if day == 4 {
                let mut bytes = Vec::new();
                roster.encode(&mut bytes).unwrap();
                roster = FoodRoster::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
    }

    #[test]
    fn save_refuses_duplicate_cells_and_invalid_meal_carries() {
        let cell = RosterCell {
            pop: 0,
            cell: 4,
            people: 1,
            weight: Weight::new(1_000_000),
            baseline_kg_milli: 60_000,
            floor_billionths: 0,
        };
        for roster in [
            FoodRoster {
                cells: vec![cell.clone(), cell.clone()],
                ..FoodRoster::default()
            },
            FoodRoster {
                cells: vec![cell.clone()],
                meal_carry: 1_000_000,
                ..FoodRoster::default()
            },
            FoodRoster {
                cells: vec![cell],
                meal_carry: 1_000_001,
                ..FoodRoster::default()
            },
        ] {
            let mut bytes = Vec::new();
            roster.encode(&mut bytes).unwrap();
            assert!(FoodRoster::decode(&mut Reader::new(&bytes)).is_err());
        }
    }

    #[test]
    fn r11_roster_keeps_dispatch_floor_and_baseline_after_home_changes() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let floor = crate::weight::minimum_ratio(12, 170_000, 68_000).unwrap();
        place.pops[0].genetics.mean[0] = 170_000;
        place.pops[0].genetics.mean[1] = 68_000;
        place.pops[0].cell_weights.cells[adult] = Weight::new(510_000);
        let group = crate::Group {
            pop: 0,
            count: 1,
            by_building: Vec::new(),
            rows: vec![crate::away::AwayRow {
                building: None,
                job: None,
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: std::collections::BTreeMap::new(),
                conditions: std::collections::BTreeMap::new(),
                plague: [0; 4],
            }],
            paid: Vec::new(),
        };
        let mut roster = dispatched_roster(&rules, &place, &[group]).unwrap();
        assert_eq!(roster.cells[0].baseline_kg_milli, 68_000);
        assert_eq!(roster.cells[0].floor_billionths, floor);
        let burn = roster.burn(&rules.food_energy).unwrap();
        place.pops[0].genetics.mean[0] = 180_000;
        place.pops[0].genetics.mean[1] = 80_000;
        let mut supplies = vec![0; rules.goods.len()];
        assert_eq!(roster.feed(&rules, &mut supplies), Some(0));
        assert_eq!(roster.cells[0].weight.billionths(), 510_000_000);
        let mut bytes = Vec::new();
        roster.encode(&mut bytes).unwrap();
        roster = FoodRoster::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(roster.burn(&rules.food_energy).unwrap(), burn);
        let kg = BigRational::from_integer(68.into());
        assert!(roster.cells[0].weight.energy_day_with_floor(
            &rules.food_energy,
            &burn,
            &burn,
            &kg,
            floor
        ));
        assert_eq!(roster.cells[0].floor_billionths, 510_000_000);
        assert!(roster.merge_home(&rules, 0, &mut place.pops[0], [0; 10]));
        let home_weight = &mut place.pops[0].cell_weights.cells[adult];
        assert_eq!(home_weight.billionths(), 433_500_000);
        let home_floor = crate::weight::minimum_ratio(12, 180_000, 80_000).unwrap();
        assert_eq!(home_floor, 486_000_000);
        let home_baseline = BigRational::from_integer(80.into());
        let zero = BigRational::from_integer(0.into());
        assert!(home_weight.energy_day_with_floor(
            &rules.food_energy,
            &zero,
            &burn,
            &home_baseline,
            home_floor
        ));
        assert_eq!(home_weight.billionths(), 433_500_000);
    }

    #[test]
    fn returning_weight_converts_frozen_baseline_and_survives_save() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.genetics.mean[1] = 62_000;
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let elder = crate::deaths::DeathPlans::index(Sex::Man, Stage::Elder);
        let roster = FoodRoster {
            cells: vec![
                RosterCell {
                    pop: 0,
                    cell: u8::try_from(adult).unwrap(),
                    people: 1,
                    weight: Weight::new(900_000),
                    baseline_kg_milli: 60_000,
                    floor_billionths: 0,
                },
                RosterCell {
                    pop: 0,
                    cell: u8::try_from(elder).unwrap(),
                    people: 1,
                    weight: Weight::new(1_100_000),
                    baseline_kg_milli: 62_000,
                    floor_billionths: 0,
                },
            ],
            ..FoodRoster::default()
        };
        let mut bytes = Vec::new();
        roster.encode(&mut bytes).unwrap();
        let restored = FoodRoster::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, roster);
        assert!(restored.merge_home(&rules, 0, pop, [0; 10]));
        assert_eq!(
            pop.cell_weights.cells[adult].exact_value(),
            BigRational::new(435_483_871.into(), 500.into())
        );
        assert_eq!(
            pop.cell_weights.cells[elder].exact_value(),
            BigRational::from_integer(1_100_000.into())
        );
    }

    #[test]
    fn planned_food_is_frozen_when_the_dispatched_cell_burns_more() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].kcal = 1000;
        rules.food_energy.basal_pm = 1000;
        rules.food_energy.basal[1][0] = [0, 2000];
        rules.food_energy.basal[1][1] = [0, 3000];
        rules.food_energy.expedition_met = 1;
        let cell = |sex| RosterCell {
            pop: 0,
            cell: u8::try_from(crate::deaths::DeathPlans::index(sex, Stage::Adult)).unwrap(),
            people: 1,
            weight: Weight::new(1_000_000),
            baseline_kg_milli: 60_000,
            floor_billionths: 0,
        };
        let planned = FoodRoster {
            cells: vec![cell(Sex::Man)],
            ..FoodRoster::default()
        };
        assert_eq!(
            planned.burn(&rules.food_energy).unwrap() * BigInt::from(3),
            BigRational::from_integer(6000.into())
        );
        let mut bytes = Vec::new();
        planned.encode(&mut bytes).unwrap();
        assert_eq!(
            FoodRoster::decode(&mut Reader::new(&bytes)).unwrap(),
            planned
        );
        let mut actual = FoodRoster {
            cells: vec![cell(Sex::Woman)],
            ..FoodRoster::default()
        };
        let mut supplies = vec![0; rules.goods.len()];
        supplies[oats] = 6;
        let cargo = [10_u64];
        assert_eq!(actual.feed(&rules, &mut supplies), Some(3000));
        assert_eq!(actual.feed(&rules, &mut supplies), Some(3000));
        assert_eq!(actual.feed(&rules, &mut supplies), Some(0));
        assert_eq!(cargo, [10], "feeding only spends supplies");
        assert!(actual.cells[0].weight.value() < 1_000_000);
    }

    #[test]
    fn partial_last_meal_uses_supplies_and_changes_each_cell_weight() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 1000;
        let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let mut roster = FoodRoster {
            cells: vec![RosterCell {
                pop: 0,
                cell: u8::try_from(adult).unwrap(),
                people: 2,
                weight: Weight::new(1_000_000),
                baseline_kg_milli: 60_000,
                floor_billionths: 0,
            }],
            ..FoodRoster::default()
        };
        let mut supplies = vec![0; rules.goods.len()];
        supplies[food] = 1;
        let mut cargo = vec![0; rules.goods.len()];
        cargo[food] = 10;
        assert_eq!(roster.feed(&rules, &mut supplies), Some(1000));
        assert_eq!(cargo[food], 10);
        assert!(roster.cells[0].weight.value() < 1_000_000);
        assert_eq!(roster.feed(&rules, &mut supplies), Some(0));
    }
}
