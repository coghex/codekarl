//! Forest and bog that islanders cut across the water, each level with its boat (CK-740).
//!
//! The map adapter hands each island place one immutable table: which cells each class of boat reaches, and whether the
//! place's own ground lies across the water. A crossing counts as carrying, in the measure by which distance slows a level.

use std::collections::BTreeMap;

use super::free_ground::{CutGround, OutsideReach, WHOLE_CELL_PM};
use super::{OreReach, OutsideCell, SavedOreClaim, mean_factor_pm};
use crate::boat_wear::BoatWay;
use crate::{Method, Rules};

/// One value for each kind of ground that is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByGround<T> {
    /// Forest.
    pub forest: T,
    /// Bog.
    pub bog: T,
}

impl<T> ByGround<T> {
    /// The value of a kind of ground.
    #[must_use]
    pub fn of(&self, ground: CutGround) -> &T {
        match ground {
            CutGround::Forest => &self.forest,
            CutGround::Bog => &self.bog,
        }
    }

    /// The value of a kind of ground, to change.
    pub fn of_mut(&mut self, ground: CutGround) -> &mut T {
        match ground {
            CutGround::Forest => &mut self.forest,
            CutGround::Bog => &mut self.bog,
        }
    }
}

/// What the travel rules say of a crossing: the paces of each class of boat, and the time to load or land.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrossingRules {
    /// Boarding or landing, in thousandths of an hour.
    pub transfer_thousandths: u64,
    /// The paces of each class of water, by its name.
    pub paces: BTreeMap<String, BoatPace>,
}

/// The paces of a class of boat, in metres an hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoatPace {
    /// At sea.
    pub sea: u64,
    /// On a lake.
    pub lough: u64,
}

impl CrossingRules {
    /// The crossings the travel rules allow: a class without a pace for both waters makes none.
    pub(crate) fn of(travel: &ck_sim::travel::TravelRules) -> Self {
        Self {
            transfer_thousandths: travel.transfer_thousandths,
            paces: travel
                .profiles
                .values()
                .filter_map(|profile| {
                    let (sea, lough) = (profile.sea?, profile.lough?);
                    (sea > 0 && lough > 0)
                        .then_some((profile.water_class.clone()?, BoatPace { sea, lough }))
                })
                .collect(),
        }
    }
}

/// A boat's trip from an island place to where its people cut, and back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    /// Thousandths of an hour under way, out empty and back full.
    pub under_way: u64,
    /// Thousandths of an hour for the whole trip, with boarding and landing at both ends.
    pub trip: u64,
}

impl Crossing {
    /// The trip over so many metres of sea and of lake by a class of boat; none for a class without its paces.
    #[must_use]
    pub fn over(rules: &Rules, class: &str, sea_m: u64, lake_m: u64) -> Option<Self> {
        let crossings = rules.crossings.as_ref()?;
        let pace = crossings.paces.get(class)?;
        let out = sea_m
            .checked_mul(1000)?
            .div_ceil(pace.sea)
            .checked_add(lake_m.checked_mul(1000)?.div_ceil(pace.lough))?;
        let kept = 1000_u64
            .checked_sub(u64::from(rules.expedition.full_load_slowing_pm))
            .filter(|kept| *kept > 0)?;
        let under_way = out.checked_add(out.checked_mul(1000)?.div_ceil(kept))?;
        Some(Self {
            under_way,
            trip: crossings
                .transfer_thousandths
                .checked_mul(4)?
                .checked_add(under_way)?,
        })
    }
}

/// A free cell across the water, for one class of boat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAcross {
    /// Row-major index in the map.
    pub index: usize,
    /// Whole metres over land.
    pub land_metres: u32,
    /// The way over the water.
    pub crossing: Crossing,
}

/// What one class of boat reaches from an island place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassAcross {
    /// The class of water.
    pub class: String,
    /// The crossing to the place's own ground of each kind, where this class has one.
    pub own: ByGround<Option<Crossing>>,
    /// The free cells of each kind across the water, by their index.
    pub cells: ByGround<Vec<CellAcross>>,
}

/// What an island place cuts across the water.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AcrossWater {
    /// Whether the place's own ground of each kind lies across the water.
    pub own: ByGround<bool>,
    /// What each class of boat reaches, in the network's order of classes.
    pub classes: Vec<ClassAcross>,
}

/// How far a level's ground is, reckoned as carrying, and how much of a level's yield can be brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Haul {
    /// Metres over land, and what the crossing counts for.
    metres: u32,
    /// The most that one boat can carry in a year, in thousandths of a level's yield; 1,000 without a boat.
    ceiling_pm: u16,
    /// The boat's way there and back; none on foot.
    way: Option<BoatWay>,
}

/// The place's own ground, where no water lies between.
const AT_HOME: Haul = Haul {
    metres: 0,
    ceiling_pm: 1000,
    way: None,
};

/// The figures of a level's year that its boat is set against.
struct LevelYear<'a> {
    rules: &'a Rules,
    half_m: u32,
    /// What a level makes in a year, in grams.
    weight_g: u128,
    /// The places of its work.
    places: u128,
}

impl<'a> LevelYear<'a> {
    fn of(rules: &'a Rules, method: &Method, half_m: u32) -> Self {
        let weight = |id: &String| {
            rules
                .goods
                .iter()
                .find(|good| good.id == *id)
                .map_or(0, |good| u128::from(good.weight_g))
        };
        Self {
            rules,
            half_m,
            weight_g: method
                .annual_output
                .iter()
                .chain(&method.byproducts)
                .map(|(good, units)| u128::from(*units).saturating_mul(weight(good)))
                .fold(0, u128::saturating_add),
            places: method.jobs.iter().map(|job| u128::from(job.places)).sum(),
        }
    }

    /// Ground at so many metres over land beyond a crossing, by a kind of boat.
    fn haul(&self, boat: usize, land_metres: u32, crossing: Crossing) -> Option<Haul> {
        let boat = self.rules.vehicles.get(boat)?;
        let expedition = &self.rules.expedition;
        let cycle = u128::from(crossing.trip)
            .checked_add(u128::from(expedition.rest_hours).checked_mul(1000)?)?;
        let carried = u128::from(boat.carries_g)
            .checked_mul(u128::from(expedition.year_hours))?
            .checked_mul(1000)?;
        let ferrying = u128::from(self.half_m)
            .checked_mul(self.weight_g)?
            .checked_mul(cycle)?
            .checked_mul(u128::from(boat.crew_full))?
            .checked_div(carried.checked_mul(self.places)?)?;
        let ceiling = carried
            .checked_mul(1000)?
            .checked_div(cycle.checked_mul(self.weight_g)?)
            .unwrap_or(1000);
        Some(Haul {
            metres: u32::try_from(ferrying.saturating_add(u128::from(land_metres)))
                .unwrap_or(u32::MAX),
            ceiling_pm: u16::try_from(ceiling.min(1000)).unwrap_or(1000),
            way: Some(BoatWay {
                under_way: crossing.under_way,
                cycle: u64::try_from(cycle).ok()?,
            }),
        })
    }
}

/// The boat of a class of water: the first kind of vehicle that goes on it.
pub(crate) fn boat_of(rules: &Rules, class: &str) -> Option<usize> {
    rules
        .vehicles
        .iter()
        .position(|kind| kind.water.as_deref() == Some(class))
}

/// What a level's cells give it, in thousandths of a full level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carriage {
    /// The mean weight of its cells by their distance.
    pub weight_pm: u16,
    /// What it makes: its weight, and no more than its boat can carry over the longest of its ways.
    pub factor_pm: u16,
}

impl Carriage {
    /// That of a level wholly on ground at home.
    pub const FULL: Self = Self {
        weight_pm: 1000,
        factor_pm: 1000,
    };
}

/// The one reckoning of a level's weight and factor.
fn carriage(half_m: u32, own_cells: u64, own: Haul, cells: impl Iterator<Item = Haul>) -> Carriage {
    let own = (own_cells > 0).then_some((own_cells, own));
    let mut ceiling = 1000;
    let weight_pm = mean_factor_pm(
        half_m,
        own.into_iter()
            .chain(cells.map(|cell| (1, cell)))
            .map(|(count, haul)| {
                ceiling = ceiling.min(haul.ceiling_pm);
                (count, haul.metres)
            }),
    );
    Carriage {
        weight_pm,
        factor_pm: weight_pm.min(ceiling),
    }
}

/// The cells of one level that cuts wood or turf, what it makes of them, and the boat it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutLevel {
    /// Whole cells of the place's own ground.
    pub own_cells: u64,
    /// The claim its record keeps: none for a level wholly on own ground.
    pub claim: Option<SavedOreClaim>,
    /// Its weight, and the part of a level's yield it makes.
    pub carriage: Carriage,
    /// The kind of its boat, when any of its ground lies across the water.
    pub boat: Option<u32>,
}

/// What a level reaches by one class of boat, or on foot alone.
#[derive(Clone, Debug)]
struct CutWay {
    boat: Option<u32>,
    /// The place's own cells, where they can be used at all.
    own: Option<Haul>,
    /// The free cells, the nearest first and then the lower index.
    cells: Vec<(usize, Haul)>,
}

/// Everything a level of one method may cut at a place, by each class of boat.
#[derive(Clone, Debug, Default)]
pub struct CutReach {
    need: u64,
    half_m: u32,
    ways: Vec<CutWay>,
}

impl CutReach {
    /// What a level of `method` may cut at a place, whoever holds the free cells; none for a method that cuts nothing
    /// beyond a place's land.
    #[must_use]
    pub fn of(rules: &Rules, place: &OreReach, method: &Method) -> Option<Self> {
        Self::with(rules, place, method, true)
    }

    /// What a level of `method` may cut on the place's own ground alone.
    #[must_use]
    pub fn own(rules: &Rules, place: &OreReach, method: &Method) -> Option<Self> {
        Self::with(rules, place, method, false)
    }

    fn with(rules: &Rules, place: &OreReach, method: &Method, free: bool) -> Option<Self> {
        let (ground, reach) = rules.outside_ground.reach_of(method)?;
        let on_foot = CutWay {
            boat: None,
            own: (!place.own_across(ground)).then_some(AT_HOME),
            cells: if free {
                place
                    .free_cells(ground, reach)
                    .iter()
                    .map(|cell| (cell.index, on_foot(cell)))
                    .collect()
            } else {
                Vec::new()
            },
        };
        let year = LevelYear::of(rules, method, reach.half_m);
        let mut ways: Vec<_> = place
            .across
            .iter()
            .flat_map(|across| &across.classes)
            .filter_map(|class| {
                let boat = boat_of(rules, &class.class)?;
                let mut way = CutWay {
                    boat: Some(u32::try_from(boat).ok()?),
                    ..on_foot.clone()
                };
                if place.own_across(ground) {
                    way.own = class
                        .own
                        .of(ground)
                        .and_then(|crossing| year.haul(boat, 0, crossing));
                }
                if free {
                    way.cells
                        .extend(class.cells.of(ground).iter().filter_map(|cell| {
                            let haul = year.haul(boat, cell.land_metres, cell.crossing)?;
                            Some((cell.index, haul))
                        }));
                    way.cells
                        .sort_unstable_by_key(|(index, haul)| (haul.metres, *index));
                }
                Some(way)
            })
            .collect();
        if ways.is_empty() {
            ways.push(on_foot);
        }
        Some(Self {
            need: u64::from(method.cells_per_level?),
            half_m: reach.half_m,
            ways,
        })
    }

    /// Take cells out of reach.
    pub fn without(&mut self, taken: impl Fn(u32) -> bool) {
        for way in &mut self.ways {
            way.cells
                .retain(|(index, _)| u32::try_from(*index).is_ok_and(|index| !taken(index)));
        }
    }

    /// Whether any free cell is left in reach.
    #[must_use]
    pub fn any_free(&self) -> bool {
        self.ways.iter().any(|way| !way.cells.is_empty())
    }

    /// The cells of one more level: for each class of boat the place's own as far as `own_fits` allows and then the
    /// nearest free ones, and of these the claim of the greatest factor, or of the earlier class where two are equal.
    #[must_use]
    pub fn level(&self, own_fits: impl Fn(u64) -> bool) -> Option<CutLevel> {
        let mut best: Option<CutLevel> = None;
        for way in &self.ways {
            let Some(level) = self.level_by(way, &own_fits) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|best| level.carriage.factor_pm > best.carriage.factor_pm)
            {
                best = Some(level);
            }
        }
        best
    }

    fn level_by(&self, way: &CutWay, own_fits: &impl Fn(u64) -> bool) -> Option<CutLevel> {
        let own_cells = way.own.map_or(0, |_| {
            (1..=self.need)
                .rev()
                .find(|&cells| own_fits(cells))
                .unwrap_or(0)
        });
        let missing = usize::try_from(self.need - own_cells).ok()?;
        let taken = way.cells.get(..missing)?;
        let own = way.own.unwrap_or(AT_HOME);
        let by_boat = (own_cells > 0 && own.way.is_some())
            || taken.iter().any(|(_, cell)| cell.way.is_some());
        let mut cells = taken
            .iter()
            .map(|(index, _)| u32::try_from(*index))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        cells.sort_unstable();
        Some(CutLevel {
            own_cells,
            claim: (!cells.is_empty()).then(|| SavedOreClaim {
                local_pm: own_cells * u64::from(WHOLE_CELL_PM),
                cells,
            }),
            carriage: carriage(
                self.half_m,
                own_cells,
                own,
                taken.iter().map(|(_, cell)| *cell),
            ),
            boat: way.boat.filter(|_| by_boat),
        })
    }
}

fn on_foot(cell: &OutsideCell) -> Haul {
    Haul {
        metres: cell.carry_metres,
        ..AT_HOME
    }
}

impl OreReach {
    /// Whether the place's own ground of a kind lies across the water, so that nobody cuts it without a boat.
    #[must_use]
    pub fn own_across(&self, ground: CutGround) -> bool {
        self.across
            .as_ref()
            .is_some_and(|across| *across.own.of(ground))
    }

    /// The weight and factor of a standing level by its own cells, its free cells and its boat, with the longest way of that
    /// boat, or the rule the level breaks.
    ///
    /// # Errors
    /// Returns the failed rule.
    pub(super) fn standing_carriage(
        &self,
        rules: &Rules,
        method: &Method,
        (ground, reach): (CutGround, OutsideReach),
        own_cells: u64,
        cells: &[u32],
        boat: Option<u32>,
    ) -> Result<(Carriage, Option<BoatWay>), &'static str> {
        const NOT_FREE: &str = "outside cell is not free ground for the place";
        let year = LevelYear::of(rules, method, reach.half_m);
        let classes = self
            .across
            .as_ref()
            .map_or(&[][..], |across| &across.classes);
        let class = boat
            .map(|kind| {
                let kind = usize::try_from(kind).ok();
                classes
                    .iter()
                    .find(|class| kind.is_some() && boat_of(rules, &class.class) == kind)
                    .zip(kind)
                    .ok_or("its boat is of no class that comes to the place")
            })
            .transpose()?;
        let across = |class: &ClassAcross, index: usize| {
            let cells = class.cells.of(ground);
            cells
                .binary_search_by_key(&index, |cell| cell.index)
                .ok()
                .map(|at| cells[at])
        };
        let mut hauls = Vec::with_capacity(cells.len());
        for &cell in cells {
            let index = usize::try_from(cell).map_err(|_| NOT_FREE)?;
            hauls.push(if let Some(cell) = self.free_cell(index, ground, reach) {
                on_foot(&cell)
            } else if let Some((class, boat)) = class {
                across(class, index)
                    .and_then(|cell| year.haul(boat, cell.land_metres, cell.crossing))
                    .ok_or(NOT_FREE)?
            } else if classes.iter().any(|class| across(class, index).is_some()) {
                return Err("a cell across the water and no boat");
            } else {
                return Err(NOT_FREE);
            });
        }
        let own = if own_cells == 0 || !self.own_across(ground) {
            AT_HOME
        } else {
            let (class, boat) = class.ok_or("own ground across the water and no boat")?;
            class
                .own
                .of(ground)
                .and_then(|crossing| year.haul(boat, 0, crossing))
                .ok_or("own cells that its boat does not reach")?
        };
        let way = hauls
            .iter()
            .chain([&own])
            .filter_map(|haul| haul.way)
            .max_by_key(|way| way.cycle);
        if boat.is_some() && way.is_none() {
            return Err("a boat and nothing across the water");
        }
        Ok((
            carriage(reach.half_m, own_cells, own, hauls.into_iter()),
            way,
        ))
    }
}

#[cfg(test)]
#[path = "across_water/tests.rs"]
pub(crate) mod tests;
