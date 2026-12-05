//! Travel-time arithmetic.

use num_bigint::BigInt;
use num_rational::BigRational;
use serde::Deserialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

/// Tunable travel rules and named sample parties.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelRules {
    /// The margin of the quick first test, in hours (CK-478 rule 8): a look, and the opening's nearness, leave a place out when the
    /// stored whole seconds of its centre-to-centre round trip (or way out) are over the limit by more than this. The stored time runs
    /// centre to centre and a trimmed way is shorter by what lies within the two visiting radii, which the margin covers.
    pub screen_margin_hours: u64,
    /// Climb slowing in thousandths per thousandth of rise over length.
    pub climb_thousandths: u32,
    /// Level-zero terrain slowing, in thousandths.
    pub ground: BTreeMap<String, u16>,
    /// Wade delay, thousandths of an hour.
    pub wade_thousandths: u64,
    /// Fixed ford delay, thousandths of an hour.
    pub ford_thousandths: u64,
    /// Additional ford delay per metre, thousandths of an hour.
    pub ford_per_metre_thousandths: u64,
    /// Transfer delay, thousandths of an hour.
    pub transfer_thousandths: u64,
    /// The tide: its components, its one strengthening number and the level a tidal stretch opens at (CK-493).
    pub tide: crate::tide::TideRules,
    /// The cosine table the tide is computed over: the game's weather rules' (CK-493 rule 3), given by [`Self::parse_with_cosine`]. None
    /// reads the shipped weather rules' table ([`Self::parse`]), which is what the application's tests that load the shipped assets use.
    #[serde(skip)]
    pub cosine: Option<std::sync::Arc<[i64]>>,
    /// Named sample parties.
    pub profiles: BTreeMap<String, TravelProfile>,
}

/// Speeds and modes for a travelling party.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelProfile {
    /// Path speeds by level, metres per hour.
    pub path: Option<[u64; 6]>,
    /// Road speeds by level, metres per hour.
    pub road: Option<[u64; 6]>,
    /// Water class, absent when the party cannot sail.
    pub water_class: Option<String>,
    /// River speed in metres per hour.
    pub river: Option<u64>,
    /// Lough speed in metres per hour.
    pub lough: Option<u64>,
    /// Sea speed in metres per hour.
    pub sea: Option<u64>,
    /// Slowing factor in thousandths.
    pub slowing: u32,
}

impl TravelRules {
    /// The top speed any travel the rules describe can make, in whole metres an hour, rounded up (CK-487 rule 2): the greatest, over every
    /// profile, of each speed it has (every level of path and of road at full condition, a river, a lough and the sea) times the pace of
    /// its mode over 1000, `land_pm` for a path or a road and `water_pm` for the water. It is flat open ground with no delay and the best
    /// stretch the rules can describe, whether or not a scenario has one; a profile's slowing is never under 1000 (the rules refuse it), so
    /// it only slows and is not counted. Whatever else can only slow a trip (a load, a crew, a climb, a delay) is left to the time checks.
    #[must_use]
    pub fn top_speed_mh(&self, land_pm: u32, water_pm: u32) -> u64 {
        let scaled = |speed: u64, pace: u32| (u128::from(speed) * u128::from(pace)).div_ceil(1000);
        self.profiles
            .values()
            .flat_map(|profile| {
                let land = profile
                    .path
                    .iter()
                    .chain(profile.road.iter())
                    .flatten()
                    .map(|speed| scaled(*speed, land_pm));
                let water = [profile.river, profile.lough, profile.sea]
                    .into_iter()
                    .flatten()
                    .map(|speed| scaled(speed, water_pm));
                land.chain(water)
            })
            .max()
            .map_or(0, |speed| u64::try_from(speed).unwrap_or(u64::MAX))
    }

    /// The tide of these rules, computed over the cosine table they hold, or the shipped weather rules' table when they hold none.
    ///
    /// # Panics
    /// Panics if the rules are invalid, which [`Self::parse`] refuses.
    #[must_use]
    pub fn tide(&self) -> crate::tide::Tide {
        match &self.cosine {
            Some(table) => crate::tide::Tide::new(self.tide.clone(), table),
            None => crate::tide::Tide::shipped(self.tide.clone()),
        }
        .expect("parsed tide rules are valid")
    }

    /// Parse travel rules from TOML, with the tide computed over the cosine table of the weather rules the game is played under.
    ///
    /// # Errors
    /// Returns an error for malformed TOML, inconsistent profile capabilities, invalid tide rules (the removed `tide_thousandths` among
    /// them, by name) or a table that is not 3,600 cosines.
    pub fn parse_with_cosine(source: &str, cosine: &[i64]) -> Result<Self, String> {
        let mut rules = Self::parse(source)?;
        crate::tide::Tide::new(rules.tide.clone(), cosine)?;
        rules.cosine = Some(cosine.into());
        Ok(rules)
    }

    /// Parse travel rules from TOML.
    ///
    /// # Errors
    /// Returns an error for malformed TOML or inconsistent profile capabilities.
    pub fn parse(source: &str) -> Result<Self, String> {
        let rules: Self =
            toml::from_str(source).map_err(|error: toml::de::Error| error.to_string())?;
        for (name, profile) in &rules.profiles {
            profile
                .validate()
                .map_err(|error| format!("travel profile {name}: {error}"))?;
        }
        rules.tide.validate()?;
        Ok(rules)
    }
}

impl TravelProfile {
    /// Validate capabilities, speeds and slowing for a caller-supplied profile.
    ///
    /// # Errors
    /// Returns a message for incomplete modes, zero speeds or slowing below one.
    pub fn validate(&self) -> Result<(), String> {
        let land_valid = match (&self.path, &self.road) {
            (None, None) => true,
            (Some(path), Some(road)) => path.iter().chain(road).all(|speed| *speed > 0),
            _ => false,
        };
        let water_valid = match (&self.water_class, self.river, self.lough, self.sea) {
            (None, None, None, None) => true,
            (Some(class), Some(river), Some(lough), Some(sea)) => {
                !class.is_empty() && river > 0 && lough > 0 && sea > 0
            }
            _ => false,
        };
        if self.slowing < 1000 || !land_valid || !water_valid {
            return Err("invalid speeds, modes or slowing".into());
        }
        Ok(())
    }
}

/// A directed step; ground values are level-zero slowing in thousandths.
#[derive(Clone, Debug)]
pub struct LandStep {
    /// Ground length in millimetres.
    pub length_mm: BigRational,
    /// Rise in millimetres, or zero for a descent.
    pub rise_mm: u64,
    /// Starting terrain's slowing in thousandths.
    pub ground_from: u16,
    /// Ending terrain's slowing in thousandths.
    pub ground_to: u16,
}

/// A cell on a land course, with the data needed to measure its steps.
#[derive(Clone, Copy, Debug)]
pub struct LandCell {
    /// Crop-relative column.
    pub x: i32,
    /// Crop-relative row.
    pub y: i32,
    /// Ground side length at this row, in millimetres.
    pub side_mm: u64,
    /// Elevation in metres.
    pub elevation_m: i32,
    /// Level-zero terrain slowing in thousandths.
    pub ground: u16,
}

/// Measure a course in the requested direction; unsupported moves return `None`.
#[must_use]
pub fn measure_course(cells: &[LandCell], reverse: bool, climb: u32) -> Option<LandMeasure> {
    let mut steps = Vec::new();
    for pair in cells.windows(2) {
        let (from, to) = if reverse {
            (pair[1], pair[0])
        } else {
            (pair[0], pair[1])
        };
        let dx = (i64::from(from.x) - i64::from(to.x)).abs();
        let dy = (i64::from(from.y) - i64::from(to.y)).abs();
        let rise = (i64::from(to.elevation_m) - i64::from(from.elevation_m)).max(0);
        steps.push(LandStep {
            length_mm: land_step_mm(from.side_mm, to.side_mm, dx, dy)?,
            rise_mm: u64::try_from(rise).ok()? * 1000,
            ground_from: from.ground,
            ground_to: to.ground,
        });
    }
    Some(LandMeasure::from_steps(&steps, climb))
}

/// Exact length of a legal land-line step, including a two-by-one step.
#[must_use]
pub fn land_step_mm(first: u64, second: u64, dx: i64, dy: i64) -> Option<BigRational> {
    let (dx, dy) = (dx.unsigned_abs(), dy.unsigned_abs());
    if dx <= 1 && dy <= 1 && dx + dy > 0 {
        Some(cell_step_mm(first, second, dx == 1 && dy == 1))
    } else if (dx == 2 && dy == 1) || (dx == 1 && dy == 2) {
        Some(cell_step_mm(first, second, false) * BigRational::new(2236.into(), 1000.into()))
    } else {
        None
    }
}

/// Precomputed directional sums for a land course, independent of its current level and speed.
#[derive(Clone, Debug)]
pub struct LandMeasure {
    base: BigRational,
    weighted: BigRational,
    /// The same two sums in whole micrometres (CK-494), when every step is a whole number of them.
    whole: Option<(i128, i128)>,
}

impl LandMeasure {
    /// Measure each step once, retaining the product of climb and ground for each step.
    #[must_use]
    pub fn from_steps(steps: &[LandStep], climb_thousandths: u32) -> Self {
        let mut base = BigRational::from_integer(0.into());
        let mut weighted = BigRational::from_integer(0.into());
        let mut whole = Some((0_i128, 0_i128));
        for step in steps {
            let climbed = &step.length_mm + BigInt::from(step.rise_mm) * climb_thousandths;
            let grounds = u32::from(step.ground_from) + u32::from(step.ground_to);
            weighted += &climbed * BigInt::from(grounds);
            // The step in whole micrometres: its length and its climb, when they are a whole number of them.
            whole = whole.and_then(|(sum, heavy)| {
                let micrometres = &climbed * BigInt::from(1000);
                if !micrometres.is_integer() {
                    return None;
                }
                let climbed_um = i128::try_from(micrometres.to_integer()).ok()?;
                Some((
                    sum.checked_add(climbed_um)?,
                    heavy.checked_add(climbed_um.checked_mul(i128::from(grounds))?)?,
                ))
            });
            base += climbed;
        }
        Self {
            base,
            weighted,
            whole,
        }
    }

    /// The course's weighted length at a level, in whole micrometres times 10,000 (`base x 10,000 + weighted x (5 - level)`, the numerator
    /// of [`Self::hours`] before it is divided by 10,000,000 and by the speed), when every step is a whole number of micrometres: the
    /// integer from which the work of a part of the course is made in whole millionths (CK-494).
    ///
    /// # Panics
    /// Panics if the level exceeds five.
    #[must_use]
    pub fn scaled_um(&self, level: u8) -> Option<i128> {
        assert!(level <= 5);
        let (base, weighted) = self.whole?;
        base.checked_mul(10_000)?
            .checked_add(weighted.checked_mul(i128::from(5 - level))?)
    }

    /// Exact hours at a level from zero to five and a positive speed in metres per hour.
    ///
    /// # Panics
    /// Panics if the level exceeds five or the speed is not positive.
    #[must_use]
    pub fn hours(&self, level: u8, speed_m_per_hour: &BigRational) -> BigRational {
        assert!(level <= 5 && speed_m_per_hour > &BigRational::from_integer(0.into()));
        let scaled = &self.base * BigInt::from(10_000) + &self.weighted * BigInt::from(5 - level);
        scaled / BigInt::from(10_000_000) / speed_m_per_hour
    }
}

/// Exact length of a cell-to-cell move, in millimetres.
#[must_use]
pub fn cell_step_mm(first: u64, second: u64, diagonal: bool) -> BigRational {
    let mean = BigRational::new(BigInt::from(first) + BigInt::from(second), 2.into());
    if diagonal {
        mean * BigRational::new(1414.into(), 1000.into())
    } else {
        mean
    }
}

/// Exact half-side length for a joint-to-open-water join.
#[must_use]
pub fn half_cell_mm(side: u64) -> BigRational {
    BigRational::new(side.into(), 2.into())
}

/// Exact speed for a path or a road interpolated by its current condition.
///
/// # Panics
/// Panics if a road condition exceeds 1000.
#[must_use]
pub fn land_speed(path: u64, road: u64, condition: Option<u16>) -> BigRational {
    match condition {
        None => BigRational::from_integer(path.into()),
        Some(condition) => {
            assert!(condition <= 1000);
            BigRational::new(
                BigInt::from(path) * (1000 - condition) + BigInt::from(road) * condition,
                1000.into(),
            )
        }
    }
}

/// Apply a party's slowing to travel, leaving fixed delays unchanged.
///
/// # Panics
/// Panics if slowing is below 1000.
#[must_use]
pub fn leg_time(travel: &BigRational, slowing: u32, delays: &BigRational) -> BigRational {
    assert!(slowing >= 1000);
    travel * BigRational::new(slowing.into(), 1000.into()) + delays
}

/// A landing transfer, including its land approach, or `None` when the party cannot walk it.
///
/// # Panics
/// Panics if slowing is below 1000 or a supplied path speed is zero.
#[must_use]
pub fn transfer_hours(
    approach_m: u64,
    path_speed: Option<u64>,
    slowing: u32,
    rules: &TravelRules,
) -> Option<BigRational> {
    let walk = if approach_m == 0 {
        BigRational::from_integer(0.into())
    } else {
        let speed = path_speed?;
        assert!(speed > 0);
        BigRational::new(approach_m.into(), speed.into())
    };
    let delay = BigRational::new(rules.transfer_thousandths.into(), 1000.into());
    Some(leg_time(&walk, slowing, &delay))
}

/// Exact water travel time for a distance in millimetres and speed in metres per hour.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn water_travel_hours(length_mm: &BigRational, speed: u64, slowing: u32) -> BigRational {
    assert!(speed > 0 && slowing >= 1000);
    length_mm * BigRational::new(slowing.into(), BigInt::from(speed) * 1_000_000)
}

/// A lake–sea move spends half its distance at each water's speed.
///
/// # Panics
/// Panics if either speed is zero or slowing is below 1000.
#[must_use]
pub fn mixed_water_hours(
    length_mm: &BigRational,
    first_speed: u64,
    second_speed: u64,
    slowing: u32,
) -> BigRational {
    let half = length_mm / BigInt::from(2);
    water_travel_hours(&half, first_speed, slowing)
        + water_travel_hours(&half, second_speed, slowing)
}

/// Strait travel with the fixed transfer at each end.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn strait_hours(length_m: u64, speed: u64, slowing: u32, rules: &TravelRules) -> BigRational {
    let length = BigRational::from_integer(BigInt::from(length_m) * 1000);
    water_travel_hours(&length, speed, slowing)
        + BigRational::new(BigInt::from(rules.transfer_thousandths) * 2, 1000.into())
}

/// Tidal land travel with the worst wait the tide can give (CK-493 rule 6), in whole hours.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn tidal_hours(length_m: u64, speed: u64, slowing: u32, wait_hours: u64) -> BigRational {
    assert!(speed > 0);
    let travel = BigRational::new(length_m.into(), speed.into());
    leg_time(
        &travel,
        slowing,
        &BigRational::from_integer(wait_hours.into()),
    )
}

/// Time for a land leg including wades and each ford, whose width is in tenths of a metre.
///
/// # Panics
/// Panics for a level above five, a nonpositive speed, or slowing below 1000.
#[must_use]
pub fn land_leg_hours(
    measure: &LandMeasure,
    level: u8,
    speed: &BigRational,
    slowing: u32,
    wades: usize,
    ford_widths_tenths: &[u64],
    rules: &TravelRules,
) -> BigRational {
    let mut delay_thousandths =
        BigRational::from_integer(BigInt::from(wades) * rules.wade_thousandths);
    for width in ford_widths_tenths {
        delay_thousandths += BigInt::from(rules.ford_thousandths);
        delay_thousandths += BigRational::new(
            BigInt::from(*width) * rules.ford_per_metre_thousandths,
            10.into(),
        );
    }
    leg_time(
        &measure.hours(level, speed),
        slowing,
        &(delay_thousandths / BigInt::from(1000)),
    )
}

/// A directed candidate leg in a travel graph.
#[derive(Clone, Debug)]
pub struct Edge {
    /// Start state.
    pub from: u64,
    /// End state.
    pub to: u64,
    /// Stable leg ordering key.
    pub id: u64,
    /// Exact nonnegative travel time.
    pub hours: BigRational,
}

/// The best journey to a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journey {
    /// Exact time in hours.
    pub hours: BigRational,
    /// Leg IDs in traversal order.
    pub legs: Vec<u64>,
}

/// A graph transition, which may introduce zero or more itinerary legs.
#[derive(Clone, Debug)]
pub struct ItineraryEdge {
    /// Source state.
    pub from: u64,
    /// Destination state.
    pub to: u64,
    /// Unique transition ID.
    pub id: u64,
    /// Exact transition time.
    pub hours: BigRational,
    /// Newly started legs in the fixed order of their IDs.
    pub leg_ids: Vec<u64>,
    /// A water graph step; other transitions end the current step-count tie.
    pub water_step: bool,
}

/// An itinerary and its underlying transitions.
#[derive(Clone, Debug)]
pub struct ItineraryPath {
    /// Exact journey time.
    pub hours: BigRational,
    /// Logical leg ordering keys.
    pub legs: Vec<u64>,
    /// Transition IDs in traversal order.
    pub edges: Vec<u64>,
}

/// Reusable one-pass search results.
pub struct ItinerarySearch {
    start: u64,
    best: BTreeMap<u64, (BigRational, Vec<u64>, usize, u64, u64)>,
    /// The frontier the search stopped at, or `None` when it ran to the end (CK-460): every state whose quickest time is at most the
    /// frontier is in `best` with exactly the itinerary a complete search gives it, and every state not in `best` takes longer than the
    /// frontier (or is not reachable).
    frontier: Option<BigRational>,
}

impl ItinerarySearch {
    /// Read an itinerary to a reachable state.
    #[must_use]
    pub fn path(&self, end: u64) -> Option<ItineraryPath> {
        let (hours, legs, _, _, _) = self.best.get(&end)?.clone();
        let mut node = end;
        let mut edges = Vec::new();
        while node != self.start {
            let (_, _, _, previous, edge) = self.best.get(&node)?;
            edges.push(*edge);
            node = *previous;
        }
        edges.reverse();
        Some(ItineraryPath { hours, legs, edges })
    }

    /// The frontier the search stopped at: `None` when it is complete, so that a state it has no path to is not reachable.
    #[must_use]
    pub fn frontier(&self) -> Option<&BigRational> {
        self.frontier.as_ref()
    }

    /// The quickest time to a state, when the search settled it.
    #[must_use]
    pub fn hours(&self, end: u64) -> Option<&BigRational> {
        self.best.get(&end).map(|(hours, ..)| hours)
    }
}

/// Find all reachable states in one pass, comparing exact times and logical legs.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search(start: u64, edges: &[ItineraryEdge]) -> ItinerarySearch {
    itinerary_search_within(start, edges, None)
}

/// The edges of a graph by the state each leaves and by the state each enters (CK-460): made once and shared by every search over the
/// graph, which used to make it again each time.
pub struct EdgeIndex {
    outgoing: BTreeMap<u64, Vec<usize>>,
    incoming: BTreeMap<u64, Vec<usize>>,
    /// Each edge's hours as a float, where it fits one (see [`certainly_longer`]).
    approximate: Vec<Option<f64>>,
}

/// A time as a float, when its numerator and denominator are small enough to convert without a loss that matters.
#[expect(
    clippy::cast_precision_loss,
    reason = "An approximation: a comparison that uses it keeps a margin far above its rounding."
)]
fn approximate(hours: &BigRational) -> Option<f64> {
    let numer = i128::try_from(hours.numer().clone()).ok()?;
    let denom = i128::try_from(hours.denom().clone()).ok()?;
    Some(numer as f64 / denom as f64)
}

/// Whether a time known only as a float is certainly longer than another, by more than any rounding of the sums that made them (a
/// path has far fewer than a million edges, each sum rounds by one part in 10^16, and the margin here is one part in 10^9): the search
/// uses it to leave unbuilt an exact label that could not be better.
fn certainly_longer(time: Option<f64>, held: Option<f64>) -> bool {
    matches!((time, held), (Some(time), Some(held)) if time > held * (1.0 + 1e-9) + 1e-9)
}

impl EdgeIndex {
    /// The positions in the edges of the ones that leave a state.
    #[must_use]
    pub fn leaving(&self, state: u64) -> &[usize] {
        self.outgoing.get(&state).map_or(&[], Vec::as_slice)
    }

    /// The positions in the edges of the ones that enter a state.
    #[must_use]
    pub fn entering(&self, state: u64) -> &[usize] {
        self.incoming.get(&state).map_or(&[], Vec::as_slice)
    }

    /// The index of `edges`.
    ///
    /// # Panics
    /// Panics on a negative transition time.
    #[must_use]
    pub fn new(edges: &[ItineraryEdge]) -> Self {
        let mut outgoing: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        let mut incoming: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (index, edge) in edges.iter().enumerate() {
            assert!(edge.hours >= BigRational::from_integer(0.into()));
            outgoing.entry(edge.from).or_default().push(index);
            incoming.entry(edge.to).or_default().push(index);
        }
        Self {
            outgoing,
            incoming,
            approximate: edges.iter().map(|edge| approximate(&edge.hours)).collect(),
        }
    }
}

/// [`itinerary_search`] that stops at a frontier (CK-460): with `frontier` it settles every state whose quickest time is at most the
/// frontier, every label equal to the frontier included, in the very order and with the very tie keys a complete search uses (the time
/// is the first part of every label's key, so a label over the frontier can only come after every label at or under it), and so gives
/// each of those states exactly the itinerary a complete search gives it. A search whose queue runs out before the frontier is complete.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_within(
    start: u64,
    edges: &[ItineraryEdge],
    frontier: Option<&BigRational>,
) -> ItinerarySearch {
    itinerary_search_indexed(start, edges, &EdgeIndex::new(edges), frontier)
}

/// [`itinerary_search_within`] over an index of the edges made once.
#[must_use]
pub fn itinerary_search_indexed(
    start: u64,
    edges: &[ItineraryEdge],
    index: &EdgeIndex,
    frontier: Option<&BigRational>,
) -> ItinerarySearch {
    let initial = (
        BigRational::from_integer(0.into()),
        0_usize,
        Vec::<u64>::new(),
        0_usize,
        start,
        0_u64,
    );
    let mut pending = BTreeMap::from([(start, initial.clone())]);
    // Each pending label's time as a float, where it is known: a label certainly longer than the one held is not built.
    let mut guesses: BTreeMap<u64, Option<f64>> = BTreeMap::from([(start, Some(0.0))]);
    let mut queue = BinaryHeap::from([Reverse((initial, start))]);
    let mut best = BTreeMap::new();
    let mut stopped = false;
    while let Some(Reverse((key, node))) = queue.pop() {
        if best.contains_key(&node) || pending.get(&node) != Some(&key) {
            continue;
        }
        if frontier.is_some_and(|frontier| key.0 > *frontier) {
            stopped = true;
            break;
        }
        pending.remove(&node);
        let here = guesses.remove(&node).flatten();
        let (hours, _, legs, water_steps, previous, edge_id) = key;
        for &at in index.outgoing.get(&node).into_iter().flatten() {
            let edge = &edges[at];
            if !best.contains_key(&edge.to) {
                let guess = here.zip(index.approximate[at]).map(|(a, b)| a + b);
                if certainly_longer(guess, guesses.get(&edge.to).copied().flatten()) {
                    continue;
                }
                // The time is the first part of a label's key: one longer than the label held cannot be better, and is not built.
                let time = &hours + &edge.hours;
                if pending.get(&edge.to).is_some_and(|old| time > old.0) {
                    continue;
                }
                let mut next_legs = legs.clone();
                next_legs.extend_from_slice(&edge.leg_ids);
                let next_steps = if edge.water_step { water_steps + 1 } else { 0 };
                let candidate = (time, next_legs.len(), next_legs, next_steps, node, edge.id);
                if pending.get(&edge.to).is_none_or(|old| candidate < *old) {
                    pending.insert(edge.to, candidate.clone());
                    guesses.insert(edge.to, guess);
                    queue.push(Reverse((candidate, edge.to)));
                }
            }
        }
        best.insert(node, (hours, legs, water_steps, previous, edge_id));
    }
    ItinerarySearch {
        start,
        best,
        frontier: frontier.filter(|_| stopped).cloned(),
    }
}

/// Reusable results of a search for the ways into one state.
pub struct ItinerarySearchTo {
    target: u64,
    best: BTreeMap<u64, (BigRational, Vec<u64>, u64, u64)>,
    /// The frontier the search stopped at, or `None` when it ran to the end (see [`ItinerarySearch::frontier`]).
    frontier: Option<BigRational>,
}

impl ItinerarySearchTo {
    /// Read the itinerary from a state to the target, in the order it is travelled.
    #[must_use]
    pub fn path(&self, start: u64) -> Option<ItineraryPath> {
        let (hours, legs, _, _) = self.best.get(&start)?.clone();
        let mut node = start;
        let mut edges = Vec::new();
        while node != self.target {
            let (_, _, next, edge) = self.best.get(&node)?;
            edges.push(*edge);
            node = *next;
        }
        Some(ItineraryPath { hours, legs, edges })
    }

    /// The frontier the search stopped at: `None` when it is complete.
    #[must_use]
    pub fn frontier(&self) -> Option<&BigRational> {
        self.frontier.as_ref()
    }

    /// The quickest time from a state into the target, when the search settled it.
    #[must_use]
    pub fn hours(&self, start: u64) -> Option<&BigRational> {
        self.best.get(&start).map(|(hours, ..)| hours)
    }
}

/// Find, for every state, a quickest itinerary into `target` in one pass over the edges turned round, in travel order.
///
/// **The fixed tie rule** (design 11b.3 rule 10: the quickest way home is by exact time, then the number of legs; among equal ways this
/// search's own rule chooses, and what it chooses is the way evaluated and the way frozen): exact time, then the number of legs, then the
/// legs' ordering keys **in the order they are travelled** (the same comparison a forward search makes, which a search that appended
/// edges to a path built from the target would make from the target back), then the number of water steps the way ends with, then the
/// state and transition it ends with. The forward search's later tie-breaks (per state, from the origin) are not reproduced: two ways
/// that tie on time and on legs may be told apart differently by a forward search from the origin, at the same time and with the same
/// legs (a detour of water steps of the same time before a landing, for one). A search that puts each edge in front of the path it leads
/// into keeps this comparison consistent (a better path into a state stays better with the same edge in front of it).
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to(target: u64, edges: &[ItineraryEdge]) -> ItinerarySearchTo {
    itinerary_search_to_within(target, edges, &[], None)
}

/// [`itinerary_search_to`] that stops at a frontier, as [`itinerary_search_within`] does: every state whose quickest time into
/// `target` is at most the frontier is given exactly the itinerary a complete search gives it. The edges are `edges` then `extra`, the
/// ones a caller adds to a graph it shares (CK-460).
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to_within(
    target: u64,
    edges: &[ItineraryEdge],
    extra: &[ItineraryEdge],
    frontier: Option<&BigRational>,
) -> ItinerarySearchTo {
    itinerary_search_to_indexed(target, edges, &EdgeIndex::new(edges), extra, frontier)
}

/// [`itinerary_search_to_within`] over an index of `edges` made once.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to_indexed(
    target: u64,
    edges: &[ItineraryEdge],
    index: &EdgeIndex,
    extra: &[ItineraryEdge],
    frontier: Option<&BigRational>,
) -> ItinerarySearchTo {
    // A label: the forward comparison's key, whether every transition of the path is a water step (the count it ends with then grows
    // when one is put in front), and the state and transition that follow the state it labels.
    type Label = (
        (BigRational, usize, Vec<u64>, usize, u64, u64),
        bool,
        u64,
        u64,
    );
    let mut added: BTreeMap<u64, Vec<&ItineraryEdge>> = BTreeMap::new();
    for edge in extra {
        assert!(edge.hours >= BigRational::from_integer(0.into()));
        added.entry(edge.to).or_default().push(edge);
    }
    let initial: Label = (
        (
            BigRational::from_integer(0.into()),
            0,
            Vec::new(),
            0,
            target,
            0,
        ),
        true,
        target,
        0,
    );
    let mut pending = BTreeMap::from([(target, initial.clone())]);
    let mut guesses: BTreeMap<u64, Option<f64>> = BTreeMap::from([(target, Some(0.0))]);
    let mut queue = BinaryHeap::from([Reverse((initial, target))]);
    let mut best: BTreeMap<u64, (BigRational, Vec<u64>, u64, u64)> = BTreeMap::new();
    let mut stopped = false;
    while let Some(Reverse((label, node))) = queue.pop() {
        if best.contains_key(&node) || pending.get(&node) != Some(&label) {
            continue;
        }
        if frontier.is_some_and(|frontier| label.0.0 > *frontier) {
            stopped = true;
            break;
        }
        pending.remove(&node);
        let here = guesses.remove(&node).flatten();
        let ((hours, _, legs, trailing, last_from, last_edge), all_water, next, edge_id) = label;
        let entering = index
            .incoming
            .get(&node)
            .into_iter()
            .flatten()
            .map(|&at| (&edges[at], index.approximate[at]))
            .chain(
                added
                    .get(&node)
                    .into_iter()
                    .flatten()
                    .map(|&edge| (edge, approximate(&edge.hours))),
            );
        for (edge, approximate_hours) in entering {
            if best.contains_key(&edge.from) {
                continue;
            }
            let guess = here.zip(approximate_hours).map(|(a, b)| a + b);
            if certainly_longer(guess, guesses.get(&edge.from).copied().flatten()) {
                continue;
            }
            // The time is the first part of a label's key: one longer than the label held cannot be better, and is not built.
            let time = &hours + &edge.hours;
            if pending.get(&edge.from).is_some_and(|old| time > old.0.0) {
                continue;
            }
            let mut front = edge.leg_ids.clone();
            front.extend_from_slice(&legs);
            let into_target = node == target;
            let candidate: Label = (
                (
                    time,
                    front.len(),
                    front,
                    if all_water && edge.water_step {
                        trailing + 1
                    } else {
                        trailing
                    },
                    if into_target { edge.from } else { last_from },
                    if into_target { edge.id } else { last_edge },
                ),
                all_water && edge.water_step,
                node,
                edge.id,
            );
            if pending.get(&edge.from).is_none_or(|old| candidate < *old) {
                pending.insert(edge.from, candidate.clone());
                guesses.insert(edge.from, guess);
                queue.push(Reverse((candidate, edge.from)));
            }
        }
        best.insert(node, (hours, legs, next, edge_id));
    }
    ItinerarySearchTo {
        target,
        best,
        frontier: frontier.filter(|_| stopped).cloned(),
    }
}

/// A measured land stretch; geometry is measured once and state is read for each query.
#[derive(Clone, Debug)]
pub struct LandWay {
    /// Stable stretch ID.
    pub id: u64,
    /// Start node.
    pub from: u64,
    /// End node.
    pub to: u64,
    /// Forward directional measure.
    pub forward: LandMeasure,
    /// Backward directional measure.
    pub backward: LandMeasure,
    /// Number of wades.
    pub wades: usize,
    /// Ford widths in tenths of a metre.
    pub fords: Vec<u64>,
    /// False if any crossing lacks a ford.
    pub land_passable: bool,
    /// Tidal distance in metres, if this is a tidal stretch.
    pub tidal_length_m: Option<u64>,
    /// The worst wait of a tidal stretch in whole hours, over the sample of its place's tide (CK-493 rule 6); 0 for any other way. A
    /// tidal stretch shut in every hour of the sample is not `land_passable`.
    pub tidal_wait_hours: u64,
}

/// Current mutable state of a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WayState {
    /// Road when true; path when false.
    pub road: bool,
    /// Level zero through five.
    pub level: u8,
    /// Road condition in thousandths.
    pub condition: u16,
}

/// Build directed land candidates in the supplied stable way order.
/// Edge IDs are twice the way's index, plus one for the backward direction.
///
/// # Panics
/// Panics on missing or invalid way state, invalid speeds, or too many ways for edge IDs.
#[must_use]
pub fn land_edges(
    ways: &[LandWay],
    states: &BTreeMap<u64, WayState>,
    profile: &TravelProfile,
    rules: &TravelRules,
) -> Vec<Edge> {
    let (Some(paths), Some(roads)) = (&profile.path, &profile.road) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for (index, way) in ways.iter().enumerate() {
        if !way.land_passable {
            continue;
        }
        let state = states[&way.id];
        let level = usize::from(state.level);
        let speed = land_speed(
            paths[level],
            roads[level],
            state.road.then_some(state.condition),
        );
        let id = u64::try_from(index)
            .expect("way index fits u64")
            .checked_mul(2)
            .expect("edge ID fits u64");
        for (from, to, measure, edge_id) in [
            (way.from, way.to, &way.forward, id),
            (way.to, way.from, &way.backward, id + 1),
        ] {
            let hours = if let Some(length) = way.tidal_length_m {
                let travel = BigRational::from_integer(length.into()) / &speed;
                leg_time(
                    &travel,
                    profile.slowing,
                    &BigRational::from_integer(way.tidal_wait_hours.into()),
                )
            } else {
                land_leg_hours(
                    measure,
                    state.level,
                    &speed,
                    profile.slowing,
                    way.wades,
                    &way.fords,
                    rules,
                )
            };
            edges.push(Edge {
                from,
                to,
                id: edge_id,
                hours,
            });
        }
    }
    edges
}

/// Find all reachable states in one pass, ordering ties by leg count then leg IDs.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn shortest_paths(start: u64, edges: &[Edge]) -> BTreeMap<u64, Journey> {
    let mut outgoing: BTreeMap<u64, Vec<&Edge>> = BTreeMap::new();
    for edge in edges {
        assert!(edge.hours >= BigRational::from_integer(0.into()));
        outgoing.entry(edge.from).or_default().push(edge);
    }
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((
        BigRational::from_integer(0.into()),
        0_usize,
        Vec::<u64>::new(),
        start,
    )));
    let mut result = BTreeMap::new();
    while let Some(Reverse((hours, _, legs, node))) = queue.pop() {
        if result.contains_key(&node) {
            continue;
        }
        for edge in outgoing.get(&node).into_iter().flatten() {
            if result.contains_key(&edge.to) {
                continue;
            }
            let mut next = legs.clone();
            next.push(edge.id);
            queue.push(Reverse((&hours + &edge.hours, next.len(), next, edge.to)));
        }
        result.insert(node, Journey { hours, legs });
    }
    result
}

/// All states reached within an inclusive whole-hour limit, comparing exact times.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn within_hours(start: u64, edges: &[Edge], limit: u64) -> BTreeMap<u64, Journey> {
    let limit = BigRational::from_integer(limit.into());
    shortest_paths(start, edges)
        .into_iter()
        .filter(|(_, journey)| journey.hours <= limit)
        .collect()
}

/// Round an exact journey time up to the displayed whole hours.
#[must_use]
pub fn shown_hours(hours: &BigRational) -> BigInt {
    hours.ceil().to_integer()
}

/// Point between two map points at a proportion from zero to one.
///
/// # Panics
/// Panics if the proportion is outside zero through one.
#[must_use]
pub fn interpolate(
    from: &(BigRational, BigRational),
    to: &(BigRational, BigRational),
    proportion: &BigRational,
) -> (BigRational, BigRational) {
    assert!(
        *proportion >= BigRational::from_integer(0.into())
            && *proportion <= BigRational::from_integer(1.into())
    );
    (
        &from.0 + (&to.0 - &from.0) * proportion,
        &from.1 + (&to.1 - &from.1) * proportion,
    )
}

/// Find a water way, breaking exact ties by steps and then predecessors in node order.
///
/// Nodes must use the prescribed order: joints by ID followed by cells by row and column.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn water_path(start: u64, end: u64, edges: &[Edge]) -> Option<Journey> {
    water_search(start, edges).path(end)
}

/// A single-source water search, reusable for every destination in its body.
pub struct WaterSearch {
    start: u64,
    best: BTreeMap<u64, (BigRational, usize)>,
    previous: BTreeMap<u64, (u64, u64)>,
}

/// Compute exact water times and step counts once for one source.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn water_search(start: u64, edges: &[Edge]) -> WaterSearch {
    let mut outgoing: BTreeMap<u64, Vec<&Edge>> = BTreeMap::new();
    for edge in edges {
        assert!(edge.hours >= BigRational::from_integer(0.into()));
        outgoing.entry(edge.from).or_default().push(edge);
    }
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((
        BigRational::from_integer(0.into()),
        0_usize,
        start,
    )));
    let mut best = BTreeMap::new();
    while let Some(Reverse((time, steps, node))) = queue.pop() {
        if best.contains_key(&node) {
            continue;
        }
        for edge in outgoing.get(&node).into_iter().flatten() {
            if !best.contains_key(&edge.to) {
                queue.push(Reverse((&time + &edge.hours, steps + 1, edge.to)));
            }
        }
        best.insert(node, (time, steps));
    }
    let mut previous: BTreeMap<u64, (u64, u64)> = BTreeMap::new();
    for edge in edges {
        if let (Some((before, before_steps)), Some((after, after_steps))) =
            (best.get(&edge.from), best.get(&edge.to))
            && before_steps + 1 == *after_steps
            && before + &edge.hours == *after
        {
            let candidate = (edge.from, edge.id);
            previous
                .entry(edge.to)
                .and_modify(|old| *old = (*old).min(candidate))
                .or_insert(candidate);
        }
    }
    WaterSearch {
        start,
        best,
        previous,
    }
}

impl WaterSearch {
    /// Read the selected path back by the earliest predecessor one step nearer the source.
    #[must_use]
    pub fn path(&self, end: u64) -> Option<Journey> {
        let (hours, _) = self.best.get(&end)?.clone();
        let mut node = end;
        let mut legs = Vec::new();
        while node != self.start {
            let &(from, edge_id) = self.previous.get(&node)?;
            legs.push(edge_id);
            node = from;
        }
        legs.reverse();
        Some(Journey { hours, legs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fraction(numerator: i64, denominator: i64) -> BigRational {
        BigRational::new(numerator.into(), denominator.into())
    }

    #[test]
    fn corner_steps_keep_exact_time_when_the_course_is_cut() {
        let step = LandStep {
            length_mm: fraction(671_650, 1),
            rise_mm: 0,
            ground_from: 0,
            ground_to: 0,
        };
        let one = LandMeasure::from_steps(&[step.clone(), step.clone()], 20);
        let split = LandMeasure::from_steps(&[step], 20);
        let expected = fraction(13_433, 12_000);
        for level in 0..=5 {
            assert_eq!(one.hours(level, &fraction(1_200, 1)), expected);
            assert_eq!(
                split.hours(level, &fraction(1_200, 1)) * BigInt::from(2),
                expected
            );
        }
    }

    #[test]
    fn ground_and_climb_multiply_per_step_and_cutting_preserves_time() {
        let flat_bog = LandStep {
            length_mm: fraction(500_000, 1),
            rise_mm: 0,
            ground_from: 600,
            ground_to: 600,
        };
        let uphill_pasture = LandStep {
            length_mm: fraction(500_000, 1),
            rise_mm: 25_000,
            ground_from: 0,
            ground_to: 0,
        };
        let whole = LandMeasure::from_steps(&[flat_bog.clone(), uphill_pasture.clone()], 20);
        for level in 0..=5 {
            let pieces = LandMeasure::from_steps(std::slice::from_ref(&flat_bog), 20)
                .hours(level, &fraction(1_000, 1))
                + LandMeasure::from_steps(std::slice::from_ref(&uphill_pasture), 20)
                    .hours(level, &fraction(1_000, 1));
            assert_eq!(whole.hours(level, &fraction(1_000, 1)), pieces);
        }
        assert_eq!(whole.hours(0, &fraction(1_000, 1)), fraction(9, 5));
        assert_eq!(whole.hours(5, &fraction(1_000, 1)), fraction(3, 2));
    }

    #[test]
    fn road_condition_interpolates_without_rounding() {
        assert_eq!(land_speed(600, 1_201, None), fraction(600, 1));
        assert_eq!(land_speed(600, 1_201, Some(0)), fraction(600, 1));
        assert_eq!(land_speed(600, 1_201, Some(500)), fraction(1_801, 2));
        assert_eq!(land_speed(600, 1_201, Some(1000)), fraction(1_201, 1));
    }

    #[test]
    fn slowing_changes_travel_but_not_crossing_delays() {
        let travel = fraction(1, 2);
        let delays = fraction(1, 4) + fraction(1, 2) + fraction(3, 10);
        assert_eq!(leg_time(&travel, 1_500, &delays), fraction(9, 5));
    }

    #[test]
    fn routes_compare_exact_time_then_leg_count_then_ids() {
        let edges = vec![
            Edge {
                from: 0,
                to: 1,
                id: 8,
                hours: fraction(1, 1),
            },
            Edge {
                from: 0,
                to: 1,
                id: 2,
                hours: fraction(1, 1),
            },
            Edge {
                from: 1,
                to: 2,
                id: 3,
                hours: fraction(1, 1999),
            },
            Edge {
                from: 0,
                to: 2,
                id: 5,
                hours: fraction(1001, 1000),
            },
        ];
        let paths = shortest_paths(0, &edges);
        assert_eq!(paths[&2].legs, vec![2, 3]);
        assert!(paths[&2].hours > fraction(1, 1));
        assert!(paths[&2].hours < fraction(1001, 1000));
        assert!(!paths.contains_key(&3));
    }

    #[test]
    fn data_supplies_the_specified_sample_profiles_and_delays() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            rules.profiles["cart"].path,
            Some([600, 1000, 1150, 1300, 1450, 1600])
        );
        assert_eq!(
            rules.profiles["currach"].water_class.as_deref(),
            Some("currach")
        );
        assert_eq!(rules.transfer_thousandths, 2000);
        assert_eq!(rules.climb_thousandths, 20);
        assert_eq!(rules.ford_per_metre_thousandths, 10);
    }

    #[test]
    fn cell_lengths_are_exact_even_for_odd_sides() {
        assert_eq!(cell_step_mm(475_000, 475_000, true), fraction(671_650, 1));
        assert_eq!(cell_step_mm(1, 2, false), fraction(3, 2));
        assert_eq!(half_cell_mm(475_001), fraction(475_001, 2));
    }

    #[test]
    fn water_ties_use_fewest_steps_then_earliest_predecessor() {
        let edges = vec![
            Edge {
                from: 3,
                to: 2,
                id: 1,
                hours: fraction(1, 1),
            },
            Edge {
                from: 2,
                to: 1,
                id: 2,
                hours: fraction(0, 1),
            },
            Edge {
                from: 1,
                to: 2,
                id: 3,
                hours: fraction(0, 1),
            },
            Edge {
                from: 1,
                to: 4,
                id: 4,
                hours: fraction(1, 1),
            },
            Edge {
                from: 2,
                to: 4,
                id: 5,
                hours: fraction(1, 1),
            },
        ];
        assert_eq!(water_path(3, 2, &edges).unwrap().legs, vec![1]);
        assert_eq!(water_path(3, 4, &edges).unwrap().legs, vec![1, 5]);
        let equal = vec![
            Edge {
                from: 0,
                to: 2,
                id: 1,
                hours: fraction(1, 1),
            },
            Edge {
                from: 0,
                to: 1,
                id: 2,
                hours: fraction(1, 1),
            },
            Edge {
                from: 1,
                to: 4,
                id: 3,
                hours: fraction(1, 1),
            },
            Edge {
                from: 2,
                to: 4,
                id: 4,
                hours: fraction(1, 1),
            },
        ];
        assert_eq!(water_path(0, 4, &equal).unwrap().legs, vec![2, 3]);
    }

    #[test]
    fn equal_ways_around_an_unusable_lake_cell_choose_the_earlier_cells() {
        // Row-major IDs for a three-by-three lake; the middle cell is unusable,
        // so its adjacent corners cannot be cut.
        let pairs = [
            (3, 0),
            (0, 1),
            (1, 2),
            (2, 5),
            (3, 6),
            (6, 7),
            (7, 8),
            (8, 5),
        ];
        let mut edges = Vec::new();
        for (id, (from, to)) in pairs.into_iter().enumerate() {
            edges.push(Edge {
                from,
                to,
                id: u64::try_from(id).unwrap(),
                hours: fraction(1, 3),
            });
            edges.push(Edge {
                from: to,
                to: from,
                id: u64::try_from(id + 8).unwrap(),
                hours: fraction(1, 3),
            });
        }
        for _ in 0..5 {
            let way = water_path(3, 5, &edges).unwrap();
            assert_eq!(way.legs, [0, 1, 2, 3]);
            assert_eq!(way.hours, fraction(4, 3));
        }
    }

    #[test]
    fn lake_reaches_and_the_open_cell_join_each_take_their_distance() {
        let reach = water_travel_hours(&fraction(500_000, 1), 1500, 1000);
        let join = water_travel_hours(&half_cell_mm(500_000), 1500, 1000);
        let edges = vec![
            Edge {
                from: 0,
                to: 1,
                id: 0,
                hours: reach.clone(),
            },
            Edge {
                from: 1,
                to: 2,
                id: 1,
                hours: reach.clone(),
            },
            Edge {
                from: 1,
                to: 10,
                id: 2,
                hours: join.clone(),
            },
        ];
        let search = water_search(0, &edges);
        assert_eq!(search.path(2).unwrap().hours, fraction(2, 3));
        assert_eq!(search.path(10).unwrap().hours, fraction(1, 2));
    }

    #[test]
    fn limit_compares_before_rounding_and_includes_its_boundary() {
        let edges = vec![
            Edge {
                from: 0,
                to: 1,
                id: 1,
                hours: fraction(1, 1),
            },
            Edge {
                from: 1,
                to: 2,
                id: 2,
                hours: fraction(1, 1999),
            },
        ];
        let within = within_hours(0, &edges, 1);
        assert!(within.contains_key(&0));
        assert!(within.contains_key(&1));
        assert!(!within.contains_key(&2));
        assert_eq!(shown_hours(&fraction(2000, 1999)), BigInt::from(2));
    }

    #[test]
    fn land_crossings_add_each_fixed_delay_without_slowing_it() {
        let rules_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(rules_path).unwrap()).unwrap();
        let step = LandStep {
            length_mm: fraction(1_000_000, 1),
            rise_mm: 0,
            ground_from: 0,
            ground_to: 0,
        };
        let measure = LandMeasure::from_steps(&[step], 20);
        let result = land_leg_hours(
            &measure,
            0,
            &fraction(1_000, 1),
            1_500,
            1,
            &[100, 200],
            &rules,
        );
        // 1.5 h travel + 0.25 h wade + (0.5 + 0.1) + (0.5 + 0.2) h for the fords.
        assert_eq!(result, fraction(61, 20));
    }

    #[test]
    fn terrain_and_uphill_multiply_and_level_five_removes_ground() {
        for ground in [0_u16, 200, 400, 500, 600] {
            let uphill = LandStep {
                length_mm: fraction(1_000_000, 1),
                rise_mm: 50_000,
                ground_from: ground,
                ground_to: ground,
            };
            let downhill = LandStep {
                rise_mm: 0,
                ..uphill.clone()
            };
            let up = LandMeasure::from_steps(&[uphill], 20);
            let down = LandMeasure::from_steps(&[downhill], 20);
            assert_eq!(
                up.hours(0, &fraction(1000, 1)),
                fraction(2 * (1000 + i64::from(ground)), 1000)
            );
            assert_eq!(
                down.hours(0, &fraction(1000, 1)),
                fraction(1000 + i64::from(ground), 1000)
            );
            assert_eq!(up.hours(5, &fraction(1000, 1)), fraction(2, 1));
            assert_eq!(down.hours(5, &fraction(1000, 1)), fraction(1, 1));
        }
    }

    #[test]
    fn paths_and_each_road_condition_match_literals_on_every_terrain_and_direction() {
        for (ground, factor_numerator) in [(0, 10), (200, 12), (400, 14), (500, 15), (600, 16)] {
            for rise in [0, 50_000] {
                let measure = LandMeasure::from_steps(
                    &[LandStep {
                        length_mm: fraction(1_000_000, 1),
                        rise_mm: rise,
                        ground_from: ground,
                        ground_to: ground,
                    }],
                    20,
                );
                for (level, path, road) in [(0, 600_u64, 1200), (5, 1600, 2200)] {
                    let factor = if level == 0 { factor_numerator } else { 10 };
                    let climb = if rise == 0 { 1 } else { 2 };
                    for (condition, expected_speed) in [
                        (None, path),
                        (Some(1000), road),
                        (Some(500), path.midpoint(road)),
                        (Some(0), path),
                    ] {
                        let speed = land_speed(path, road, condition);
                        let expected = fraction(
                            i64::from(factor * climb) * 100,
                            i64::try_from(expected_speed).unwrap(),
                        );
                        assert_eq!(measure.hours(level, &speed), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn measured_course_reads_steps_in_direction_of_travel() {
        let samples = [
            LandCell {
                x: 0,
                y: 0,
                side_mm: 475_000,
                elevation_m: 10,
                ground: 600,
            },
            LandCell {
                x: 1,
                y: 1,
                side_mm: 475_000,
                elevation_m: 10,
                ground: 600,
            },
            LandCell {
                x: 2,
                y: 2,
                side_mm: 475_000,
                elevation_m: 20,
                ground: 0,
            },
        ];
        let forward = measure_course(&samples, false, 20).unwrap();
        let backward = measure_course(&samples, true, 20).unwrap();
        assert!(forward.hours(0, &fraction(1200, 1)) > backward.hours(0, &fraction(1200, 1)));
        let first = measure_course(&samples[..2], false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1));
        let second = measure_course(&samples[1..], false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1));
        assert_eq!(forward.hours(0, &fraction(1200, 1)), first + second);
    }

    #[test]
    fn long_steps_use_endpoints_and_preserve_a_cut_course() {
        let cells = [
            LandCell {
                x: 100,
                y: 1,
                side_mm: 475_000,
                elevation_m: 0,
                ground: 0,
            },
            LandCell {
                x: 102,
                y: 2,
                side_mm: 475_000,
                elevation_m: 0,
                ground: 0,
            },
            LandCell {
                x: 103,
                y: 2,
                side_mm: 475_000,
                elevation_m: 0,
                ground: 0,
            },
        ];
        let whole = measure_course(&cells, false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1));
        let first = measure_course(&cells[..2], false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1));
        let second = measure_course(&cells[1..], false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1));
        assert_eq!(first, fraction(10621, 12000));
        assert_eq!(whole, fraction(15371, 12000));
        assert_eq!(whole, first + second);
        let changed = [
            LandCell {
                ground: 600,
                ..cells[0]
            },
            LandCell {
                elevation_m: 50,
                ..cells[1]
            },
        ];
        let expected = (fraction(1_062_100, 1) + fraction(1_000_000, 1)) * fraction(13, 10)
            / BigInt::from(1_200_000);
        assert_eq!(
            measure_course(&changed, false, 20)
                .unwrap()
                .hours(0, &fraction(1200, 1)),
            expected
        );
        let other_orientation = [
            cells[0],
            LandCell {
                x: 101,
                y: 3,
                ..cells[1]
            },
        ];
        assert_eq!(
            measure_course(&other_orientation, false, 20)
                .unwrap()
                .hours(0, &fraction(1200, 1)),
            fraction(10621, 12000)
        );
        let unequal = [
            cells[0],
            LandCell {
                side_mm: 475_001,
                ..cells[1]
            },
        ];
        let expected_mm = fraction(950_001, 2) * fraction(2236, 1000);
        assert_eq!(
            measure_course(&unequal, false, 20)
                .unwrap()
                .hours(0, &fraction(1200, 1)),
            expected_mm / BigInt::from(1_200_000)
        );
    }

    #[test]
    fn transfer_allows_a_boat_only_when_no_walk_is_needed() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(transfer_hours(0, None, 1500, &rules), Some(fraction(2, 1)));
        assert_eq!(transfer_hours(600, None, 1500, &rules), None);
        assert_eq!(
            transfer_hours(600, Some(600), 1500, &rules),
            Some(fraction(7, 2))
        );
    }

    #[test]
    fn water_lengths_keep_exact_time() {
        assert_eq!(
            water_travel_hours(&fraction(1_062_100, 1), 1_700, 1_500),
            fraction(15_931_500, 17_000_000)
        );
        assert_eq!(
            water_travel_hours(&half_cell_mm(475_001), 1_200, 1_000),
            fraction(475_001, 2_400_000)
        );
    }

    #[test]
    fn mixed_lake_sea_move_spends_half_at_each_speed() {
        let length = fraction(500_000, 1);
        assert_eq!(mixed_water_hours(&length, 1500, 1200, 1000), fraction(3, 8));
        assert_eq!(mixed_water_hours(&length, 1200, 1500, 1000), fraction(3, 8));
    }

    #[test]
    fn strait_and_tide_add_delays_after_slowing() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(strait_hours(2_000, 2_000, 1_500, &rules), fraction(11, 2));
        assert_eq!(tidal_hours(600, 600, 1_500, 6), fraction(15, 2));
    }

    #[test]
    fn invalid_profiles_are_rejected_before_routing() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let source = std::fs::read_to_string(path).unwrap();
        assert!(TravelRules::parse(&source.replace("slowing = 1000", "slowing = 999")).is_err());
        assert!(TravelRules::parse(&source.replace("river = 1500", "river = 0")).is_err());
        assert!(TravelRules::parse(&source.replace("sea = 1200\n", "")).is_err());
    }

    #[test]
    fn positions_on_a_join_and_approach_follow_the_line_both_ways() {
        let a = (fraction(1, 1), fraction(2, 1));
        let b = (fraction(3, 1), fraction(4, 1));
        assert_eq!(interpolate(&a, &b, &fraction(0, 1)), a);
        assert_eq!(
            interpolate(&a, &b, &fraction(1, 2)),
            (fraction(2, 1), fraction(3, 1))
        );
        assert_eq!(interpolate(&a, &b, &fraction(1, 1)), b);
        assert_eq!(
            interpolate(&b, &a, &fraction(1, 2)),
            (fraction(2, 1), fraction(3, 1))
        );
    }

    #[test]
    fn current_road_condition_changes_the_next_answer() {
        let rules_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(rules_path).unwrap()).unwrap();
        let step = LandStep {
            length_mm: fraction(600_000, 1),
            rise_mm: 0,
            ground_from: 0,
            ground_to: 0,
        };
        let measure = LandMeasure::from_steps(&[step], 20);
        let way = LandWay {
            id: 1,
            from: 1,
            to: 2,
            forward: measure.clone(),
            backward: measure,
            wades: 0,
            fords: vec![],
            land_passable: true,
            tidal_length_m: None,
            tidal_wait_hours: 0,
        };
        let profile = &rules.profiles["cart"];
        let mut states = BTreeMap::from([(
            1,
            WayState {
                road: true,
                level: 0,
                condition: 1000,
            },
        )]);
        let first = land_edges(std::slice::from_ref(&way), &states, profile, &rules);
        assert_eq!(shortest_paths(1, &first)[&2].hours, fraction(1, 2));
        states.get_mut(&1).unwrap().condition = 0;
        let ruined = land_edges(std::slice::from_ref(&way), &states, profile, &rules);
        assert_eq!(shortest_paths(1, &ruined)[&2].hours, fraction(1, 1));
        states.get_mut(&1).unwrap().road = false;
        assert_eq!(
            land_edges(&[way], &states, profile, &rules)[0].hours,
            fraction(1, 1)
        );
    }

    /// CK-493 rule 6: a tidal stretch shut in every hour of its sample is not `land_passable`, so no edge is made over it; a place reached
    /// both by it and by another way keeps the other way, and a tidal stretch with a wait is an edge of the walking time and the wait.
    #[test]
    fn a_tidal_stretch_that_never_opens_makes_no_edge_and_the_other_way_stands() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
        let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let measure = LandMeasure::from_steps(&[], 20);
        let way = |id, tidal_length_m, tidal_wait_hours, land_passable| LandWay {
            id,
            from: 1,
            to: 2,
            forward: measure.clone(),
            backward: measure.clone(),
            wades: 0,
            fords: vec![],
            land_passable,
            tidal_length_m,
            tidal_wait_hours,
        };
        let profile = &rules.profiles["cart"];
        let states = BTreeMap::from([
            (
                1,
                WayState {
                    road: false,
                    level: 0,
                    condition: 0,
                },
            ),
            (
                2,
                WayState {
                    road: false,
                    level: 0,
                    condition: 0,
                },
            ),
        ]);
        // The tidal stretch alone, shut in the whole sample: no edge.
        let never = way(1, Some(0), 0, false);
        assert!(land_edges(std::slice::from_ref(&never), &states, profile, &rules).is_empty());
        // The tidal stretch of no length and a wait of 7 hours: an edge of 7 hours each way.
        let waits = way(1, Some(0), 7, true);
        let edges = land_edges(std::slice::from_ref(&waits), &states, profile, &rules);
        assert_eq!(edges.len(), 2);
        assert!(edges.iter().all(|edge| edge.hours == fraction(7, 1)));
        // Beside another way of the same two places, the shut stretch gives nothing and the other way is the route.
        let other = way(2, None, 0, true);
        let both = land_edges(&[never, other], &states, profile, &rules);
        assert_eq!(both.len(), 2);
        assert!(
            both.iter().all(|edge| edge.id / 2 == 1),
            "the other way's edges"
        );
        assert!(shortest_paths(1, &both).contains_key(&2));
    }

    #[test]
    fn itinerary_search_counts_a_whole_water_way_as_one_leg() {
        let edge = |from, to, id, time, legs: Vec<u64>, water| ItineraryEdge {
            from,
            to,
            id,
            hours: time,
            leg_ids: legs,
            water_step: water,
        };
        let edges = vec![
            edge(0, 1, 0, fraction(1, 1), vec![10], false),
            edge(0, 2, 1, fraction(0, 1), vec![20, 21], false),
            edge(2, 3, 2, fraction(1, 2), vec![], true),
            edge(3, 4, 3, fraction(1, 2), vec![], true),
            edge(4, 1, 4, fraction(0, 1), vec![22], false),
        ];
        let paths = itinerary_search(0, &edges);
        assert_eq!(paths.path(1).unwrap().legs, vec![10]);
        assert_eq!(paths.path(4).unwrap().legs, vec![20, 21]);
        assert_eq!(paths.path(4).unwrap().edges, vec![1, 2, 3]);
    }

    #[test]
    fn itinerary_water_ties_do_not_loop_on_zero_time_joins() {
        let edge = |from, to, id, hours| ItineraryEdge {
            from,
            to,
            id,
            hours,
            leg_ids: vec![],
            water_step: true,
        };
        let edges = vec![
            edge(3, 2, 0, fraction(1, 1)),
            edge(2, 1, 1, fraction(0, 1)),
            edge(1, 2, 2, fraction(0, 1)),
            edge(1, 4, 3, fraction(1, 1)),
            edge(2, 4, 4, fraction(1, 1)),
        ];
        let paths = itinerary_search(3, &edges);
        assert_eq!(paths.path(2).unwrap().edges, [0]);
        assert_eq!(paths.path(4).unwrap().edges, [0, 4]);
        let equal = vec![
            edge(0, 2, 0, fraction(1, 1)),
            edge(0, 1, 1, fraction(1, 1)),
            edge(1, 4, 2, fraction(1, 1)),
            edge(2, 4, 3, fraction(1, 1)),
        ];
        assert_eq!(itinerary_search(0, &equal).path(4).unwrap().edges, [1, 2]);
    }

    /// CK-460: a search stopped at a frontier settles exactly the states whose quickest time is at most the frontier (the states at it
    /// included, whatever the order of ties and the zero-time joins that reach them) with the itinerary a complete search gives them,
    /// forward and reverse, and says it stopped; a frontier past every state gives the complete search.
    #[test]
    fn a_search_stopped_at_a_frontier_settles_the_states_at_or_under_it_as_a_complete_search_does()
    {
        let edge = |from, to, id, hours, legs: &[u64], water| ItineraryEdge {
            from,
            to,
            id,
            hours,
            leg_ids: legs.to_vec(),
            water_step: water,
        };
        // Ties on time and on legs, zero-time joins, two ways of equal time to the state at the frontier, and states beyond it.
        let edges = vec![
            edge(0, 1, 0, fraction(1, 1), &[3], false),
            edge(0, 2, 1, fraction(1, 1), &[1], false),
            edge(1, 3, 2, fraction(0, 1), &[], true),
            edge(2, 3, 3, fraction(0, 1), &[], true),
            edge(3, 4, 4, fraction(1, 1), &[5], false),
            edge(1, 4, 5, fraction(1, 1), &[4], false),
            edge(4, 5, 6, fraction(2, 1), &[6], false),
            edge(3, 6, 7, fraction(7, 3), &[7], false),
            edge(6, 0, 8, fraction(1, 1), &[8], false),
        ];
        let complete = itinerary_search(0, &edges);
        let complete_to = itinerary_search_to(0, &edges);
        for numerator in 0..14 {
            let frontier = fraction(numerator, 3);
            let near = itinerary_search_within(0, &edges, Some(&frontier));
            let near_to = itinerary_search_to_within(0, &edges, &[], Some(&frontier));
            let mut over = false;
            for state in 0..8 {
                let (found, exact) = (near.path(state), complete.path(state));
                match exact {
                    Some(exact) if exact.hours <= frontier => {
                        let found = found.expect("a state at or under the frontier is settled");
                        assert_eq!(
                            (&found.hours, &found.legs, &found.edges),
                            (&exact.hours, &exact.legs, &exact.edges),
                            "state {state} at frontier {frontier}"
                        );
                    }
                    Some(_) => {
                        over = true;
                        assert!(found.is_none(), "state {state} is over {frontier}");
                    }
                    None => assert!(found.is_none()),
                }
                let (found, exact) = (near_to.path(state), complete_to.path(state));
                match exact {
                    Some(exact) if exact.hours <= frontier => {
                        let found = found.expect("a state at or under the frontier is settled");
                        assert_eq!(
                            (&found.hours, &found.legs, &found.edges),
                            (&exact.hours, &exact.legs, &exact.edges)
                        );
                    }
                    Some(_) | None => assert!(found.is_none()),
                }
            }
            assert_eq!(
                near.frontier().is_some(),
                over,
                "the search says it stopped exactly when a state is left over at {frontier}"
            );
        }
        let past = fraction(100, 1);
        assert!(
            itinerary_search_within(0, &edges, Some(&past))
                .frontier()
                .is_none(),
            "a search that runs out of states before its frontier is complete"
        );
    }

    /// CK-460: the search as it was before its edges were indexed and its labels left unbuilt when a float showed they could not win:
    /// every edge made a label, and every label was kept only if it beat the one held.
    fn reference_search(
        start: u64,
        edges: &[ItineraryEdge],
    ) -> BTreeMap<u64, (BigRational, Vec<u64>)> {
        type Key = (BigRational, usize, Vec<u64>, usize, u64, u64);
        let initial: Key = (fraction(0, 1), 0, Vec::new(), 0, start, 0);
        let mut pending = BTreeMap::from([(start, initial.clone())]);
        let mut queue = BinaryHeap::from([Reverse((initial, start))]);
        let mut best: BTreeMap<u64, Key> = BTreeMap::new();
        while let Some(Reverse((key, node))) = queue.pop() {
            if best.contains_key(&node) || pending.get(&node) != Some(&key) {
                continue;
            }
            pending.remove(&node);
            for edge in edges.iter().filter(|edge| edge.from == node) {
                if best.contains_key(&edge.to) {
                    continue;
                }
                let mut legs = key.2.clone();
                legs.extend_from_slice(&edge.leg_ids);
                let steps = if edge.water_step { key.3 + 1 } else { 0 };
                let candidate = (&key.0 + &edge.hours, legs.len(), legs, steps, node, edge.id);
                if pending.get(&edge.to).is_none_or(|old| candidate < *old) {
                    pending.insert(edge.to, candidate.clone());
                    queue.push(Reverse((candidate, edge.to)));
                }
            }
            best.insert(node, key);
        }
        best.keys()
            .map(|&state| {
                let mut chain = Vec::new();
                let mut at = state;
                while at != start {
                    let (_, _, _, _, previous, edge) = &best[&at];
                    chain.push(*edge);
                    at = *previous;
                }
                chain.reverse();
                (state, (best[&state].0.clone(), chain))
            })
            .collect()
    }

    /// CK-460: on graphs of many shapes, with zero-time edges, ties, water steps and times of every size, the search that indexes its
    /// edges and leaves out a label a float shows cannot win gives every state the time, legs and transitions the reference gives it, and
    /// so does the search into a state; and a frontier search agrees with it up to the frontier.
    #[test]
    fn the_indexed_search_gives_the_states_of_the_unindexed_one_on_many_graphs() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        for round in 0..60 {
            let states = 4 + next(40);
            let count = states + next(states * 4);
            let mut edges = Vec::new();
            for id in 0..count {
                let (from, to) = (next(states), next(states));
                if from == to {
                    continue;
                }
                // Times of every size: none, whole, small ratios, and ratios whose parts exceed what a float keeps.
                let hours = match next(5) {
                    0 => fraction(0, 1),
                    1 => fraction(i64::try_from(next(6)).unwrap(), 1),
                    2 => fraction(
                        i64::try_from(next(500) + 1).unwrap(),
                        i64::try_from(next(90) + 1).unwrap(),
                    ),
                    3 => BigRational::new(
                        BigInt::from(next(1 << 60) + 1) * BigInt::from(next(1 << 60) + 1),
                        BigInt::from(next(1 << 60) + 1) * BigInt::from(next(1 << 40) + 1),
                    ),
                    _ => fraction(i64::try_from(next(10) + 1).unwrap(), 4),
                };
                let legs: Vec<u64> = (0..next(3)).map(|_| next(8)).collect();
                edges.push(ItineraryEdge {
                    from,
                    to,
                    id,
                    hours,
                    leg_ids: legs,
                    water_step: next(3) == 0,
                });
            }
            let search = itinerary_search(0, &edges);
            let reference = reference_search(0, &edges);
            for state in 0..states {
                match (search.path(state), reference.get(&state)) {
                    (Some(found), Some((hours, chain))) => {
                        assert_eq!(
                            (&found.hours, &found.edges),
                            (hours, chain),
                            "round {round}, state {state}"
                        );
                    }
                    (None, None) => {}
                    _ => panic!(
                        "round {round}: state {state} is reached by one search and not the other"
                    ),
                }
            }
            // The search into a state, and a frontier, agree with the complete forward search on the times of the states they settle.
            let into = itinerary_search_to(0, &edges);
            let frontier = fraction(i64::try_from(next(60)).unwrap(), 7);
            let near = itinerary_search_within(0, &edges, Some(&frontier));
            for state in 0..states {
                if let Some(path) = search.path(state)
                    && path.hours <= frontier
                {
                    let found = near.path(state).expect("settled at or under the frontier");
                    assert_eq!((found.hours, found.edges), (path.hours, path.edges));
                }
                if let Some(path) = into.path(state) {
                    // The way into the target from this state takes the time the forward search from this state takes.
                    let forward = itinerary_search(state, &edges).path(0).expect("reached");
                    assert_eq!(path.hours, forward.hours, "round {round}, state {state}");
                }
            }
        }
    }

    #[test]
    fn itinerary_compares_exact_times_before_display_and_orders_equal_legs() {
        let edge = |to, id, hours, leg| ItineraryEdge {
            from: 0,
            to,
            id,
            hours,
            leg_ids: vec![leg],
            water_step: false,
        };
        let paths = itinerary_search(
            0,
            &[
                edge(1, 0, fraction(1001, 1000), 1),
                edge(1, 1, fraction(2000, 1999), 9),
                edge(2, 2, fraction(1, 1), 5),
                edge(2, 3, fraction(1, 1), 2),
            ],
        );
        assert_eq!(paths.path(1).unwrap().edges, [1]);
        assert_eq!(shown_hours(&paths.path(1).unwrap().hours), BigInt::from(2));
        assert_eq!(paths.path(2).unwrap().edges, [3]);
    }

    fn plain_edge(
        from: u64,
        to: u64,
        id: u64,
        hours: i64,
        legs: &[u64],
        water: bool,
    ) -> ItineraryEdge {
        ItineraryEdge {
            from,
            to,
            id,
            hours: fraction(hours, 1),
            leg_ids: legs.to_vec(),
            water_step: water,
        }
    }

    #[test]
    fn the_search_into_a_state_breaks_equal_ways_in_the_order_they_are_travelled() {
        // Two ways from 0 to 3 of equal time and equal length, whose legs are [1, 9] and [2, 3] in the order travelled. The forward search
        // takes the first; a search from 3 over the edges turned round would compare [9, 1] with [3, 2] and take the second.
        let edges = [
            plain_edge(0, 1, 10, 1, &[1], false),
            plain_edge(1, 3, 11, 1, &[9], false),
            plain_edge(0, 2, 12, 1, &[2], false),
            plain_edge(2, 3, 13, 1, &[3], false),
        ];
        let forward = itinerary_search(0, &edges).path(3).unwrap();
        assert_eq!(
            (forward.legs.clone(), forward.edges.clone()),
            (vec![1, 9], vec![10, 11])
        );
        let into = itinerary_search_to(3, &edges).path(0).unwrap();
        assert_eq!(
            (into.legs, into.edges, into.hours),
            (forward.legs, forward.edges, forward.hours)
        );
    }

    #[test]
    fn the_search_into_a_state_gives_each_state_the_time_and_the_legs_a_forward_search_from_it_gives()
     {
        // Small graphs with many ties (hours of 0 to 2, a few leg keys, some water steps), each state read against its own forward search:
        // the same exact time and the same legs in the order travelled (the edges between may differ among ways of equal time and legs).
        let mut seed = 0x2545_f491_u64;
        let mut roll = move |below: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for _ in 0..60 {
            let nodes = 6 + roll(3);
            let mut edges = Vec::new();
            for id in 0..(nodes * 3) {
                let (from, to) = (roll(nodes), roll(nodes));
                if from == to {
                    continue;
                }
                let legs: Vec<u64> = (0..roll(3)).map(|_| roll(12)).collect();
                // A transition that starts no leg and takes no time never ties two ways in the game.
                let hours = i64::try_from(roll(3)).unwrap() + i64::from(legs.is_empty());
                edges.push(plain_edge(from, to, id, hours, &legs, roll(2) == 0));
            }
            let target = roll(nodes);
            let into = itinerary_search_to(target, &edges);
            for start in 0..nodes {
                let forward = itinerary_search(start, &edges).path(target);
                let reverse = into.path(start);
                assert_eq!(
                    forward.as_ref().map(|path| (&path.hours, &path.legs)),
                    reverse.as_ref().map(|path| (&path.hours, &path.legs)),
                    "from {start} to {target} over {edges:?}"
                );
            }
        }
    }

    #[test]
    fn equal_time_water_ways_into_a_landing_have_the_forward_time_and_legs_and_the_reverse_tie_rule_is_fixed()
     {
        // One water step of two hours, or two of one hour each, into the same landing (the shape the application builds: water steps
        // start no leg, the landing starts one). A forward search keeps the direct step; the search into the landing has its own fixed
        // rule among such ways, and either way is two hours and the landing's leg. What it chooses is the same every time.
        let edges = [
            plain_edge(0, 2, 0, 2, &[], true),
            plain_edge(0, 1, 1, 1, &[], true),
            plain_edge(1, 2, 2, 1, &[], true),
            plain_edge(2, 3, 3, 0, &[7], false),
        ];
        let forward = itinerary_search(0, &edges).path(3).unwrap();
        assert_eq!(forward.edges, [0, 3]);
        let first = itinerary_search_to(3, &edges).path(0).unwrap();
        let again = itinerary_search_to(3, &edges).path(0).unwrap();
        assert_eq!((&first.hours, &first.legs), (&forward.hours, &forward.legs));
        assert_eq!(first.hours, fraction(2, 1));
        assert!(
            first.edges == [0, 3] || first.edges == [1, 2, 3],
            "{:?}",
            first.edges
        );
        assert_eq!(first.edges, again.edges, "the rule is fixed");
    }
}
