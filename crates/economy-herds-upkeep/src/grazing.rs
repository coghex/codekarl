//! The day's grass: how much of its claimed ground each herd can reach, and how the ground is shared (CK-886).
//!
//! Ground is measured as the land claims measure it, in fertility equivalents. A full level of ground feeds the head that its
//! species may keep on it. The season and what lies open today scale the ground, once each. Claims, rooms and levels stay as
//! they are.
//!
//! The teams of vehicles at home, and the animals held to pull one, graze first. Then come the herds, and last all others (CK-882).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    BuildingState, BuildingType, DataError, PlaceState, Rules,
    herd_condition::{Meal, day_number},
    missing_data,
    stored_feed::{Eater, Home},
};

/// Units of area in one unit of a level's land: thousandths of fertility, of the season and of what lies open.
const LAND: u128 = 1_000_000_000;

/// The share of each terrain that animals can reach at each place today, in thousandths. What it does not name lies open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrazingAccess(BTreeMap<String, BTreeMap<String, u16>>);

static ALL_OPEN: GrazingAccess = GrazingAccess(BTreeMap::new());

impl GrazingAccess {
    /// All ground lies open. The game uses this until the weather tells of snow and floods.
    #[inline]
    #[must_use]
    pub fn all_open() -> &'static Self {
        &ALL_OPEN
    }

    /// A table of `(place, terrain, thousandths)` rows for a morning.
    ///
    /// # Errors
    /// Rejects a place or terrain that does not exist, a row given twice, and a share above the whole.
    pub fn new<'a>(
        rules: &Rules,
        places: &[PlaceState],
        rows: impl IntoIterator<Item = (&'a str, &'a str, u16)>,
    ) -> Result<Self, DataError> {
        let mut table = BTreeMap::<String, BTreeMap<String, u16>>::new();
        for (place, terrain, open_pm) in rows {
            let refuse = |problem| {
                Err(missing_data(
                    format!("grazing_access.{place}.{terrain}"),
                    problem,
                ))
            };
            if !places.iter().any(|item| item.id == place) {
                return refuse("unknown place");
            }
            if !rules.grazing.contains_key(terrain) {
                return refuse("unknown terrain");
            }
            if open_pm > 1000 {
                return refuse("more than the whole is open");
            }
            let row = table.entry(place.to_owned()).or_default();
            if row.insert(terrain.to_owned(), open_pm).is_some() {
                return refuse("given twice");
            }
        }
        Ok(Self(table))
    }

    pub(crate) fn open_pm(&self, place: &str, terrain: &str) -> u16 {
        self.0
            .get(place)
            .and_then(|row| row.get(terrain))
            .copied()
            .unwrap_or(1000)
    }
}

/// What the season and the weather leave of the ground on one day at one place.
pub struct Pasture<'a> {
    rules: &'a Rules,
    season_pm: u16,
    access: &'a GrazingAccess,
    place: &'a str,
}

/// The ground of one terrain that a building's herding levels claim.
struct Ground {
    terrain: String,
    /// How many species can graze it: the ground with the fewest is shared out first.
    suits: usize,
    /// All that lies open today.
    open: ExactRatio,
    left: ExactRatio,
    /// What the animals of a pop that stand in no herd have eaten of it, by pop.
    taken: BTreeMap<u32, ExactRatio>,
}

/// Some animals that still want grass.
struct Unfed {
    species: usize,
    unfed: ExactRatio,
}

/// A group that its own ground does not feed, and what it finds elsewhere, in days of one head.
#[derive(Clone)]
pub(crate) struct Hungry<'a> {
    /// The kind of the building whose herd it is, or nothing for other animals.
    pub(crate) kind: Option<&'a BuildingType>,
    pub(crate) home: Home,
    /// Whether it is fed before the others.
    pub(crate) first: bool,
    pub(crate) species: usize,
    pub(crate) unfed: ExactRatio,
    pub(crate) found: ExactRatio,
}

// A group is the same when it stands and eats the same. What its building is, and its turn, follow from where it stands.
impl PartialEq for Hungry<'_> {
    fn eq(&self, other: &Self) -> bool {
        let group = |item: &Self| (item.home, item.species);
        group(self) == group(other) && self.unfed == other.unfed && self.found == other.found
    }
}

impl Hungry<'_> {
    /// The ground that a day of one head takes, or nothing where the species finds no feed there.
    pub(crate) fn need(&self, rules: &Rules, terrain: &str) -> Option<ExactRatio> {
        need(rules, self.kind, self.species, terrain)
    }
}

/// How many species a terrain feeds.
pub(crate) fn suits(rules: &Rules, terrain: &str) -> usize {
    let rates = rules.grazing.get(terrain);
    rates.map_or(0, |rates| rates.values().filter(|rate| **rate > 0).count())
}

/// What grows in a month, in thousandths.
pub(crate) fn season_pm(rules: &Rules, month: u8) -> Result<u16, DataError> {
    rules
        .grazing_pm
        .get(usize::from(month).wrapping_sub(1))
        .copied()
        .ok_or_else(|| missing_data("grazing_pm".into(), "a month is missing"))
}

/// The ground that a day of one head takes, by the herding level of its building or of any that keeps the species, or nothing
/// where the species finds no feed there.
fn need(
    rules: &Rules,
    definition: Option<&BuildingType>,
    species: usize,
    terrain: &str,
) -> Option<ExactRatio> {
    let animal = &rules.herd_species[species].animal;
    let rate = *rules.grazing.get(terrain)?.get(animal)?;
    let level = |definition: &BuildingType| {
        let land = definition
            .methods
            .iter()
            .find(|method| method.herding.as_ref() == Some(animal))?
            .herding_land_size?;
        Some((land, definition.herds.get(animal)?.maximum))
    };
    let (land, maximum) = definition
        .and_then(level)
        .or_else(|| rules.buildings.iter().find_map(level))?;
    if rate == 0 || maximum == 0 {
        return None;
    }
    Some(ExactRatio::from_unsigned(
        u128::from(land) * LAND * 1000,
        u128::from(maximum) * u128::from(rate),
    ))
}

impl<'a> Pasture<'a> {
    /// The pasture of a place in a month.
    ///
    /// # Errors
    /// Returns an error for a month outside the year.
    pub fn new(
        rules: &'a Rules,
        month: u8,
        access: &'a GrazingAccess,
        place: &'a str,
    ) -> Result<Self, DataError> {
        Ok(Self {
            rules,
            season_pm: season_pm(rules, month)?,
            access,
            place,
        })
    }

    /// The ground that the building's herding levels claim, the least useful to other species first.
    fn ground(
        &self,
        definition: &BuildingType,
        building: &BuildingState,
    ) -> Result<Vec<Ground>, DataError> {
        let mut claimed = BTreeMap::<&str, u128>::new();
        for record in &building.level_records {
            let method = definition
                .methods
                .get(record.method as usize)
                .ok_or_else(|| missing_data("grazing.level".into(), "level names no method"))?;
            if let (Some(_), Some(terrain)) = (&method.herding, &record.ground) {
                *claimed.entry(terrain).or_default() +=
                    u128::from(method.herding_land_size.unwrap_or(0));
            }
        }
        let mut ground = claimed
            .into_iter()
            .filter(|(_, land)| *land > 0)
            .map(|(terrain, land)| {
                let open_pm = self.access.open_pm(self.place, terrain);
                let open = land
                    .checked_mul(LAND / 1_000_000)
                    .and_then(|land| land.checked_mul(self.season_pm.into()))
                    .and_then(|land| land.checked_mul(open_pm.into()))
                    .ok_or_else(|| missing_data("grazing.ground".into(), "ground overflow"))?;
                let open = ExactRatio::from_unsigned(open, 1);
                Ok(Ground {
                    terrain: terrain.to_owned(),
                    suits: suits(self.rules, terrain),
                    left: open.clone(),
                    open,
                    taken: BTreeMap::new(),
                })
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        // The terrains are in key order already, and the sort keeps that order among equals.
        ground.sort_by_key(|ground| ground.suits);
        Ok(ground)
    }

    /// Share what is left of a building's ground among the animals that live there. Returns what each species finds, in days of one
    /// head.
    fn share(
        &self,
        definition: &BuildingType,
        ground: &mut [Ground],
        heads: &[u64],
    ) -> Vec<ExactRatio> {
        let mut hungry = heads
            .iter()
            .enumerate()
            .filter(|(_, heads)| **heads > 0)
            .map(|(species, &heads)| Unfed {
                species,
                unfed: ExactRatio::from(heads),
            })
            .collect::<Vec<_>>();
        let mut found = vec![ExactRatio::ZERO; heads.len()];
        for ground in ground {
            let mut asked = Vec::with_capacity(hungry.len());
            let mut total = ExactRatio::ZERO;
            for (index, animals) in hungry.iter().enumerate() {
                if animals.unfed.is_zero() {
                    continue;
                }
                if let Some(need) = need(
                    self.rules,
                    Some(definition),
                    animals.species,
                    &ground.terrain,
                ) {
                    total += &animals.unfed * need;
                    asked.push(index);
                }
            }
            if total.is_zero() {
                continue;
            }
            let part = if total <= ground.left {
                ground.left -= total;
                ExactRatio::ONE
            } else {
                std::mem::replace(&mut ground.left, ExactRatio::ZERO) / total
            };
            for index in asked {
                let animals = &mut hungry[index];
                let fed = &animals.unfed * &part;
                animals.unfed -= &fed;
                found[animals.species] += fed;
            }
        }
        found
    }

    /// What each species of `heads` animals at a building finds on the building's own ground, in days of one head.
    ///
    /// # Errors
    /// Returns an error for an unknown building or ground that cannot be read.
    pub fn at_home(
        &self,
        building: &BuildingState,
        heads: &[u64],
    ) -> Result<Vec<ExactRatio>, DataError> {
        let definition = definition(self.rules, building)?;
        let mut ground = self.ground(definition, building)?;
        Ok(self.share(definition, &mut ground, heads))
    }
}

fn definition<'a>(
    rules: &'a Rules,
    building: &BuildingState,
) -> Result<&'a BuildingType, DataError> {
    rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .ok_or_else(|| missing_data("grazing.building".into(), "definition is missing"))
}

/// The grass that each group at a place has been given for a day, in days of one head. A group that has already fed has none.
///
/// What the ground of their own feeds them and what common ground adds are kept apart (CK-880).
#[derive(Clone, Default)]
pub struct Grass {
    /// The day that it was given out for, as [`day_number`] counts them.
    day: u32,
    herds: Vec<Vec<ExactRatio>>,
    lots: Vec<Vec<ExactRatio>>,
    /// The same of the vehicles' teams, and nothing for those that are away (CK-882).
    teams: Vec<Vec<ExactRatio>>,
    /// The same of common ground, or nothing where no group has any.
    common_herds: Vec<Vec<ExactRatio>>,
    /// Common ground of the groups in no herd that have any, by where they stand and species.
    common: BTreeMap<(Home, usize), ExactRatio>,
    /// The same out of the stores, of the groups that have any (CK-887).
    stored: BTreeMap<(Home, usize), ExactRatio>,
}

/// The first `count` jobs of a place in the order of their owners, and then of the jobs.
fn by_owner(place: &PlaceState, count: usize) -> Vec<usize> {
    let mut jobs = (0..count.min(place.trade.jobs.len())).collect::<Vec<_>>();
    jobs.sort_by_key(|&job| place.trade.jobs[job].pop);
    jobs
}

/// The heads of each species that have not yet fed on a day.
fn waiting(heads: &[u64], conditions: &crate::herd_condition::Conditions, day: u32) -> Vec<u64> {
    let species = heads.iter().enumerate();
    let waiting = |(species, &heads)| {
        let fed = conditions.of(species).fed_on == day;
        if fed { 0 } else { heads }
    };
    species.map(waiting).collect()
}

/// What a row of a table names, or nothing.
fn row(table: &[Vec<ExactRatio>], index: usize) -> &[ExactRatio] {
    table.get(index).map_or(&[], Vec::as_slice)
}

impl Grass {
    /// The groups at the place that have not fed on the day, with what their own ground feeds them, in one order: the herds, the animals
    /// held for jobs by owner, and the teams.
    fn groups<'g>(
        &'g self,
        place: &PlaceState,
    ) -> impl Iterator<Item = (Home, usize, u64, &'g ExactRatio)> + use<'g> {
        let mut groups = Vec::new();
        let mut add = |home, heads: Vec<u64>, fed: &'g [ExactRatio]| {
            let heads = heads.into_iter().zip(fed).enumerate();
            groups.extend(heads.map(|(species, (heads, fed))| (home, species, heads, fed)));
        };
        for (at, (building, fed)) in place.buildings.iter().zip(&self.herds).enumerate() {
            let conditions = &building.recipe_state.conditions;
            let heads = waiting(&building.herds, conditions, self.day);
            add(Home::Building(at), heads, fed);
        }
        for job in by_owner(place, self.lots.len()) {
            let lot = &place.trade.jobs[job];
            let heads = waiting(&lot.animals, &lot.conditions, self.day);
            let pop = lot.pop as usize;
            add(Home::Lot { job, pop }, heads, &self.lots[job]);
        }
        for (vehicle, (team, fed)) in place.trade.vehicles.iter().zip(&self.teams).enumerate() {
            if !fed.is_empty() {
                let heads = waiting(&team.animals, &team.conditions, self.day);
                let pop = team.pop as usize;
                add(Home::Team { vehicle, pop }, heads, fed);
            }
        }
        groups.into_iter()
    }

    /// What a group finds on common ground, or nothing.
    fn common(&self, home: Home, species: usize) -> Option<&ExactRatio> {
        match home {
            Home::Building(at) => row(&self.common_herds, at).get(species),
            _ => self.common.get(&(home, species)),
        }
    }

    /// The groups at the place that their own ground does not feed.
    pub(crate) fn hungry<'a>(
        &self,
        rules: &'a Rules,
        place: &PlaceState,
    ) -> Result<Vec<Hungry<'a>>, DataError> {
        let mut groups = Vec::new();
        for (home, species, heads, fed) in self.groups(place) {
            let heads = ExactRatio::from(heads);
            if heads > *fed {
                let kind = match home {
                    Home::Building(at) => Some(definition(rules, &place.buildings[at])?),
                    _ => None,
                };
                groups.push(Hungry {
                    kind,
                    home,
                    first: home.in_harness(place),
                    species,
                    unfed: heads - fed,
                    found: ExactRatio::ZERO,
                });
            }
        }
        Ok(groups)
    }

    /// Add what these groups have found on common ground.
    pub(crate) fn add_common(&mut self, groups: &[Hungry<'_>]) {
        for group in groups.iter().filter(|group| !group.found.is_zero()) {
            if let Home::Building(at) = group.home {
                if self.common_herds.is_empty() {
                    let rows = self.herds.iter();
                    let none = rows.map(|row| vec![ExactRatio::ZERO; row.len()]);
                    self.common_herds = none.collect();
                }
                self.common_herds[at][group.species] += &group.found;
            } else {
                let found = self.common.entry((group.home, group.species));
                *found.or_insert(ExactRatio::ZERO) += &group.found;
            }
        }
    }

    /// The groups at the place that all the grass does not feed, with what they graze.
    pub fn eaters(&self, place: &PlaceState) -> Vec<Eater> {
        let eater = |(home, species, heads, own): (Home, usize, u64, &ExactRatio)| {
            let common = self.common(home, species);
            let grazed = common.map_or_else(|| own.clone(), |common| own + common);
            (ExactRatio::from(heads) > grazed).then_some(Eater {
                home,
                species,
                heads,
                grazed,
            })
        };
        self.groups(place).filter_map(eater).collect()
    }

    /// Add what these groups have eaten out of the stores.
    #[inline]
    pub fn add_stored(&mut self, meals: Vec<(Home, usize, ExactRatio)>) {
        let meals = meals.into_iter();
        self.stored
            .extend(meals.map(|(home, species, days)| ((home, species), days)));
    }

    /// All that a group of so many heads has on the day.
    fn meal(&self, home: Home, species: usize, heads: u64, own: &ExactRatio) -> Meal {
        let common = self.common(home, species);
        crate::herd_condition::meal_of(heads, own, common, self.stored.get(&(home, species)))
    }

    /// What the herds find on common ground, by building and species, or nothing where none finds any.
    pub(crate) fn into_common(self) -> Vec<Vec<ExactRatio>> {
        self.common_herds
    }
}

/// The heads that a day took at a place.
pub struct Hunger {
    /// By species, of the herds.
    pub starved: Vec<u64>,
    /// By species, of the animals held for jobs and of the vehicles' teams.
    pub held: Vec<u64>,
    /// The herds that lost heads, as building and species.
    pub herds: Vec<(usize, usize)>,
}

/// Give out the day's grass at a place, from the animals as the morning finds them. The teams of vehicles at home and the animals held to
/// pull one graze the ground of their owner's buildings first, up to the owner's part of it. Then a herd grazes what is left of the
/// ground that its building claims, and other animals held for a job graze what the herds leave, again up to the owner's part.
///
/// # Errors
/// Returns an error for levels, species or owners that do not fit the rules.
pub(crate) fn allot(
    rules: &Rules,
    place: &PlaceState,
    date: ck_sim::Date,
    access: &GrazingAccess,
) -> Result<Grass, DataError> {
    let pasture = Pasture::new(rules, date.month, access, &place.id)?;
    let today = day_number(date);
    let held = held_animals(place, today);
    let (first, last): (Vec<&Held>, Vec<&Held>) = held
        .iter()
        .filter(|held| held.heads.iter().any(|heads| *heads > 0))
        .partition(|held| held.home.in_harness(place));
    let mut grass = Grass {
        day: today,
        herds: Vec::with_capacity(place.buildings.len()),
        ..Grass::default()
    };
    let mut fields = Vec::with_capacity(place.buildings.len());
    for (index, building) in place.buildings.iter().enumerate() {
        let heads = waiting(&building.herds, &building.recipe_state.conditions, today);
        if first.is_empty() && last.is_empty() && heads.iter().all(|heads| *heads == 0) {
            continue;
        }
        let definition = definition(rules, building)?;
        fields.push(Field {
            index,
            definition,
            ground: pasture.ground(definition, building)?,
            heads,
        });
    }
    let before = on_fields(place, &pasture, &mut fields, &first)?;
    for field in &mut fields {
        grass.herds.resize(field.index, Vec::new());
        let found = pasture.share(field.definition, &mut field.ground, &field.heads);
        grass.herds.push(found);
    }
    grass.herds.resize(place.buildings.len(), Vec::new());
    let after = on_fields(place, &pasture, &mut fields, &last)?;
    grass.teams = vec![Vec::new(); place.trade.vehicles.len()];
    for held in &held {
        let none = vec![ExactRatio::ZERO; held.heads.len()];
        match held.home {
            Home::Lot { .. } => grass.lots.push(none),
            Home::Team { vehicle, .. } => grass.teams[vehicle] = none,
            Home::Building(_) => {}
        }
    }
    for (held, found) in first.iter().zip(before).chain(last.iter().zip(after)) {
        match held.home {
            Home::Lot { job, .. } => grass.lots[job] = found,
            Home::Team { vehicle, .. } => grass.teams[vehicle] = found,
            Home::Building(_) => {}
        }
    }
    Ok(grass)
}

/// Animals of one pop that stand in no herd, with the heads that have not fed on the day.
struct Held {
    home: Home,
    heads: Vec<u64>,
}

/// The animals held for jobs, in the order of the jobs, and the teams of the vehicles that are at home.
fn held_animals(place: &PlaceState, today: u32) -> Vec<Held> {
    let jobs = place.trade.jobs.iter().enumerate().map(|(job, lot)| Held {
        home: Home::Lot {
            job,
            pop: lot.pop as usize,
        },
        heads: waiting(&lot.animals, &lot.conditions, today),
    });
    let vehicles = place.trade.vehicles.iter().zip(place.trade.at_home());
    let teams = vehicles.enumerate().filter(|(_, (_, at_home))| *at_home);
    let teams = teams.map(|(vehicle, (team, _))| Held {
        home: Home::Team {
            vehicle,
            pop: team.pop as usize,
        },
        heads: waiting(&team.animals, &team.conditions, today),
    });
    jobs.chain(teams).collect()
}

/// The ground of a building on a day, and its herds.
struct Field<'a> {
    index: usize,
    definition: &'a BuildingType,
    ground: Vec<Ground>,
    heads: Vec<u64>,
}

/// What animals that stand in no herd find on what is left of the ground of their owners' buildings, each species in days of one head.
fn on_fields(
    place: &PlaceState,
    pasture: &Pasture<'_>,
    fields: &mut [Field<'_>],
    held: &[&Held],
) -> Result<Vec<Vec<ExactRatio>>, DataError> {
    let mut grass = held
        .iter()
        .map(|held| vec![ExactRatio::ZERO; held.heads.len()])
        .collect::<Vec<_>>();
    if held.is_empty() {
        return Ok(grass);
    }
    let mut spare = Vec::new();
    for field in fields {
        let (index, definition) = (field.index, field.definition);
        let left = field
            .ground
            .iter_mut()
            .filter(|ground| !ground.left.is_zero());
        spare.extend(left.map(|ground| (index, definition, ground)));
    }
    spare.sort_by(|(a, _, left), (b, _, right)| {
        (left.suits, &left.terrain, a).cmp(&(right.suits, &right.terrain, b))
    });
    let mut unfed = held
        .iter()
        .map(|held| {
            let heads = held.heads.iter();
            heads.map(|&heads| ExactRatio::from(heads)).collect()
        })
        .collect::<Vec<Vec<_>>>();
    let mut owners = BTreeMap::new();
    for (index, definition, ground) in spare {
        if let std::collections::btree_map::Entry::Vacant(entry) = owners.entry(index) {
            entry.insert(crate::ownership_shares::owner_shares_readonly(place, index)?.0);
        }
        let shares = &owners[&index];
        let whole = shares.iter().map(|share| u128::from(*share)).sum::<u128>();
        // What each owner's animals ask of this ground, within the owner's part of it.
        let mut asked = BTreeMap::<u32, (ExactRatio, Vec<(usize, usize)>)>::new();
        for (number, rows) in unfed.iter().enumerate() {
            let Some(owner) = held[number].home.pop() else {
                continue;
            };
            if shares.get(owner).copied().unwrap_or(0) == 0 {
                continue;
            }
            for (species, unfed) in rows.iter().enumerate() {
                if unfed.is_zero() {
                    continue;
                }
                if let Some(need) = need(pasture.rules, Some(definition), species, &ground.terrain)
                {
                    let row = asked
                        .entry(crate::trade_data::convert(owner))
                        .or_insert_with(|| (ExactRatio::ZERO, Vec::new()));
                    row.0 += unfed * need;
                    row.1.push((number, species));
                }
            }
        }
        let parts = asked
            .iter()
            .map(|(&owner, (wanted, _))| {
                let mut part =
                    ExactRatio::from_unsigned(shares[owner as usize].into(), whole) * &ground.open;
                if let Some(taken) = ground.taken.get(&owner) {
                    part -= taken;
                }
                part.min(wanted.clone())
            })
            .collect::<Vec<_>>();
        let total = parts
            .iter()
            .fold(ExactRatio::ZERO, |sum, part| sum + part.clone());
        if total.is_zero() {
            continue;
        }
        let enough = if total <= ground.left {
            ExactRatio::ONE
        } else {
            &ground.left / &total
        };
        for ((owner, (wanted, groups)), part) in asked.into_iter().zip(parts) {
            let part = part * &enough;
            ground.left -= &part;
            *ground.taken.entry(owner).or_insert(ExactRatio::ZERO) += &part;
            let part = part / wanted;
            for (number, species) in groups {
                let fed = &unfed[number][species] * &part;
                unfed[number][species] -= &fed;
                grass[number][species] += fed;
            }
        }
    }
    Ok(grass)
}

/// The share of its need that a group of `heads` eats from `grass`, in whole thousandths.
pub(crate) fn fed_pm(heads: u64, grass: &ExactRatio) -> u16 {
    if heads == 0 || *grass >= ExactRatio::from(heads) {
        return 1000;
    }
    let share = (grass * ExactRatio::from(1000_u64) / ExactRatio::from(heads))
        .floor()
        .to_integer();
    u16::try_from(share).map_or(1000, |share| share.min(1000))
}

/// Feed every group at a place once from its grass, and let the weakest starve. The animals that the morning's butchers took
/// have gone by now, and their part of the grass feeds the rest of their group.
///
/// # Errors
/// Returns an error for grass of another place or impossible herds.
pub(crate) fn feed(
    rules: &Rules,
    place: &mut PlaceState,
    grass: &Grass,
    date: ck_sim::Date,
) -> Result<Hunger, DataError> {
    if grass.herds.len() != place.buildings.len()
        || grass.lots.len() != place.trade.jobs.len()
        || grass.teams.len() != place.trade.vehicles.len()
    {
        return Err(missing_data(
            "grazing.feed".into(),
            "the grass was given out at another place",
        ));
    }
    let today = day_number(date);
    let mut hunger = Hunger {
        starved: vec![0; rules.herd_species.len()],
        held: vec![0; rules.herd_species.len()],
        herds: Vec::new(),
    };
    for (index, (building, own)) in place.buildings.iter_mut().zip(&grass.herds).enumerate() {
        if date.day == 1 {
            let conditions = &mut building.recipe_state.conditions;
            conditions.begin_month(&building.herds, today);
        }
        for (species, own) in own.iter().enumerate() {
            let meal = grass.meal(Home::Building(index), species, building.herds[species], own);
            let dead = eat(
                crate::herd_condition::herd_of(building, rules, species)?,
                meal,
                today,
            )?;
            if dead > 0 {
                crate::herd_condition::clear_empty_herd(building, species);
                hunger.starved[species] += dead;
                hunger.herds.push((index, species));
            }
        }
    }
    for (index, (job, own)) in place.trade.jobs.iter_mut().zip(&grass.lots).enumerate() {
        if date.day == 1 {
            job.conditions.begin_month(&job.animals, today);
        }
        for (species, own) in own.iter().enumerate() {
            let home = Home::Lot {
                job: index,
                pop: job.pop as usize,
            };
            let meal = grass.meal(home, species, job.animals[species], own);
            hunger.held[species] += eat(
                crate::herd_condition::herd_of_job(job, rules, species),
                meal,
                today,
            )?;
        }
    }
    for (index, (team, own)) in place
        .trade
        .vehicles
        .iter_mut()
        .zip(&grass.teams)
        .enumerate()
    {
        // The teams that are away have no row. One that was away on the first begins the month when it is back.
        if !own.is_empty() {
            team.conditions.begin_month(&team.animals, today);
        }
        for (species, own) in own.iter().enumerate() {
            let home = Home::Team {
                vehicle: index,
                pop: team.pop as usize,
            };
            let meal = grass.meal(home, species, team.animals[species], own);
            hunger.held[species] += eat(team.herd(rules, species), meal, today)?;
        }
    }
    Ok(hunger)
}

/// One group's meal.
fn eat(group: crate::herd_condition::Group<'_>, meal: Meal, today: u32) -> Result<u64, DataError> {
    let heads = *group.heads;
    let mut condition = group.conditions.of(group.species);
    if heads == 0 || condition.fed_on == today {
        return Ok(0);
    }
    let dead = condition.feed(heads, meal, today)?;
    group.conditions.set(group.species, condition);
    group.starve(dead)?;
    Ok(dead)
}

#[cfg(test)]
#[path = "grazing_tests.rs"]
pub(crate) mod tests;
