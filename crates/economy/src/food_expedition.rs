//! Expedition food and the party's weight accounting for CK-458 and CK-538.
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};

use crate::{
    food_energy,
    population::{Sex, Stage},
};

pub(crate) mod meals;
pub use crate::state_records::ledgers::PackMeal;
pub use meals::SUPPER;
pub use meals::feed_one;
pub(crate) use meals::last_supper_before;
#[cfg(test)]
pub(crate) use meals::supper_count;

/// The people one contributing pop sent: its men and women, and what the party's body is (CK-538 rule 21). A party
/// holds the man's weight in grams, the men's and the women's normal weights and the floor as they were at leaving,
/// and its own kcal carried, nothing at leaving. It has no stores, record or strength of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterCell {
    /// Source pop slot.
    pub pop: u32,
    /// Men who departed from this pop.
    pub men: u64,
    /// Women who departed from this pop.
    pub women: u64,
    /// The man's weight in grams, as the party's.
    pub grams: i64,
    /// The man's normal weight in grams as it was at leaving.
    pub men_normal_g: i64,
    /// The woman's normal weight in grams as it was at leaving.
    pub women_normal_g: i64,
    /// The man's least weight in grams as it was at leaving.
    pub floor_g: i64,
    /// The party's own kcal carried, below nothing after a shortfall.
    pub carry_kcal: i64,
}

impl Canonical for RosterCell {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.pop.encode(out)?;
        self.men.encode(out)?;
        self.women.encode(out)?;
        self.grams.encode(out)?;
        self.men_normal_g.encode(out)?;
        self.women_normal_g.encode(out)?;
        self.floor_g.encode(out)?;
        self.carry_kcal.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let result = Self {
            pop: u32::decode(input)?,
            men: u64::decode(input)?,
            women: u64::decode(input)?,
            grams: i64::decode(input)?,
            men_normal_g: i64::decode(input)?,
            women_normal_g: i64::decode(input)?,
            floor_g: i64::decode(input)?,
            carry_kcal: i64::decode(input)?,
        };
        if result.men.checked_add(result.women).is_none_or(|n| n == 0)
            || result.men_normal_g <= 0
            || result.women_normal_g <= 0
            || result.floor_g < 0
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
    /// Age of the trip's whole-unit food supplies.
    pub supply_spoilage: crate::spoilage::Ages,
    /// Age of the trip's opened food, measured in kcal.
    pub pantry_spoilage: crate::spoilage::Ages,
}

impl Canonical for FoodRoster {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.cells.len(), out)?;
        for cell in &self.cells {
            cell.encode(out)?;
        }
        self.pantry_kcal.encode(out)?;
        self.supply_spoilage.encode(out)?;
        self.pantry_spoilage.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let count = input.length()?;
        let mut cells = Vec::with_capacity(count);
        for _ in 0..count {
            cells.push(RosterCell::decode(input)?);
        }
        let pantry_kcal = Vec::<u64>::decode(input)?;
        let supply_spoilage = crate::spoilage::Ages::decode(input)?;
        let pantry_spoilage = crate::spoilage::Ages::decode(input)?;
        let mut keys = std::collections::BTreeSet::new();
        if !pantry_spoilage.valid_for(&pantry_kcal)
            || cells.iter().any(|cell| !keys.insert(cell.pop))
        {
            return Err(CanonicalError::BadTag {
                ty: "food expedition roster",
                tag: 0,
            });
        }
        Ok(Self {
            cells,
            pantry_kcal,
            supply_spoilage,
            pantry_spoilage,
        })
    }
}

/// One roster entry at dispatch: the pop's men and women who go, with the man's weight and the normal weights and the
/// floor of the day, so nothing is re-derived on the trip (CK-538 rule 21).
fn roster_cell(
    rules: &crate::Rules,
    pop: &crate::PopState,
    pop_id: u32,
    men: u64,
    women: u64,
) -> Option<RosterCell> {
    let body = &pop.cell_weights;
    Some(RosterCell {
        pop: pop_id,
        men,
        women,
        grams: body.grams,
        men_normal_g: crate::body::normal_g(rules, &pop.genetics, body, 4)?,
        women_normal_g: crate::body::normal_g(rules, &pop.genetics, body, 5)?,
        floor_g: crate::body::floor_g(rules, &pop.genetics, body)?,
        carry_kcal: 0,
    })
}

/// Select the cells a planned trip would draw from the current population.
/// Selection is read-only against `place`, so planning never reserves or removes anyone.
#[must_use]
pub fn planning_roster(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    groups: &[(u32, u64)],
) -> Option<FoodRoster> {
    let mut cells = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &(pop_id, count) in groups {
        if !seen.insert(pop_id) {
            return None;
        }
        let pop_index = usize::try_from(pop_id).ok()?;
        let (_, rows) =
            crate::trade_data::plan_reserve_hands(rules, place, pop_index, count).ok()?;
        let mut sexes = [0_u64; 2];
        for row in rows {
            let sex = usize::from(row.sex == Sex::Woman);
            sexes[sex] = sexes[sex].checked_add(row.count)?;
        }
        if sexes[0].checked_add(sexes[1])? != count {
            return None;
        }
        let pop = place.pops.get(pop_index)?;
        cells.push(roster_cell(rules, pop, pop_id, sexes[0], sexes[1])?);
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
        cells.push(roster_cell(rules, pop, group.pop, counts[0], counts[1])?);
    }
    Some(FoodRoster {
        cells,
        ..FoodRoster::default()
    })
}

impl RosterCell {
    /// What a person of the party weighs: the man's grams, and the woman's the man's times the women's normal weight
    /// over the men's.
    fn person_grams(&self, woman: bool) -> Option<i64> {
        if !woman {
            return Some(self.grams);
        }
        i64::try_from(crate::genetics::round_div(
            i128::from(self.grams).checked_mul(i128::from(self.women_normal_g))?,
            i128::from(self.men_normal_g),
        ))
        .ok()
    }

    /// The people of the party's entry.
    #[must_use]
    pub fn people(&self) -> u64 {
        self.men.saturating_add(self.women)
    }

    /// The entry's daily burn in whole kcal: each walker's basal and the expedition's MET for its hours (rule 12),
    /// summed over the people.
    #[must_use]
    pub fn burn(&self, rules: &food_energy::FoodEnergyRules) -> Option<u64> {
        let mut total = 0_u128;
        for (woman, people) in [(false, self.men), (true, self.women)] {
            if people == 0 {
                continue;
            }
            let each = food_energy::daily_burn(
                rules,
                Stage::Adult,
                if woman { Sex::Woman } else { Sex::Man },
                self.person_grams(woman)?,
                crate::body::Activity {
                    sum: u64::from(rules.expedition_met),
                    places: 1,
                },
                u32::from(rules.expedition_hours),
            )?;
            total = total.checked_add(
                u128::from(u64::try_from(each).ok()?).checked_mul(u128::from(people))?,
            )?;
        }
        u64::try_from(total).ok()
    }

    /// Move the party's weight by the whole balance of a day (CK-538 rule 15) over its own people and the normal weights
    /// it left with, given what it ate.
    fn apply_day(&mut self, rules: &crate::Rules, eaten: u64, burn: u64) -> Option<()> {
        let mass = i128::from(self.men)
            .checked_mul(i128::from(self.men_normal_g))?
            .checked_add(i128::from(self.women).checked_mul(i128::from(self.women_normal_g))?)?;
        if mass <= 0 {
            return None;
        }
        let balance = i128::from(self.carry_kcal)
            .checked_add(i128::from(eaten))?
            .checked_sub(i128::from(burn))?;
        let per_kg = i128::from(rules.food_energy.weight_kcal_per_kg[usize::from(balance >= 0)]);
        let man = i128::from(self.men_normal_g);
        let change = balance.checked_mul(1000)?.checked_mul(man)? / per_kg.checked_mul(mass)?;
        let worth = food_energy::nearest(
            change.checked_mul(per_kg)?.checked_mul(mass)?,
            man.checked_mul(1000)?,
        )?;
        let grams = i128::from(self.grams);
        let floor = i128::from(self.floor_g);
        let moved = grams.checked_add(change)?;
        let (next, carry) = if change < 0 && moved < floor.min(grams) {
            (floor.min(grams), 0)
        } else {
            (moved, balance.checked_sub(worth)?)
        };
        self.grams = i64::try_from(next).ok()?;
        self.carry_kcal = i64::try_from(carry).ok()?;
        Some(())
    }
}

/// One food's unopened units, opened kcal and their separate ages.
#[derive(Default)]
struct MealStock {
    units: u64,
    opened: u64,
    units_age: u128,
    opened_age: u128,
}

impl MealStock {
    fn eat(&mut self, kcal_per_unit: u64, kcal: u64) -> Option<u64> {
        if kcal_per_unit == 0 {
            return None;
        }
        let units = kcal.saturating_sub(self.opened).div_ceil(kcal_per_unit);
        let (units_age, opened_age) = crate::spoilage::transfer_remainders(
            (self.units, self.units_age),
            (self.opened, self.opened_age),
            units,
            kcal_per_unit,
        )?;
        let opened = self.opened.checked_add(units.checked_mul(kcal_per_unit)?)?;
        let eaten_age = crate::spoilage::moved_remainder(opened, opened_age, kcal)?;
        self.units = self.units.checked_sub(units)?;
        self.units_age = units_age;
        self.opened = opened.checked_sub(kcal)?;
        self.opened_age = opened_age.checked_sub(eaten_age)?;
        Some(units)
    }
}

/// Whether freshly packed single-good supplies feed each supper through home.
pub(crate) fn fresh_supplies_feed(
    good: &crate::Good,
    units: u64,
    left: u64,
    home: u64,
    burn: u64,
) -> Option<bool> {
    let mut stock = MealStock {
        units,
        ..MealStock::default()
    };
    for day in left / 24..=home / 24 {
        let start = day.checked_mul(24)?;
        if start
            .checked_add(12)
            .is_some_and(|noon| noon > left && noon <= home)
        {
            let (loss, age) =
                crate::spoilage::daily_loss(stock.units, stock.units_age, good.spoil_ppm)?;
            stock.units -= loss;
            stock.units_age = age;
            let (loss, age) =
                crate::spoilage::daily_loss(stock.opened, stock.opened_age, good.spoil_ppm)?;
            stock.opened -= loss;
            stock.opened_age = age;
        }
        if start
            .checked_add(SUPPER)
            .is_some_and(|meal| meal > left && meal <= home)
        {
            let kcal = u128::from(stock.units) * u128::from(good.kcal) + u128::from(stock.opened);
            if kcal < u128::from(burn) {
                return Some(false);
            }
            if burn != 0 {
                stock.eat(good.kcal, burn)?;
            }
        }
    }
    Some(true)
}

impl FoodRoster {
    /// Spoil a trip's supplies and opened food, preserving their separate ages.
    /// On failure neither the roster nor the supplies are changed.
    pub(crate) fn spoil(
        &mut self,
        rules: &crate::Rules,
        supplies: &mut [u64],
    ) -> Option<(Vec<u64>, Vec<u64>)> {
        if supplies.len() != rules.goods.len()
            || !self.supply_spoilage.valid_for(supplies)
            || !self.pantry_spoilage.valid_for(&self.pantry_kcal)
            || (!self.pantry_kcal.is_empty() && self.pantry_kcal.len() != rules.goods.len())
        {
            return None;
        }
        let mut roster = self.clone();
        let mut stock = supplies.to_vec();
        if roster.pantry_kcal.is_empty() {
            roster.pantry_kcal = vec![0; rules.goods.len()];
        }
        let mut supply_losses = vec![0; rules.goods.len()];
        let mut pantry_losses = vec![0; rules.goods.len()];
        for (i, good) in rules.goods.iter().enumerate() {
            let key = u32::try_from(i).ok()?;
            let (loss, age) = crate::spoilage::daily_loss(
                stock[i],
                roster.supply_spoilage.get(key),
                good.spoil_ppm,
            )?;
            stock[i] = stock[i].checked_sub(loss)?;
            roster.supply_spoilage.set(key, age);
            supply_losses[i] = loss;
            let (loss, age) = crate::spoilage::daily_loss(
                roster.pantry_kcal[i],
                roster.pantry_spoilage.get(key),
                good.spoil_ppm,
            )?;
            roster.pantry_kcal[i] = roster.pantry_kcal[i].checked_sub(loss)?;
            roster.pantry_spoilage.set(key, age);
            pantry_losses[i] = loss;
        }
        supplies.copy_from_slice(&stock);
        *self = roster;
        Some((supply_losses, pantry_losses))
    }

    /// The food roster must describe the same adult hands as the trip's held rows.
    #[must_use]
    pub fn matches_groups(&self, groups: &[crate::Group]) -> bool {
        let mut expected = std::collections::BTreeMap::new();
        for group in groups {
            let entry: &mut [u64; 2] = expected.entry(group.pop).or_default();
            for row in &group.rows {
                let sex = usize::from(row.sex == Sex::Woman);
                let Some(total) = entry[sex].checked_add(row.count) else {
                    return false;
                };
                entry[sex] = total;
            }
        }
        expected.retain(|_, counts| counts[0] + counts[1] > 0);
        let mut actual = std::collections::BTreeMap::new();
        for cell in &self.cells {
            if cell.men_normal_g <= 0
                || cell.women_normal_g <= 0
                || cell.people() == 0
                || actual.insert(cell.pop, [cell.men, cell.women]).is_some()
            {
                return false;
            }
        }
        actual == expected
    }

    /// Validate the saved opened-food amounts against the goods table.
    #[must_use]
    pub fn valid_pantry(&self, rules: &crate::Rules) -> bool {
        self.pantry_spoilage.valid_for(&self.pantry_kcal)
            && (self.pantry_kcal.is_empty()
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
                        })))
    }

    /// Merge a returning pop's travellers into the pop (CK-538 rules 11 and 21): the party's share (its weight over the
    /// man's normal weight it left with) is averaged into the pop's share by head count, over all the people at home
    /// (`residents`, the people at home and not away with another party) and the party's people, and set on the pop's
    /// normal weight of the day; the party's kcal carried are added to the pop's. The pop's stores, record and strength
    /// are not touched. A pop with nobody at home takes the party's share.
    pub fn merge_home(
        &self,
        rules: &crate::Rules,
        pop_index: u32,
        pop: &mut crate::PopState,
        residents: u64,
    ) -> bool {
        let mut next = pop.cell_weights.clone();
        let mut home = residents;
        for cell in self.cells.iter().filter(|c| c.pop == pop_index) {
            let Some(normal) = crate::body::normal_g(rules, &pop.genetics, &next, 4) else {
                return false;
            };
            if normal <= 0 || cell.men_normal_g <= 0 {
                return false;
            }
            let Some(grams) = crate::body::joined_grams(
                normal,
                (home, next.grams, normal),
                (cell.people(), cell.grams, cell.men_normal_g),
            ) else {
                return false;
            };
            next.grams = grams;
            let Some(carry) = next.carry_kcal.checked_add(cell.carry_kcal) else {
                return false;
            };
            next.carry_kcal = carry;
            let Some(count) = home.checked_add(cell.people()) else {
                return false;
            };
            home = count;
        }
        pop.cell_weights = next;
        true
    }

    /// Total walking burn in whole kcal for the current roster weights.
    #[must_use]
    pub fn burn(&self, rules: &food_energy::FoodEnergyRules) -> Option<u64> {
        self.cells
            .iter()
            .try_fold(0_u64, |sum, cell| sum.checked_add(cell.burn(rules)?))
    }

    /// Consume supplies only and move each entry's weight by its share of the day (CK-538 rule 21).
    /// Returns actual kcal eaten; leaves both inputs unchanged on invalid data or overflow.
    pub fn feed(&mut self, rules: &crate::Rules, supplies: &mut [u64]) -> Option<u128> {
        self.feed_traced(rules, supplies)
            .map(|meal| meal.total_kcal)
    }

    pub(crate) fn feed_traced(
        &mut self,
        rules: &crate::Rules,
        supplies: &mut [u64],
    ) -> Option<PackMeal> {
        if supplies.len() != rules.goods.len() {
            return None;
        }
        let mut next = self.clone();
        let mut stock = supplies.to_vec();
        if next.pantry_kcal.is_empty() {
            next.pantry_kcal = vec![0; rules.goods.len()];
        }
        if next.pantry_kcal.len() != rules.goods.len()
            || !next.pantry_spoilage.valid_for(&next.pantry_kcal)
            || !next.supply_spoilage.valid_for(&stock)
        {
            return None;
        }
        let pantry_opening = next.pantry_kcal.clone();
        let mut supply_opened = vec![0; stock.len()];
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
        let burns = next
            .cells
            .iter()
            .map(|cell| cell.burn(&rules.food_energy))
            .collect::<Option<Vec<_>>>()?;
        let burn = burns.iter().try_fold(0_u64, |sum, &b| sum.checked_add(b))?;
        let want = u128::from(burn);
        let have = held
            .iter()
            .try_fold(0_u128, |sum, &amount| sum.checked_add(amount))?;
        let total = want.min(have);
        let eaten = crate::apportion_food(total, &held).ok()?;
        for (i, &amount) in eaten.iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let key = u32::try_from(i).ok()?;
            let mut food = MealStock {
                units: stock[i],
                opened: next.pantry_kcal[i],
                units_age: next.supply_spoilage.get(key),
                opened_age: next.pantry_spoilage.get(key),
            };
            supply_opened[i] = food.eat(rules.goods[i].kcal, u64::try_from(amount).ok()?)?;
            stock[i] = food.units;
            next.pantry_kcal[i] = food.opened;
            next.supply_spoilage.set(key, food.units_age);
            next.pantry_spoilage.set(key, food.opened_age);
        }
        if burn > 0 {
            // The day's food is shared among the entries by their burn, by the largest remainder.
            let weights = burns.iter().map(|&b| u128::from(b)).collect::<Vec<_>>();
            let shares = crate::food_rules::share_out(total, &weights)?;
            for ((cell, share), personal) in next.cells.iter_mut().zip(shares).zip(&burns) {
                cell.apply_day(rules, u64::try_from(share).ok()?, *personal)?;
            }
        }
        let meal = PackMeal {
            supply_opening: supplies.to_vec(),
            supply_opened,
            supply_closing: stock.clone(),
            pantry_opening,
            eaten_kcal: eaten,
            pantry_closing: next.pantry_kcal.clone(),
            total_kcal: total,
        };
        for (i, good) in rules.goods.iter().enumerate() {
            if meal.supply_opening[i].checked_sub(meal.supply_opened[i])? != meal.supply_closing[i]
                || u128::from(meal.pantry_opening[i])
                    .checked_add(u128::from(meal.supply_opened[i]) * u128::from(good.kcal))?
                    .checked_sub(meal.eaten_kcal[i])?
                    != u128::from(meal.pantry_closing[i])
            {
                return None;
            }
        }
        supplies.clone_from_slice(&stock);
        *self = next;
        Some(meal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn party(men: u64, women: u64, grams: i64) -> RosterCell {
        RosterCell {
            pop: 0,
            men,
            women,
            grams,
            men_normal_g: 68_000,
            women_normal_g: 58_000,
            floor_g: 34_680,
            carry_kcal: 0,
        }
    }

    /// A pop of the shipped rules whose man is 170 cm, 68 kg or `normal` kg at the record's reference, at `grams`.
    fn pop_at(grams: i64, normal_kg: i64) -> (crate::Rules, crate::PopState) {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        let mut pop = place.pops.remove(0);
        pop.genetics.mean[0] = 170_000;
        pop.genetics.mean[1] = normal_kg * 1000;
        pop.genetics.mean[2] = 10_000;
        pop.cell_weights = crate::weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
        pop.cell_weights.childhood = crate::body::ChildhoodRecord::seeded(900, 120);
        pop.cell_weights.grams = grams;
        (rules, pop)
    }

    /// The party's walk and weight, and what it brings home, kept in one test to stay under the harness table cap.
    #[test]
    fn the_party_walks_and_returns_in_whole_numbers() {
        a_party_burns_the_expedition_activity_on_its_weights_and_moves_them_by_the_balance();
        a_party_is_averaged_into_the_pop_by_head_count_and_brings_its_carry();
        a_party_leaves_carrying_nothing_and_a_roster_round_trips();
        the_opened_supply_age_and_the_roster_survive_a_reload();
        planning_a_roster_changes_nothing_and_refuses_what_it_cannot_send();
    }

    fn a_party_burns_the_expedition_activity_on_its_weights_and_moves_them_by_the_balance() {
        let mut rules = crate::fixtures::shipped();
        let oats = rules
            .goods
            .iter()
            .position(|good| good.id == "oats")
            .unwrap();
        rules.goods[oats].kcal = 1000;
        let mut roster = FoodRoster {
            cells: vec![party(2, 1, 68_000)],
            ..FoodRoster::default()
        };
        // A man of 68 kg walks 4,011 kcal a day and a woman of 58 kg 3,323 (the basal and 5 MET for eight hours).
        assert_eq!(
            roster.cells[0].burn(&rules.food_energy),
            Some(2 * 4011 + 3323)
        );
        assert_eq!(roster.burn(&rules.food_energy), Some(11_345));
        // Fed 5,000 of the 11,345 kcal, the party is 6,345 short: over its 194,000 g of normal weight the man loses 288 g,
        // worth 6,327 kcal, and 18 kcal are carried.
        let mut supplies = vec![0; rules.goods.len()];
        supplies[oats] = 5;
        assert_eq!(roster.feed(&rules, &mut supplies), Some(5000));
        assert_eq!(supplies[oats], 0);
        assert_eq!(
            (roster.cells[0].grams, roster.cells[0].carry_kcal),
            (68_000 - 288, -18)
        );
        // Fed in full, the weight does not move and nothing is carried.
        let mut roster = FoodRoster {
            cells: vec![party(2, 1, 68_000)],
            ..FoodRoster::default()
        };
        supplies[oats] = 20;
        assert_eq!(roster.feed(&rules, &mut supplies), Some(11_345));
        assert_eq!(
            (roster.cells[0].grams, roster.cells[0].carry_kcal),
            (68_000, 0)
        );
        // The floor stops a loss: a man at 34,700 g fed nothing never goes below 34,680.
        let mut thin = FoodRoster {
            cells: vec![party(1, 0, 34_700)],
            ..FoodRoster::default()
        };
        let mut none = vec![0; rules.goods.len()];
        assert_eq!(thin.feed(&rules, &mut none), Some(0));
        assert_eq!(thin.cells[0].grams, 34_680);
        assert_eq!(thin.cells[0].carry_kcal, 0);
    }

    fn a_party_is_averaged_into_the_pop_by_head_count_and_brings_its_carry() {
        // CK-538 section 11: 90 people at home at 70,000 g, 10 away whose party reads 80,000 g, and 90 arriving at 60,000 g.
        let (rules, mut home) = pop_at(70_000, 70);
        let (_, mut incoming) = pop_at(60_000, 70);
        incoming.consumption.nutrients.units[0] = 600_000;
        let mut home_counts = [0_u64; 10];
        home_counts[4] = 90;
        let mut arriving = [0_u64; 10];
        arriving[4] = 90;
        let join = crate::population_transfer::Join {
            home: home_counts,
            arrivals: arriving,
        };
        assert!(crate::population_transfer::blend_arrival(
            &rules, &incoming, &mut home, 100, 90, &join
        ));
        // After the arrival the pop is at 65,000 g, and its stores are the head-count mean: 1,000,000 and 600,000.
        assert_eq!(home.cell_weights.grams, 65_000);
        assert_eq!(home.consumption.nutrients.units[0], 800_000);
        // The party returns, 10 people of 80,000 g that left from a man's normal weight of 70,000 g.
        let mut away = party(10, 0, 80_000);
        away.men_normal_g = 70_000;
        away.women_normal_g = 70_000;
        away.carry_kcal = -100;
        let roster = FoodRoster {
            cells: vec![away],
            ..FoodRoster::default()
        };
        home.cell_weights.carry_kcal = -600;
        // A save and a load while it was away, and the pop's store fallen to 400,000 meanwhile.
        home.consumption.nutrients.units[0] = 400_000;
        let stores = home.consumption.nutrients;
        let before = home.cell_weights.clone();
        assert!(roster.merge_home(&rules, 0, &mut home, 180));
        // 180 people at 65,000 g and 10 at 80,000 g average to 65,789 g; the carry is added, and nothing else is touched.
        assert_eq!(home.cell_weights.grams, 65_789);
        assert_eq!(home.cell_weights.carry_kcal, -700);
        assert_eq!(home.consumption.nutrients, stores);
        assert_eq!(home.cell_weights.strength_units, before.strength_units);
        assert_eq!(home.cell_weights.childhood, before.childhood);
        // A pop with nobody at home takes the party's share and keeps its own stores.
        let (_, mut empty) = pop_at(50_000, 70);
        assert!(roster.merge_home(&rules, 0, &mut empty, 0));
        assert_eq!(empty.cell_weights.grams, 80_000);
        assert_eq!(empty.cell_weights.carry_kcal, -100);
    }

    fn a_party_leaves_carrying_nothing_and_a_roster_round_trips() {
        let (rules, mut pop) = pop_at(68_000, 68);
        pop.cell_weights.carry_kcal = -600;
        // The pop carrying -600 sends a party: the pop still carries -600 and the party nothing.
        let cell = roster_cell(&rules, &pop, 3, 4, 2).unwrap();
        assert_eq!((cell.pop, cell.men, cell.women), (3, 4, 2));
        assert_eq!(cell.carry_kcal, 0);
        assert_eq!(cell.grams, 68_000);
        assert_eq!(cell.men_normal_g, 68_000);
        assert_eq!(pop.cell_weights.carry_kcal, -600);
        // A saved roster has no meal carry and loads as saved; a roster with nobody in it is refused.
        let roster = FoodRoster {
            cells: vec![cell],
            pantry_kcal: vec![0; rules.goods.len()],
            ..FoodRoster::default()
        };
        let mut bytes = Vec::new();
        roster.encode(&mut bytes).unwrap();
        assert_eq!(
            FoodRoster::decode(&mut Reader::new(&bytes)).unwrap(),
            roster
        );
        let mut empty = roster.cells[0].clone();
        empty.men = 0;
        empty.women = 0;
        let mut bytes = Vec::new();
        FoodRoster {
            cells: vec![empty],
            ..FoodRoster::default()
        }
        .encode(&mut bytes)
        .unwrap();
        assert!(FoodRoster::decode(&mut Reader::new(&bytes)).is_err());
    }

    fn the_opened_supply_age_and_the_roster_survive_a_reload() {
        let mut rules = crate::fixtures::rules();
        let food = crate::fixtures::good(&rules, "oats");
        rules.goods[food].kcal = 6000;
        rules.goods[food].spoil_ppm = 500_000;
        let key = u32::try_from(food).unwrap();
        let mut walker = party(1, 0, 60_000);
        walker.men_normal_g = 60_000;
        walker.women_normal_g = 60_000;
        walker.floor_g = 0;
        let mut roster = FoodRoster {
            cells: vec![walker],
            ..FoodRoster::default()
        };
        let mut supplies = vec![0; rules.goods.len()];
        supplies[food] = 1;
        roster.supply_spoilage.set(key, 500_000);
        // A man of 60 kg walks 3,652.5 kcal, rounded once to 3,653, so 2,347 kcal of the opened unit are left.
        assert_eq!(roster.feed(&rules, &mut supplies), Some(3653));
        assert_eq!(supplies[food], 0);
        assert_eq!(roster.supply_spoilage.get(key), 0);
        assert_eq!(roster.pantry_kcal[food], 2347);
        assert_eq!(roster.pantry_spoilage.get(key), 2347 * 500_000);
        let mut bytes = Vec::new();
        roster.encode(&mut bytes).unwrap();
        let mut reloaded = FoodRoster::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(reloaded, roster);
        let (supply_loss, pantry_loss) = reloaded.spoil(&rules, &mut supplies).unwrap();
        assert_eq!(supply_loss[food], 0);
        assert_eq!(pantry_loss[food], 2347);
        assert_eq!(reloaded.pantry_kcal[food], 0);
        assert_eq!(reloaded.pantry_spoilage.get(key), 0);
        // The dispatch weights and floor are frozen in the roster: a change at home does not move them.
        let (shipped, mut pop) = pop_at(68_000, 68);
        let cell = roster_cell(&shipped, &pop, 0, 1, 1).unwrap();
        pop.cell_weights.grams = 50_000;
        pop.cell_weights.childhood = crate::body::ChildhoodRecord::seeded(0, 0);
        assert_eq!(
            (cell.grams, cell.men_normal_g, cell.floor_g),
            (68_000, 68_000, 34_680)
        );
        // A roster that names a pop twice is refused on a load, as is one with a pantry that does not fit the goods.
        let twice = FoodRoster {
            cells: vec![cell.clone(), cell],
            ..FoodRoster::default()
        };
        let mut bytes = Vec::new();
        twice.encode(&mut bytes).unwrap();
        assert!(FoodRoster::decode(&mut Reader::new(&bytes)).is_err());
    }

    fn planning_a_roster_changes_nothing_and_refuses_what_it_cannot_send() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 2);
        for pop in &mut place.pops {
            pop.workers = 6;
            pop.dependents = 0;
            pop.cells = crate::population::Population::opening(6, 0, false);
            pop.disease_state = crate::disease::DiseaseStates::default();
        }
        let mut world = crate::fixtures::world(vec![place]);
        crate::fixtures::seed_planning_cells(&mut world);
        let place = world.places.remove(0);
        let before = place.clone();
        let one = planning_roster(&rules, &place, &[(0, 3)]).unwrap();
        assert_eq!((one.cells.len(), one.cells[0].people()), (1, 3));
        let two = planning_roster(&rules, &place, &[(0, 2), (1, 4)]).unwrap();
        assert_eq!(
            two.cells
                .iter()
                .map(|cell| (cell.pop, cell.people()))
                .collect::<Vec<_>>(),
            [(0, 2), (1, 4)]
        );
        // A pop named twice, or more hands than it has, is refused; and nothing was changed.
        assert_eq!(planning_roster(&rules, &place, &[(0, 1), (0, 1)]), None);
        assert_eq!(planning_roster(&rules, &place, &[(0, 99)]), None);
        assert_eq!(place, before);
    }

    #[test]
    fn ck622_departure_and_return_meal_boundaries_and_noon_freshness() {
        let mut rules = crate::fixtures::shipped();
        let fish = crate::fixtures::good(&rules, "white_fish");
        rules.goods[fish].kcal = 1000;
        rules.goods[fish].spoil_ppm = 1_000_000;
        let good = &rules.goods[fish];
        for (left, home, meals) in [
            (9, 17, 0),
            (9, 18, 1),
            (15, 18, 1),
            (18, 18, 0),
            (18, 42, 1),
            (17, 42, 2),
        ] {
            assert_eq!(supper_count(left, home), meals);
        }
        assert_eq!(fresh_supplies_feed(good, 1, 9, 18, 1000), Some(false));
        assert_eq!(fresh_supplies_feed(good, 1, 15, 18, 1000), Some(true));
        assert_eq!(fresh_supplies_feed(good, 0, 18, 18, 1000), Some(true));
    }
}
