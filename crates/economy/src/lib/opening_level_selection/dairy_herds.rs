//! More cattle herds at the opening: a place keeps herds up to its dairy share, each with its milkers, and never at
//! the cost of bread (CK-715).

use super::{
    BuildingAssignment, Candidate, Crew, DataError, Ground, HerdLevel, KeptLevels, Levels, Opening,
    Placing, Rules, Site, StartDemand, budget_copy, buildings_for_choosing, divide_place,
    herd_ground,
    kept_hands::{can_staff, staff_kept},
    opening_output_of_herds, openings_with, shearing_method,
};
use crate::{
    PopState,
    opening_population::demesne_household_heads,
    start_formulas::{Division, YEAR_KCAL},
};

/// What the people of a place need in a year, in kcal.
pub(crate) struct PlaceNeed {
    /// The dairy entry of every household's diet.
    pub(crate) dairy: u128,
    /// All the food of the households the levels are placed for and of the seat's nobles.
    pub(crate) food: u128,
}

impl PlaceNeed {
    /// The need of `pops`, the households counted when the levels are placed, and of a seat's `nobles`. The nobles count
    /// for food alone.
    pub(crate) fn of(rules: &Rules, pops: &[PopState], nobles: u64) -> Self {
        let year = |pop: &PopState| {
            (u128::from(pop.workers) + u128::from(pop.dependents)).saturating_mul(YEAR_KCAL)
        };
        let dairy = |pop: &PopState| {
            let share = rules
                .diet_profiles
                .get(&pop.kind)
                .and_then(|profile| profile.get("dairy"))
                .copied()
                .unwrap_or(0);
            year(pop) * u128::from(share) / 1000
        };
        Self {
            dairy: pops.iter().map(dairy).sum(),
            food: pops.iter().map(year).sum::<u128>() + u128::from(nobles) * YEAR_KCAL,
        }
    }
}

/// The heads of each kind of animal that a placed building opens with.
pub(crate) type HerdsOf<'a> =
    dyn Fn(&Opening, &BuildingAssignment) -> Result<Vec<u64>, DataError> + 'a;

/// The kept levels of a place with milkers for its cattle herds, and then more herds while its milk is under its dairy
/// share, each only where the place's bread allows. `ground` and `demand` are read and left as they are.
/// `herds` gives the heads the bread test counts, those the opening draws.
#[expect(
    clippy::too_many_arguments,
    reason = "The step reads the whole place that the first placing reads."
)]
pub(crate) fn with_dairy_herds(
    rules: &Rules,
    openings: &[Opening],
    ground: &Ground,
    demand: &StartDemand,
    quality_pm: &crate::FarmlandQuality,
    need: &PlaceNeed,
    herds: &HerdsOf,
    mut kept: Vec<KeptLevels>,
) -> Result<Vec<KeptLevels>, DataError> {
    let choosing = buildings_for_choosing(rules, openings);
    let openings = &openings_with(openings, &choosing)[..];
    let place = Place {
        rules,
        openings,
        ground,
        demand,
        quality_pm,
        need,
        herds,
    };
    let mut last = None;
    let mut refused = vec![false; openings.len()];
    for (index, opening) in openings.iter().enumerate() {
        while let Some((herd, milking)) = next_milkers(rules, opening, &kept[index]) {
            let mut with = kept.clone();
            with[index].herds[herd].companions.push(milking);
            let free = ground.hands.as_ref();
            let staffed = can_staff(openings, (&kept, &with), (index, herd), free).is_some();
            if !staffed || !place.allows(&kept, &with, &mut last)? {
                refused[index] = true;
                break;
            }
            kept = with;
        }
    }
    let mut land = ground.land.clone();
    let mut budget = budget_copy(ground);
    let mut own = Ground {
        land: &mut land,
        sea: ground.sea,
        budget: budget.as_mut(),
        free: None,
        hands: None,
    };
    let mut herds = Herds::begin(&place, kept, refused, last, &mut own)?;
    let free = openings
        .iter()
        .zip(&herds.placings)
        .map(|(opening, placing)| u128::from(placing.free_units(opening)))
        .collect::<Vec<_>>();
    // Each building in turn takes its part of what is lacking, by its free units, and never more.
    for index in 0..openings.len() {
        let after = free[index..].iter().sum::<u128>();
        if after == 0 {
            continue;
        }
        let lacking = need.dairy.saturating_sub(herds.milk.iter().sum());
        let part = herds.milk[index] + lacking * free[index] / after;
        while herds.one_more(&place, &mut own, index, Some(part))? {}
    }
    // What is still lacking goes to the building with the most free units.
    let mut order = (0..openings.len()).collect::<Vec<_>>();
    order.sort_by_key(|index| std::cmp::Reverse(free[*index]));
    for index in order {
        while herds.one_more(&place, &mut own, index, None)? {}
    }
    Ok(herds.kept)
}

/// The next kept cattle herd of a building that gets a milking level, in the order the herds were placed, and the method:
/// none when it has as many as herds or no unit is left. A milking level it has already counts, whatever herd it came
/// with.
fn next_milkers(rules: &Rules, opening: &Opening, kept: &KeptLevels) -> Option<(usize, usize)> {
    let methods = &opening.building.methods;
    let milking = milking_method(rules, opening.building, opening.culture.as_deref())?;
    let size = |method: usize| methods[method].size_units;
    let shearers = shearing_method(opening.building).filter(|_| kept.shearing);
    let levels = || {
        kept.herds
            .iter()
            .flat_map(|level| std::iter::once(&level.method).chain(&level.companions))
            .copied()
    };
    let used = levels()
        .chain(opening.reserved_horse)
        .chain(shearers)
        .map(size)
        .sum::<u32>();
    let cattle = |level: &HerdLevel| methods[level.method].herding.as_deref() == Some("cattle");
    let herds = kept.herds.iter().filter(|level| cattle(level)).count();
    let pairs = levels().filter(|method| *method == milking).count();
    if pairs >= herds || used + size(milking) > opening.units {
        return None;
    }
    let herd = kept
        .herds
        .iter()
        .position(|level| cattle(level) && !level.companions.contains(&milking))?;
    Some((herd, milking))
}

/// The milking method of a building whose people milk cattle.
fn milking_method(
    rules: &Rules,
    building: &crate::BuildingType,
    culture: Option<&str>,
) -> Option<usize> {
    if !culture.is_some_and(|culture| rules.peoples.milks(culture, "cattle")) {
        return None;
    }
    building
        .methods
        .iter()
        .position(|method| method.id == "milking")
}

/// The dairy that `levels` make in a year by the opening's projection, in kcal.
pub(crate) fn milk_of(site: &Site, levels: &Levels) -> Result<u128, DataError> {
    let Some(culture) = site.culture else {
        return Ok(0);
    };
    let made = levels.project(site.rules, site.building, culture, site.calendar)?;
    let mut milk = 0_u128;
    for (good, units) in site.rules.goods.iter().zip(made) {
        if good.tags.iter().any(|tag| tag == "dairy") {
            let units = u64::try_from(units.to_integer())
                .map_err(|_| crate::missing_data("projection".into(), "dairy overflow"))?;
            milk += u128::from(units) * u128::from(good.kcal);
        }
    }
    Ok(milk)
}

/// A place whose herds are chosen.
struct Place<'a> {
    rules: &'a Rules,
    openings: &'a [Opening<'a>],
    ground: &'a Ground<'a>,
    demand: &'a StartDemand,
    quality_pm: &'a crate::FarmlandQuality,
    need: &'a PlaceNeed,
    herds: &'a HerdsOf<'a>,
}

impl Place<'_> {
    /// The division of the whole place with `kept`, made on copies: what its people can eat of its food with the herds
    /// it opens with, and what they need, the labourers that its demesne's levels ask for among them.
    fn division(&self, kept: &[KeptLevels]) -> Result<Division, DataError> {
        let mut land = self.ground.land.clone();
        let mut budget = budget_copy(self.ground);
        let mut ground = Ground {
            land: &mut land,
            sea: self.ground.sea,
            budget: budget.as_mut(),
            free: self.ground.free.clone(),
            hands: self.ground.hands.clone(),
        };
        let placings = divide_place(
            self.rules,
            self.openings,
            kept.to_vec(),
            &mut ground,
            &mut self.demand.clone(),
            self.quality_pm,
        )?;
        let mut made = vec![0_u128; self.rules.goods.len()];
        let mut need = self.need.food;
        for (opening, placing) in self.openings.iter().zip(placings) {
            let placed = placing.finish(&opening.site(self.rules, self.quality_pm))?;
            for (id, units) in opening_output_of_herds(
                self.rules,
                opening.building,
                (&placed.level_records, Some(&placed.hands)),
                Some(&(self.herds)(opening, &placed)?),
                opening.culture.as_deref(),
                opening.calendar,
                self.quality_pm,
            )? {
                if let Some(good) = self.rules.goods.iter().position(|good| good.id == id) {
                    made[good] += u128::from(units);
                }
            }
            if opening.kind == "demesne" {
                let heads =
                    demesne_household_heads(self.rules, opening.building, &placed.method_levels)?;
                need += u128::from(heads) * YEAR_KCAL;
            }
        }
        Division::of(self.rules, &made, need)
    }

    /// The bread test: whether the place may go from the levels `kept` to `with`. `last` is the division of `kept` if it
    /// is known, and then that of the levels that stand.
    fn allows(
        &self,
        kept: &[KeptLevels],
        with: &[KeptLevels],
        last: &mut Option<Division>,
    ) -> Result<bool, DataError> {
        let before = match *last {
            Some(last) => last,
            None => self.division(kept)?,
        };
        let division = self.division(with)?;
        let allowed = division.follows(before);
        *last = Some(if allowed { division } else { before });
        Ok(allowed)
    }
}

/// The herds while they are chosen: the kept levels alone, each building's milk, and the last division kept.
struct Herds {
    kept: Vec<KeptLevels>,
    placings: Vec<Placing>,
    milk: Vec<u128>,
    /// A building that found no candidate or had milkers or a herd refused takes no more.
    ended: Vec<bool>,
    last: Option<Division>,
}

impl Herds {
    fn begin(
        place: &Place,
        kept: Vec<KeptLevels>,
        ended: Vec<bool>,
        last: Option<Division>,
        own: &mut Ground,
    ) -> Result<Self, DataError> {
        let mut demand = place.demand.clone();
        let (mut placings, mut milk) = (Vec::new(), Vec::new());
        let hands = staff_kept(place.openings, &kept, place.ground.hands.as_ref());
        for (opening, (kept, hands)) in place.openings.iter().zip(kept.iter().zip(hands)) {
            let site = opening.site(place.rules, place.quality_pm);
            let mut placing = Placing::new(&site, opening.units, own, opening.reserved_horse)?;
            placing.place_kept(&site, (kept.clone(), hands), own, &mut demand)?;
            milk.push(milk_of(&site, &placing.levels)?);
            placings.push(placing);
        }
        Ok(Self {
            kept,
            placings,
            milk,
            ended,
            last,
        })
    }

    /// Give building `index` its next herd, if the place is under its dairy share, the building's milk stays within
    /// `part` and the bread test keeps the herd. Returns whether it did.
    fn one_more(
        &mut self,
        place: &Place,
        own: &mut Ground,
        index: usize,
        part: Option<u128>,
    ) -> Result<bool, DataError> {
        if self.ended[index] || self.milk.iter().sum::<u128>() >= place.need.dairy {
            return Ok(false);
        }
        let opening = &place.openings[index];
        let site = opening.site(place.rules, place.quality_pm);
        let Some(level) = self.placings[index].next_dairy_herd(&site, opening.units, own) else {
            self.ended[index] = true;
            return Ok(false);
        };
        let mut kept = self.kept.clone();
        kept[index].herds.push(level.clone());
        let herd = kept[index].herds.len() - 1;
        let free = place.ground.hands.as_ref();
        let new = (index, herd);
        let Some(hands) = can_staff(place.openings, (&self.kept, &kept), new, free) else {
            self.ended[index] = true;
            return Ok(false);
        };
        let mut with = self.placings[index].clone();
        let mut land = own.land.clone();
        let mut budget = budget_copy(own);
        let mut ground = Ground {
            land: &mut land,
            sea: own.sea,
            budget: budget.as_mut(),
            free: None,
            hands: None,
        };
        with.place(
            &site,
            Candidate {
                index: level.method,
                terrain: level.ground,
                output: Vec::new(),
                removed: Vec::new(),
                accompanies: level.companions,
                cut: None,
                burnt: None,
                keeps: None,
                crew: Crew {
                    hands,
                    without: Vec::new(),
                },
            },
            &mut ground,
        )?;
        let milk = milk_of(&site, &with.levels)?;
        if part.is_some_and(|part| milk > part) {
            return Ok(false);
        }
        if !place.allows(&self.kept, &kept, &mut self.last)? {
            self.ended[index] = true;
            return Ok(false);
        }
        self.kept = kept;
        self.milk[index] = milk;
        self.placings[index] = with;
        *own.land = land;
        if let (Some(own), Some(budget)) = (own.budget.as_deref_mut(), budget) {
            *own = budget;
        }
        Ok(true)
    }
}

impl Placing {
    /// The next cattle herd of a building beside its levels, with milkers of its own: none without room for both or
    /// without land. It brings no butcher: it is chosen for its milk (CK-724).
    pub(crate) fn next_dairy_herd(
        &self,
        site: &Site,
        units: u32,
        ground: &Ground,
    ) -> Option<HerdLevel> {
        let (rules, building) = (site.rules, site.building);
        let (Some(milking), Some(budget)) = (
            milking_method(rules, building, site.culture),
            ground.budget.as_deref(),
        ) else {
            return None;
        };
        let method = building
            .methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))?;
        let units_of = |method: usize| building.methods[method].size_units;
        if self.used_units + units_of(method) + units_of(milking) > units {
            return None;
        }
        let terrain = herd_ground(rules, &building.methods[method], "cattle", budget)?;
        Some(HerdLevel {
            method,
            ground: Some(terrain),
            companions: vec![milking],
        })
    }
}

#[cfg(test)]
#[path = "dairy_herds_tests.rs"]
mod tests;
