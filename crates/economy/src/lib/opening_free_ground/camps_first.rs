//! A place that could boil salt has its camps by need before its buildings pick for good (CK-777, CK-794).
//!
//! What the camps must cut is known only when the buildings have picked. So the place is first divided as every other
//! place is, with no level that burns fuel for its goods, and its camps are placed. Then it is divided again from the state
//! it had before, with those same camp levels standing. Where they leave less than a pan burns, one level more stands with
//! them; if no pan comes of it, the first division is the place's result and that level's ground is nobody's.

use super::{
    BuildingAssignment, CampsByNeed, Carriage, CutLevel, DataError, FreeGround, LandCounts,
    StartDemand, called, camp_kinds, fuel_hands, land_claims, missing_data,
};
use crate::{
    Clothing, Ground, KeptLevels, LaterCamps, Opening, Placing, cheapest_pan, divide_clothed,
    divide_place, has_salt_pans,
    opening_hands::{FreeHands, LevelHands},
    opening_output_of_herds, stands_settled,
};

/// The camps of a place, each with who owns it.
pub(crate) type Camps = Vec<(BuildingAssignment, String)>;

/// One whole division of a place, with its own copy of all that dividing changes.
#[derive(Clone)]
pub(super) struct Division {
    pub(super) land: LandCounts,
    pub(super) sea: u32,
    pub(super) budget: land_claims::LandBudget,
    pub(super) free: FreeGround,
    pub(super) demand: StartDemand,
    pub(super) placings: Vec<Placing>,
    pub(super) camps: Camps,
    /// Whether a camp level more than the homes need stands in it for a pan.
    pub(super) more: bool,
    /// The people whom neither the camps nor a level has.
    pub(super) hands: Option<FreeHands>,
    /// The people of each camp.
    pub(super) fellers: Vec<LevelHands>,
    /// Whether its camps could be given their people only from the kept levels.
    pub(super) refused: bool,
}

impl Division {
    /// The place before its buildings have picked, with the `camps` listed for it.
    pub(super) fn before(
        ground: &Ground,
        demand: &StartDemand,
        camps: Camps,
    ) -> Result<Self, DataError> {
        let budget = ground
            .budget
            .as_deref()
            .ok_or_else(|| missing_data("projection.camps".into(), "missing land budget"))?;
        Ok(Self {
            land: ground.land.clone(),
            sea: ground.sea,
            budget: budget.clone(),
            free: ground.free.clone().unwrap_or_default(),
            demand: demand.clone(),
            placings: Vec::new(),
            camps,
            more: false,
            hands: ground.hands.clone(),
            fellers: Vec::new(),
            refused: false,
        })
    }

    /// Leave `ground` and `demand` as this division has them, and give its buildings' levels and its camps.
    fn stands(self, ground: &mut Ground, demand: &mut StartDemand) -> (Vec<Placing>, Camps) {
        *ground.land = self.land;
        ground.sea = self.sea;
        if let Some(budget) = &mut ground.budget {
            **budget = self.budget;
        }
        ground.free = Some(self.free);
        ground.hands = self.hands;
        *demand = self.demand;
        (self.placings, self.camps)
    }

    /// Divide the place's units among its buildings.
    fn divide(
        &mut self,
        by_need: &CampsByNeed,
        openings: &[Opening],
        kept: Vec<KeptLevels>,
        clothing: Option<(&Clothing, Option<LaterCamps>)>,
    ) -> Result<bool, DataError> {
        let mut ground = Ground {
            land: &mut self.land,
            sea: self.sea,
            budget: Some(&mut self.budget),
            free: Some(std::mem::take(&mut self.free)),
            hands: self.hands.take(),
        };
        let (rules, quality_pm) = (by_need.rules, by_need.quality_pm);
        let placings = if let Some(clothing) = clothing {
            let demand = &mut self.demand;
            divide_clothed(
                rules,
                openings,
                kept,
                &mut ground,
                demand,
                quality_pm,
                clothing,
            )?
        } else {
            let demand = &mut self.demand;
            Some(divide_place(
                rules,
                openings,
                kept,
                &mut ground,
                demand,
                quality_pm,
            )?)
        };
        self.sea = ground.sea;
        self.free = ground.free.take().unwrap_or_default();
        self.hands = ground.hands.take();
        let divided = placings.is_some();
        self.placings = placings.unwrap_or_default();
        Ok(divided)
    }

    /// Whether its clothing leaves the place its food and heat when all its levels are settled.
    fn stands_clothed(
        &mut self,
        by_need: &CampsByNeed,
        openings: &[Opening],
        clothing: (&Clothing, Option<LaterCamps>),
    ) -> Result<bool, DataError> {
        let mut ground = Ground {
            land: &mut self.land,
            sea: self.sea,
            budget: Some(&mut self.budget),
            free: Some(self.free.clone()),
            hands: self.hands.clone(),
        };
        let (rules, quality_pm) = (by_need.rules, by_need.quality_pm);
        let (placings, demand) = (&self.placings, &self.demand);
        stands_settled(
            rules,
            openings,
            placings,
            &mut ground,
            demand,
            quality_pm,
            clothing,
        )
    }

    /// Whether its kept levels have all the people at work that they have in the `first`.
    fn keeps_the_hands_of(&self, first: &Self, openings: &[Opening]) -> bool {
        let mut buildings = self.placings.iter().zip(&first.placings).zip(openings);
        buildings.all(|((now, first), opening)| now.keeps_the_hands_of(first, opening.building))
    }

    /// Whether this second division is the place's result, and not the first, whole: its levels give the year's fuel, with
    /// what its pans burn, a camp level more stands only for a pan that was placed, and no kept level lost its people to a camp.
    pub(super) fn is_the_result(&self, openings: &[Opening]) -> bool {
        let mut placed = self.placings.iter().zip(openings);
        !self.refused
            && self.demand.fuel_lacking() == 0
            && (!self.more || placed.any(|(placing, opening)| placing.has_a_pan(opening.building)))
    }
}

impl CampsByNeed<'_> {
    /// Divide a place's units among its buildings, twice where its camps come first. It gives the buildings' levels, the
    /// place's camps, and whether those by need stand among them already. Its clothing goes before extra fields where the place keeps its
    /// food and heat with it (CK-816). `camps` are those listed for the place, and the
    /// owner of its camps by need, if it can have any; `land` is its own as the map has it.
    pub(crate) fn divide(
        &self,
        openings: &[Opening],
        (kept, clothing): (Vec<KeptLevels>, Option<&Clothing>),
        (camps, owner): (Camps, Option<&str>),
        land: &LandCounts,
        ground: &mut Ground,
        demand: &mut StartDemand,
    ) -> Result<(Vec<Placing>, Camps, bool), DataError> {
        if let Some(owner) = owner
            && Self::come_first(openings, land)
        {
            let place = Division::before(ground, demand, camps.clone())?;
            if let Some(first) = self.first(&place, openings, &kept, owner)? {
                let result =
                    self.second_or_first(place, first, openings, kept, (owner, land), clothing)?;
                let (placings, camps) = result.stands(ground, demand);
                return Ok((placings, camps, true));
            }
        }
        if let Some(clothing) = clothing {
            let later = owner.map(|owner| LaterCamps {
                by_need: self,
                owner,
                camps: &camps,
            });
            let mut place = Division::before(ground, demand, camps.clone())?;
            place.demand.allow_salt_pans();
            let clothing = (clothing, later);
            if place.divide(self, openings, kept.clone(), Some(clothing))?
                && place.stands_clothed(self, openings, clothing)?
            {
                let (placings, camps) = place.stands(ground, demand);
                return Ok((placings, camps, false));
            }
        }
        demand.allow_salt_pans();
        let placings = divide_place(self.rules, openings, kept, ground, demand, self.quality_pm)?;
        Ok((placings, camps, false))
    }

    /// Whether a place on `land` that may have camps by need is divided with them standing: a building of it could have a
    /// level that burns only fuel.
    pub(super) fn come_first(openings: &[Opening], land: &LandCounts) -> bool {
        openings
            .iter()
            .any(|opening| has_salt_pans(opening.building, land))
    }

    /// The second division of a place whose camps come first, with its clothing where that leaves it its food and heat, and else without.
    /// Where the second one does not hold, it is the `first`.
    fn second_or_first(
        &self,
        place: Division,
        first: Division,
        openings: &[Opening],
        kept: Vec<KeptLevels>,
        (owner, land): (&str, &LandCounts),
        clothing: Option<&Clothing>,
    ) -> Result<Division, DataError> {
        if let Some(clothing) = clothing {
            let (place, kept) = (place.clone(), kept.clone());
            let clothed = Some(clothing);
            let second = self.second(place, &first, openings, kept, (owner, land), clothed)?;
            if let Some(mut second) = second {
                if !second.is_the_result(openings) {
                    return Ok(first);
                }
                if second.stands_clothed(self, openings, (clothing, None))? {
                    return Ok(second);
                }
            }
        }
        let second = self.second(place, &first, openings, kept, (owner, land), None)?;
        Ok(second
            .filter(|second| second.is_the_result(openings))
            .unwrap_or(first))
    }

    /// The two divisions of a place whose camps come first: without pans, and with pans beside the camps of the first. None
    /// where the first has no camp level by need.
    #[cfg(test)]
    pub(super) fn divide_twice(
        &self,
        place: Division,
        openings: &[Opening],
        kept: Vec<KeptLevels>,
        owner: &str,
        land: &LandCounts,
    ) -> Result<Option<(Division, Division)>, DataError> {
        let Some(first) = self.first(&place, openings, &kept, owner)? else {
            return Ok(None);
        };
        let second = self.second(place, &first, openings, kept, (owner, land), None)?;
        Ok(second.map(|second| (first, second)))
    }

    /// The division with the camps of the `first` standing. None where it was to have clothing and cannot.
    fn second(
        &self,
        place: Division,
        first: &Division,
        openings: &[Opening],
        kept: Vec<KeptLevels>,
        (owner, land): (&str, &LandCounts),
        clothing: Option<&Clothing>,
    ) -> Result<Option<Division>, DataError> {
        let had = Self::levels_of(&place.camps, owner);
        let mut second = self.stand(place, &first.camps, owner)?;
        if let Some(level) = self.level_more(first, openings, land)? {
            self.stand_more(&mut second, level, owner)?;
        }
        let clothing = clothing.map(|clothing| (clothing, None));
        if !second.divide(self, openings, kept, clothing)? {
            return Ok(None);
        }
        let [fuel, containers] = second.demand.held_shares(self.rules);
        if let Some((camp, _)) = second.camps.iter_mut().find(|(_, of)| of == owner)
            && camp.level_records.len() > had
        {
            self.call_hands(camp, had, |places| {
                Some(fuel_hands(places, fuel)?.max(fuel_hands(places, containers)?))
            })?;
        }
        let called = second.placings.clone();
        second.refused = !second.keeps_the_hands_of(first, openings)
            || !self.call_from_the_picks(&mut second, openings)?;
        self.keep_with_fewer(&mut second, &called, openings)?;
        second.demand.credit_held(self.rules);
        Ok(Some(second))
    }

    /// Count the food work of `place` anew where its keeping levels stand and a level lost people to a camp since the levels were as
    /// `before` (CK-775).
    fn keep_with_fewer(
        &self,
        place: &mut Division,
        before: &[Placing],
        openings: &[Opening],
    ) -> Result<(), DataError> {
        if !place.demand.keeps() {
            return Ok(());
        }
        for (index, (opening, (now, before))) in openings
            .iter()
            .zip(place.placings.iter().zip(before))
            .enumerate()
        {
            if now.levels().hands == before.levels().hands {
                continue;
            }
            let make = |placing: &Placing| {
                opening_output_of_herds(
                    self.rules,
                    opening.building,
                    (&placing.levels().records, Some(&placing.levels().hands)),
                    None,
                    opening.culture.as_deref(),
                    opening.calendar,
                    self.quality_pm,
                )
            };
            let (had, has) = (make(before)?, make(now)?);
            place.demand.turn_to(index);
            let makes = (&had, &has);
            place
                .demand
                .end_building(self.rules, opening.building, now.levels(), makes);
        }
        Ok(())
    }

    /// Give the camps the people that they call when the buildings of `place` have picked: those still free, and then one after another
    /// from the last picks (CK-815). Returns whether no kept level would have to give one.
    pub(super) fn call_from_the_picks(
        &self,
        place: &mut Division,
        openings: &[Opening],
    ) -> Result<bool, DataError> {
        let Some(free) = &mut place.hands else {
            return Ok(true);
        };
        for fellers in place.fellers.drain(..) {
            free.give_back(fellers);
        }
        let (_, method) = self.camp()?;
        for (camp, _) in &place.camps {
            for job in &method.jobs {
                let (called, kinds) = (called(camp, job), &camp_kinds(job));
                for _ in free.take(kinds, called).filled..called {
                    let mut buildings = place.placings.iter_mut().zip(openings).rev();
                    if buildings.any(|(placing, of)| placing.give_one(of.building, kinds)) {
                        continue;
                    }
                    if place
                        .placings
                        .iter()
                        .any(|placing| placing.keeps_one(kinds))
                    {
                        return Ok(false);
                    }
                    break;
                }
            }
        }
        Ok(true)
    }

    /// The camp level that would give the `first` division's place the fuel of a pan: none where its year is not met, where
    /// it has a pan's fuel to spare already, or where no whole level can be claimed on what that division left.
    pub(super) fn level_more(
        &self,
        first: &Division,
        openings: &[Opening],
        land: &LandCounts,
    ) -> Result<Option<CutLevel>, DataError> {
        let mut cheapest: Option<u128> = None;
        for opening in openings {
            let pan = cheapest_pan(self.rules, opening.building, land)?;
            cheapest = cheapest.into_iter().chain(pan).min();
        }
        let (Some(pan), Some(spare)) = (cheapest, first.demand.fuel_to_spare()) else {
            return Ok(None);
        };
        if spare >= pan {
            return Ok(None);
        }
        let (_, method) = self.camp()?;
        let Some(level) = first.free.level(method, &first.budget) else {
            return Ok(None);
        };
        let output = self.output(level.carriage.factor_pm)?;
        Ok((StartDemand::fuel_credit(self.rules, &output) > 0).then_some(level))
    }

    /// Let the `level` more stand in the `place` with the camps by need.
    fn stand_more(
        &self,
        place: &mut Division,
        level: CutLevel,
        owner: &str,
    ) -> Result<(), DataError> {
        let (_, method) = self.camp()?;
        place.free.take(method, &level, &mut place.budget)?;
        place.demand.hold(self.output(level.carriage.factor_pm)?);
        if let Some((camp, _)) = place.camps.iter_mut().find(|(_, of)| of == owner) {
            self.add_level(camp, level)?;
            self.sum_up(camp)?;
        }
        place.more = true;
        Ok(())
    }

    /// The division as every other place has it, without pans and without clothing. None where it has no camp level by need.
    fn first(
        &self,
        place: &Division,
        openings: &[Opening],
        kept: &[KeptLevels],
        owner: &str,
    ) -> Result<Option<Division>, DataError> {
        let had = Self::levels_of(&place.camps, owner);
        let mut place = place.clone();
        place.divide(self, openings, kept.to_vec(), None)?;
        place.camps = self.place_for(
            owner,
            place.camps,
            &mut place.free,
            &mut place.budget,
            &mut place.demand,
        )?;
        Ok((Self::levels_of(&place.camps, owner) != had).then_some(place))
    }

    /// How many levels the camp of `owner` has among `camps`.
    fn levels_of(camps: &Camps, owner: &str) -> usize {
        camps
            .iter()
            .find(|(_, of)| of == owner)
            .map_or(0, |(camp, _)| camp.level_records.len())
    }

    /// The `place` with the `camps` of the first division standing, and the pans allowed, before its buildings pick. The
    /// wood of the levels added by need is held beside the needs until all have picked, so every pick but that of a pan
    /// reads what it reads in the first.
    pub(super) fn stand(
        &self,
        mut place: Division,
        camps: &Camps,
        owner: &str,
    ) -> Result<Division, DataError> {
        let (_, method) = self.camp()?;
        let whole = u64::from(method.cells_per_level.unwrap_or(0));
        let had = Self::levels_of(&place.camps, owner);
        for (camp, _) in camps.iter().filter(|(_, of)| of == owner) {
            for record in camp.level_records.iter().skip(had) {
                let claim = record.ore_claim.clone();
                let level = CutLevel {
                    own_cells: claim.as_ref().map_or(whole, |claim| claim.local_pm / 1000),
                    claim,
                    carriage: Carriage {
                        factor_pm: record.ore_factor_pm,
                        weight_pm: record.weight_pm,
                    },
                    boat: record.boat,
                };
                place.free.take(method, &level, &mut place.budget)?;
                place.demand.hold(self.output(record.ore_factor_pm)?);
            }
        }
        place.camps.clone_from(camps);
        (place.hands, place.fellers) = self.beside(camps)?;
        place.demand.allow_salt_pans();
        Ok(place)
    }
}
