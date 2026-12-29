//! What the start cuts beyond a place's own land: lumber camps by need, and turf on free bog (CK-735); and what islanders cut
//! across the water, each level with its boat (CK-740).
//!
//! The need that counts is one year's fuel of the people the start counts when it places levels, less what the levels
//! placed so far are credited with. It is never the target that a raise has lifted.

use std::collections::{BTreeMap, BTreeSet};

use super::opening_level_selection::{direct_output, opening_level};
use super::{
    BuildingAssignment, BuildingType, DataError, LandCounts, LevelOutput, Method, PopState, Rules,
    StartDemand, derive_level_sums, land_claims, missing_data, opening_output_for_records,
    seasonal_accounts,
};
use crate::opening_hands::{FreeHands, LevelHands};
use crate::ore_claims::SavedOreClaim;
use crate::ore_claims::across_water::{Carriage, CutLevel, CutReach};
use crate::ore_claims::free_ground::CutGround;

#[path = "opening_free_ground/camps_first.rs"]
mod camps_first;
pub(crate) use camps_first::Camps;

/// The forest and bog that nobody holds when a place's turn comes. A look ahead works on a copy.
#[derive(Clone, Debug, Default)]
pub(super) struct FreeGround {
    /// What a level of each method of the rules that cuts may take, by the method's own figures.
    reaches: Vec<(CutGround, Method, CutReach)>,
    /// The fuel that camps by need could give the place, as reckoned before its buildings are filled.
    pub(super) wood_in_reach: u128,
}

/// A yearly amount at a level's factor.
pub(super) fn carried(units: u128, factor_pm: u16) -> u128 {
    units.saturating_mul(u128::from(factor_pm)) / 1000
}

impl FreeGround {
    /// The free ground in a place's reach, without the cells that places before it hold.
    pub(super) fn of(rules: &Rules, land: &LandCounts, held: &BTreeSet<u32>) -> Self {
        let mut free = Self::default();
        let Some(place) = land.ore_reach.as_ref() else {
            return free;
        };
        for method in rules.buildings.iter().flat_map(|kind| &kind.methods) {
            if free.reach(method).is_some() {
                continue;
            }
            let Some(((ground, _), mut reach)) = rules
                .outside_ground
                .reach_of(method)
                .zip(CutReach::of(rules, place, method))
            else {
                continue;
            };
            reach.without(|cell| held.contains(&cell));
            free.reaches.push((ground, method.clone(), reach));
        }
        free
    }

    /// What a level of `method` may take. Two methods that need and make the same on the same ground reach the same.
    fn reach(&self, method: &Method) -> Option<&CutReach> {
        self.reaches
            .iter()
            .find(|(_, known, _)| {
                known.resource == method.resource
                    && known.cells_per_level == method.cells_per_level
                    && known.annual_output == method.annual_output
                    && known.byproducts == method.byproducts
                    && known.jobs == method.jobs
            })
            .map(|(_, _, reach)| reach)
    }

    /// The kinds of free ground left in reach.
    pub(super) fn left(&self) -> Vec<&'static str> {
        [("forest", CutGround::Forest), ("bog", CutGround::Bog)]
            .into_iter()
            .filter(|(_, kind)| {
                self.reaches
                    .iter()
                    .any(|(ground, _, reach)| ground == kind && reach.any_free())
            })
            .map(|(name, _)| name)
            .collect()
    }

    /// The cells of one more level of `method`, and its boat: the place's own as far as its budget holds, then the nearest free
    /// ones.
    pub(super) fn level(
        &self,
        method: &Method,
        budget: &land_claims::LandBudget,
    ) -> Option<CutLevel> {
        self.reach(method)?.level(|own| {
            budget
                .terrains
                .get(&method.resource)
                .is_some_and(|claim| claim.can_extract(own))
        })
    }

    /// Nobody else can have these cells any more.
    pub(super) fn hold(&mut self, claim: &SavedOreClaim) {
        for (_, _, reach) in &mut self.reaches {
            reach.without(|cell| claim.cells.contains(&cell));
        }
    }

    pub(super) fn take(
        &mut self,
        method: &Method,
        level: &CutLevel,
        budget: &mut land_claims::LandBudget,
    ) -> Result<(), DataError> {
        if level.own_cells > 0 {
            budget.claim_extraction(&method.resource, level.own_cells)?;
        }
        if let Some(claim) = &level.claim {
            self.hold(claim);
        }
        Ok(())
    }
}

/// A level wholly on the place's own ground, which the caller finds room for: as it always was, but where that ground lies across
/// the water it holds a boat and makes no more than the crossing allows. None where no boat reaches it.
pub(super) fn own_level(rules: &Rules, land: &LandCounts, method: &Method) -> Option<CutLevel> {
    let across = land
        .ore_reach
        .as_ref()
        .and_then(|place| CutReach::own(rules, place, method));
    match across {
        Some(reach) => reach.level(|_| true),
        None => Some(CutLevel {
            own_cells: u64::from(method.cells_per_level.unwrap_or(0)),
            claim: None,
            carriage: Carriage::FULL,
            boat: None,
        }),
    }
}

/// Who would own a camp by need: the place's peasants, or without any its clergy, or else its nobles. None where
/// nobody owns it or nobody could fell, with nobody of working age whom the camp's jobs name or who could become a labourer for them.
pub(super) fn camp_owner(rules: &Rules, pops: &[PopState], nobles: u64) -> Option<&'static str> {
    let any = |kind: &str| {
        pops.iter()
            .any(|pop| pop.kind == kind && pop.workers + pop.dependents > 0)
    };
    let camp = rules
        .buildings
        .iter()
        .find(|item| item.id == "lumber_camp")?;
    let jobs = &camp.methods.first()?.jobs;
    let fells = pops
        .iter()
        .filter(|pop| pop.workers > 0)
        .any(|pop| jobs.iter().any(|job| camp_kinds(job).contains(&pop.kind)));
    if !fells {
        None
    } else if any("peasant") {
        Some("peasant")
    } else if any("clergy") {
        Some("religious")
    } else {
        (nobles > 0).then_some("noble")
    }
}

/// How many of the `places` that camps by need add must be filled for what was `lacking`, when all of them are
/// credited with `credit`: at most all.
fn fuel_hands(places: u64, (lacking, credit): (u128, u128)) -> Option<u64> {
    let hands = u128::from(places).checked_mul(lacking)?;
    u64::try_from(hands.div_ceil(credit.max(1)).min(u128::from(places))).ok()
}

/// The people a standing `camp` calls to a job: its fuel hands, which have those of its listed levels in them, or else its places.
fn called(camp: &BuildingAssignment, job: &crate::ProductionJob) -> u64 {
    camp.fuel_hands.get(&job.id).copied().unwrap_or_else(|| {
        let records = camp.level_records.iter();
        records.map(|record| record.places_of(job.places)).sum()
    })
}

/// Whom a camp may call to a job, the first first. Where labourers have it, peasants become labourers for it and go before them, as the
/// real camp has its peasants kept for it. No other count of the place's people turns a peasant into a labourer.
fn camp_kinds(job: &crate::ProductionJob) -> Vec<String> {
    let becomes = job.newcomers_become() == Some("labourer");
    let newcomers = becomes.then(|| "peasant".to_owned());
    newcomers.into_iter().chain(job.pop_types.clone()).collect()
}

/// A place's levels of woodcutting by need.
pub(super) struct CampsByNeed<'a> {
    pub(super) rules: &'a Rules,
    pub(super) quality_pm: &'a crate::FarmlandQuality,
    pub(super) calendar: (u16, u8),
    /// All the people of the place, before its camps have any (CK-815).
    pub(super) people: Option<FreeHands>,
}

impl CampsByNeed<'_> {
    /// Who is left of the place's people for its buildings when its standing `camps` have theirs, and the people of each camp.
    pub(super) fn beside(
        &self,
        camps: &Camps,
    ) -> Result<(Option<FreeHands>, Vec<LevelHands>), DataError> {
        let Some(mut free) = self.people.clone() else {
            return Ok((None, Vec::new()));
        };
        let mut taken = Vec::with_capacity(camps.len());
        for (camp, _) in camps {
            let (_, method) = self.camp()?;
            let jobs = method.jobs.iter();
            let jobs = jobs.map(|job| free.take(&camp_kinds(job), called(camp, job)));
            taken.push(LevelHands {
                jobs: jobs.collect(),
            });
        }
        Ok((Some(free), taken))
    }

    fn camp(&self) -> Result<(&BuildingType, &Method), DataError> {
        self.rules
            .buildings
            .iter()
            .find(|item| item.id == "lumber_camp")
            .and_then(|camp| Some((camp, camp.methods.first()?)))
            .ok_or_else(|| missing_data("buildings.lumber_camp".into(), "definition is missing"))
    }

    /// What the start credits one level with: its yearly output at its factor.
    fn output(&self, factor_pm: u16) -> Result<LevelOutput, DataError> {
        let (camp, method) = self.camp()?;
        let mut output = direct_output(
            self.rules,
            camp,
            method,
            Some(&method.resource),
            self.quality_pm,
        )?;
        for (_, units) in &mut output {
            *units = carried(*units, factor_pm);
        }
        Ok(output)
    }

    /// The fuel of the levels that could make their claims now, one after another, up to `lacking`. It claims nothing.
    pub(super) fn wood_in_reach(
        &self,
        free: &FreeGround,
        budget: &land_claims::LandBudget,
        lacking: u128,
    ) -> Result<u128, DataError> {
        if lacking == 0 {
            return Ok(0);
        }
        let (_, method) = self.camp()?;
        let (mut free, mut budget) = (free.clone(), budget.clone());
        let mut wood = 0_u128;
        while wood < lacking {
            let Some(level) = free.level(method, &budget) else {
                break;
            };
            free.take(method, &level, &mut budget)?;
            let credit =
                StartDemand::fuel_credit(self.rules, &self.output(level.carriage.factor_pm)?);
            if credit == 0 {
                break;
            }
            wood = wood.saturating_add(credit);
        }
        Ok(wood)
    }

    /// Where among `camps` the camp of `owner` stands that camps by need are added to, or is to stand.
    fn standing(camps: &Camps, owner: &str) -> usize {
        camps
            .iter()
            .position(|(_, listed)| listed == owner)
            .unwrap_or(camps.len())
    }

    /// Place the camps by need of `owner` among the place's `camps`.
    pub(super) fn place_for(
        &self,
        owner: &str,
        mut camps: Camps,
        free: &mut FreeGround,
        budget: &mut land_claims::LandBudget,
        demand: &mut StartDemand,
    ) -> Result<Camps, DataError> {
        let mut later = camps.split_off(Self::standing(&camps, owner)).into_iter();
        let camp = later.next().map(|(camp, _)| camp);
        if let Some(camp) = self.place(camp, free, budget, demand)? {
            camps.push((camp, owner.to_owned()));
        }
        camps.extend(later);
        Ok(camps)
    }

    /// Keep for each job of `camp` the people of the first `had` levels and so many of the later ones' as `hands` gives
    /// for their places (CK-740).
    fn call_hands(
        &self,
        camp: &mut BuildingAssignment,
        had: usize,
        hands: impl Fn(u64) -> Option<u64>,
    ) -> Result<(), DataError> {
        let (_, method) = self.camp()?;
        let (before, added) = camp.level_records.split_at(had);
        for job in &method.jobs {
            let places = |records: &[crate::LevelRecord]| {
                records
                    .iter()
                    .map(|record| record.places_of(job.places))
                    .sum::<u64>()
            };
            let called = hands(places(added)).ok_or_else(|| {
                missing_data("buildings.lumber_camp".into(), "level count overflow")
            })?;
            camp.fuel_hands
                .insert(job.id.clone(), places(before).saturating_add(called));
        }
        Ok(())
    }

    /// Add levels to the place's `camp`, or to a new one, one at a time until the year's fuel is met or no full claim
    /// can be made. None when no level was placed and there was no camp.
    ///
    /// The camp keeps as its fuel hands so many of the added levels' people as the fuel then lacking takes, besides the
    /// people of the levels it had (CK-740).
    pub(super) fn place(
        &self,
        camp: Option<BuildingAssignment>,
        free: &mut FreeGround,
        budget: &mut land_claims::LandBudget,
        demand: &mut StartDemand,
    ) -> Result<Option<BuildingAssignment>, DataError> {
        if demand.fuel_lacking() == 0 {
            return Ok(camp);
        }
        let (definition, method) = self.camp()?;
        let mut assignment = camp;
        let lacking = demand.fuel_lacking();
        let had = assignment
            .as_ref()
            .map_or(0, |camp| camp.level_records.len());
        let mut credit = 0_u128;
        while demand.fuel_lacking() > 0 {
            let Some(level) = free.level(method, budget) else {
                break;
            };
            let output = self.output(level.carriage.factor_pm)?;
            let fuel = StartDemand::fuel_credit(self.rules, &output);
            if fuel == 0 {
                break;
            }
            credit = credit.saturating_add(fuel);
            free.take(method, &level, budget)?;
            demand.provide(self.rules, &output);
            let camp = assignment.get_or_insert_with(|| BuildingAssignment {
                method_levels: vec![0; definition.methods.len()],
                level_records: Vec::new(),
                method_suitability: Vec::new(),
                herd_grazing_sums: Vec::new(),
                used_land: 0,
                used_sea: 0,
                used_units: 0,
                output: BTreeMap::new(),
                hands: Vec::new(),
                without: BTreeSet::new(),
                short: None,
                no_herders: false,
                fuel_hands: BTreeMap::new(),
            });
            self.add_level(camp, level)?;
        }
        if let Some(camp) = &mut assignment {
            if camp.level_records.len() > had {
                self.call_hands(camp, had, |places| fuel_hands(places, (lacking, credit)))?;
            }
            self.sum_up(camp)?;
        }
        Ok(assignment)
    }

    /// Add a `level` whose ground is taken to `camp`.
    fn add_level(&self, camp: &mut BuildingAssignment, level: CutLevel) -> Result<(), DataError> {
        let (definition, method) = self.camp()?;
        let mut record = opening_level(
            camp.level_records.len(),
            0,
            Some(method.resource.clone()),
            seasonal_accounts(self.rules, definition, method),
        )?;
        record.ore_claim = level.claim;
        record.ore_factor_pm = level.carriage.factor_pm;
        record.weight_pm = level.carriage.weight_pm;
        record.boat = level.boat;
        camp.level_records.push(record);
        camp.method_levels[0] += 1;
        camp.used_units = camp
            .used_units
            .checked_add(method.size_units)
            .ok_or_else(|| missing_data("buildings.lumber_camp".into(), "level count overflow"))?;
        Ok(())
    }

    /// Work out what the levels of `camp` give together.
    fn sum_up(&self, camp: &mut BuildingAssignment) -> Result<(), DataError> {
        let (definition, _) = self.camp()?;
        (camp.method_suitability, camp.herd_grazing_sums) =
            derive_level_sums(self.rules, definition, &camp.level_records)?;
        camp.output = opening_output_for_records(
            self.rules,
            definition,
            &camp.level_records,
            None,
            self.calendar,
            self.quality_pm,
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "opening_free_ground/tests.rs"]
mod tests;
