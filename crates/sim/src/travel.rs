//! Travel-time arithmetic.

use crate::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use serde::Deserialize;
use std::collections::BTreeMap;

mod graph;
mod itinerary;

pub use graph::{
    Edge, Journey, LandWay, WaterSearch, WayState, land_edges, shortest_paths, water_path,
    water_search, within_hours,
};
pub use itinerary::{
    EdgeIndex, ItineraryEdge, ItineraryPath, ItinerarySearch, ItinerarySearchTo, itinerary_search,
    itinerary_search_indexed, itinerary_search_to, itinerary_search_to_indexed,
    itinerary_search_to_within, itinerary_search_within,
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
    pub length_mm: ExactRatio,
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
pub fn land_step_mm(first: u64, second: u64, dx: i64, dy: i64) -> Option<ExactRatio> {
    let (dx, dy) = (dx.unsigned_abs(), dy.unsigned_abs());
    if dx <= 1 && dy <= 1 && dx + dy > 0 {
        Some(cell_step_mm(first, second, dx == 1 && dy == 1))
    } else if (dx == 2 && dy == 1) || (dx == 1 && dy == 2) {
        Some(cell_step_mm(first, second, false) * ExactRatio::from_signed(2236, 1000))
    } else {
        None
    }
}

/// Precomputed directional sums for a land course, independent of its current level and speed.
#[derive(Clone, Debug)]
pub struct LandMeasure {
    base: ExactRatio,
    weighted: ExactRatio,
    /// The same two sums in whole micrometres (CK-494), when every step is a whole number of them.
    whole: Option<(i128, i128)>,
}

impl LandMeasure {
    /// Measure each step once, retaining the product of climb and ground for each step.
    #[must_use]
    pub fn from_steps(steps: &[LandStep], climb_thousandths: u32) -> Self {
        let mut base = ExactRatio::ZERO;
        let mut weighted = ExactRatio::ZERO;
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
    pub fn hours(&self, level: u8, speed_m_per_hour: &ExactRatio) -> ExactRatio {
        assert!(level <= 5 && speed_m_per_hour > &ExactRatio::ZERO);
        let scaled = &self.base * BigInt::from(10_000) + &self.weighted * BigInt::from(5 - level);
        scaled / BigInt::from(10_000_000) / speed_m_per_hour
    }
}

/// Exact length of a cell-to-cell move, in millimetres.
#[must_use]
pub fn cell_step_mm(first: u64, second: u64, diagonal: bool) -> ExactRatio {
    let mean = ExactRatio::new(BigInt::from(first) + BigInt::from(second), 2.into());
    if diagonal {
        mean * ExactRatio::from_signed(1414, 1000)
    } else {
        mean
    }
}

/// Exact half-side length for a joint-to-open-water join.
#[must_use]
pub fn half_cell_mm(side: u64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(side), 2)
}

/// Exact speed for a path or a road interpolated by its current condition.
///
/// # Panics
/// Panics if a road condition exceeds 1000.
#[must_use]
pub fn land_speed(path: u64, road: u64, condition: Option<u16>) -> ExactRatio {
    match condition {
        None => ExactRatio::from(path),
        Some(condition) => {
            assert!(condition <= 1000);
            ExactRatio::new(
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
pub fn leg_time(travel: &ExactRatio, slowing: u32, delays: &ExactRatio) -> ExactRatio {
    assert!(slowing >= 1000);
    travel * ExactRatio::from_signed(i128::from(slowing), 1000) + delays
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
) -> Option<ExactRatio> {
    let walk = if approach_m == 0 {
        ExactRatio::ZERO
    } else {
        let speed = path_speed?;
        assert!(speed > 0);
        ExactRatio::from_signed(i128::from(approach_m), i128::from(speed))
    };
    let delay = ExactRatio::from_signed(i128::from(rules.transfer_thousandths), 1000);
    Some(leg_time(&walk, slowing, &delay))
}

/// Exact water travel time for a distance in millimetres and speed in metres per hour.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn water_travel_hours(length_mm: &ExactRatio, speed: u64, slowing: u32) -> ExactRatio {
    assert!(speed > 0 && slowing >= 1000);
    length_mm * ExactRatio::new(slowing.into(), BigInt::from(speed) * 1_000_000)
}

/// A lake–sea move spends half its distance at each water's speed.
///
/// # Panics
/// Panics if either speed is zero or slowing is below 1000.
#[must_use]
pub fn mixed_water_hours(
    length_mm: &ExactRatio,
    first_speed: u64,
    second_speed: u64,
    slowing: u32,
) -> ExactRatio {
    let half = length_mm / BigInt::from(2);
    water_travel_hours(&half, first_speed, slowing)
        + water_travel_hours(&half, second_speed, slowing)
}

/// Strait travel with the fixed transfer at each end.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn strait_hours(length_m: u64, speed: u64, slowing: u32, rules: &TravelRules) -> ExactRatio {
    let length = ExactRatio::from_integer(BigInt::from(length_m) * 1000);
    water_travel_hours(&length, speed, slowing)
        + ExactRatio::new(BigInt::from(rules.transfer_thousandths) * 2, 1000.into())
}

/// Tidal land travel with the worst wait the tide can give (CK-493 rule 6), in whole hours.
///
/// # Panics
/// Panics if speed is zero or slowing is below 1000.
#[must_use]
pub fn tidal_hours(length_m: u64, speed: u64, slowing: u32, wait_hours: u64) -> ExactRatio {
    assert!(speed > 0);
    let travel = ExactRatio::from_signed(i128::from(length_m), i128::from(speed));
    leg_time(&travel, slowing, &ExactRatio::from(wait_hours))
}

/// Time for a land leg including wades and each ford, whose width is in tenths of a metre.
///
/// # Panics
/// Panics for a level above five, a nonpositive speed, or slowing below 1000.
#[must_use]
pub fn land_leg_hours(
    measure: &LandMeasure,
    level: u8,
    speed: &ExactRatio,
    slowing: u32,
    wades: usize,
    ford_widths_tenths: &[u64],
    rules: &TravelRules,
) -> ExactRatio {
    let mut delay_thousandths =
        ExactRatio::from_integer(BigInt::from(wades) * rules.wade_thousandths);
    for width in ford_widths_tenths {
        delay_thousandths += BigInt::from(rules.ford_thousandths);
        delay_thousandths += ExactRatio::new(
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

/// Round an exact journey time up to the displayed whole hours.
#[must_use]
pub fn shown_hours(hours: &ExactRatio) -> BigInt {
    hours.ceil().to_integer()
}

/// Point between two map points at a proportion from zero to one.
///
/// # Panics
/// Panics if the proportion is outside zero through one.
#[must_use]
pub fn interpolate(
    from: &(ExactRatio, ExactRatio),
    to: &(ExactRatio, ExactRatio),
    proportion: &ExactRatio,
) -> (ExactRatio, ExactRatio) {
    assert!(*proportion >= ExactRatio::ZERO && *proportion <= ExactRatio::ONE);
    (
        &from.0 + (&to.0 - &from.0) * proportion,
        &from.1 + (&to.1 - &from.1) * proportion,
    )
}

#[cfg(test)]
mod tests;
