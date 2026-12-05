//! The tide at a place and an hour, computed in whole numbers from the game's clock (CK-493).
//!
//! The height is a sum of cosine waves, one for each component of the rules, weighted by the place's latitude (the idealised ocean's
//! equilibrium tide) and turned by its longitude. Nothing of it is saved or loaded: it is worked out from the clock whenever it is
//! asked for. A tidal stretch is open in an hour when the height is at or under a level of the place's greatest height.
//!
//! Every division is to the nearest whole number, a half going away from zero. The cosine is the weather rules' table (millionths at
//! tenth-degree steps) interpolated linearly, so the arithmetic is the same on every machine.

use serde::Deserialize;
use std::sync::{Arc, OnceLock};

/// Millionths of a degree in a whole turn.
const TURN: i128 = 360_000_000;
/// The table's step: a tenth of a degree, in millionths of a degree.
const STEP: i128 = 100_000;
/// The number of cosines in the table (the weather rules' length).
pub const COSINES: usize = 3600;
/// The hours of a tidal stretch's sample: a year of 365.25 days (CK-493 rule 6).
pub const SAMPLE_HOURS: u64 = 8766;

/// How often a component repeats in a day, which sets how far longitude turns it.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TideKind {
    /// Twice a day: turned by twice the longitude.
    TwiceDaily,
    /// Once a day: turned by the longitude.
    Daily,
    /// A long period: not turned by longitude.
    Long,
}

impl TideKind {
    /// How many turns of longitude the component's angle takes.
    const fn turns(self) -> i128 {
        match self {
            Self::TwiceDaily => 2,
            Self::Daily => 1,
            Self::Long => 0,
        }
    }
}

/// One wave of the tide.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TideComponent {
    /// Its name, for the reader of the rules.
    pub name: String,
    /// Its kind.
    pub kind: TideKind,
    /// Its speed in millionths of a degree an hour.
    pub speed_millionths: u64,
    /// Its strength in thousandths.
    pub strength: u64,
}

/// The tide's rules: the components, the one number that strengthens the twice-daily waves, and the level a strand opens at.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TideRules {
    /// The twice-daily weight at the equator, in thousandths (a placeholder the owner sets, r38).
    pub twice_daily_gain_thousandths: u64,
    /// The level, from -1000 to 1000, of the greatest height at or under which a tidal stretch is open (a placeholder the owner
    /// sets); 0 is the middle level.
    pub open_thousandths: i64,
    /// The components.
    pub components: Vec<TideComponent>,
}

/// The rules with the cosine table they are computed by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tide {
    rules: TideRules,
    cosine: Arc<[i64]>,
}

/// What a place fixes of its tide: each component's weight, the longitude and the greatest height.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TidePlace {
    weights: Vec<i128>,
    longitude: i128,
    greatest: i64,
}

/// The nearest whole number to `numerator / denominator` (a positive denominator), a half going away from zero.
const fn round_div(numerator: i128, denominator: i128) -> i128 {
    if numerator >= 0 {
        (2 * numerator + denominator) / (2 * denominator)
    } else {
        -((-2 * numerator + denominator) / (2 * denominator))
    }
}

/// The most components a tide's rules hold.
pub const MOST_COMPONENTS: usize = 256;
/// The greatest `twice_daily_gain_thousandths`: a weight of a million times the gain over a thousand fits every sum below.
pub const MOST_GAIN: u64 = 1_000_000;
/// The greatest strength of a component, in thousandths.
pub const MOST_STRENGTH: u64 = 1_000_000_000;
/// The greatest speed of a component, in millionths of a degree an hour (a thousand turns an hour).
pub const MOST_SPEED: u64 = 360_000_000_000;

impl TideRules {
    /// Check the rules. The bounds keep every product of the arithmetic exactly representable: a weight is at most
    /// `MOST_GAIN x 1,000` millionths (a billion), so one component's numerator is at most `10^9 x MOST_STRENGTH x 10^6 = 10^24`, a
    /// height or the greatest height at most `MOST_COMPONENTS x 10^12`, and the comparison of a height with the level at most
    /// `10^18`: nothing saturates and nothing overflows an `i128` (or the `i64` a height is returned in).
    ///
    /// # Errors
    /// Returns a message for a level outside -1000 to 1000, too many components, a gain, strength or speed over its bound, or a
    /// component with no speed.
    pub fn validate(&self) -> Result<(), String> {
        if !(-1000..=1000).contains(&self.open_thousandths) {
            return Err("tide: open_thousandths is outside -1000 to 1000".into());
        }
        if self.twice_daily_gain_thousandths > MOST_GAIN {
            return Err(format!(
                "tide: twice_daily_gain_thousandths is over {MOST_GAIN}"
            ));
        }
        if self.components.len() > MOST_COMPONENTS {
            return Err(format!("tide: more than {MOST_COMPONENTS} components"));
        }
        for component in &self.components {
            if component.speed_millionths == 0 {
                return Err(format!("tide: component {} has no speed", component.name));
            }
            if component.speed_millionths > MOST_SPEED {
                return Err(format!(
                    "tide: component {} has a speed over {MOST_SPEED}",
                    component.name
                ));
            }
            if component.strength > MOST_STRENGTH {
                return Err(format!(
                    "tide: component {} has a strength over {MOST_STRENGTH}",
                    component.name
                ));
            }
        }
        Ok(())
    }
}

impl Tide {
    /// The tide of these rules over a cosine table.
    ///
    /// # Errors
    /// Returns a message for invalid rules, a table that is not 3,600 cosines or one with a cosine outside ±1,000,000.
    pub fn new(rules: TideRules, cosine: &[i64]) -> Result<Self, String> {
        rules.validate()?;
        if cosine.len() != COSINES {
            return Err("tide: the cosine table is not 3,600 long".into());
        }
        // The weather rules' own range: the bounds of the arithmetic hold for a table inside it, and for no other.
        if cosine
            .iter()
            .any(|value| !(-1_000_000..=1_000_000).contains(value))
        {
            return Err("tide: a cosine is outside -1,000,000 to 1,000,000".into());
        }
        Ok(Self {
            rules,
            cosine: cosine.into(),
        })
    }

    /// The tide of these rules over the shipped weather rules' cosine table, which is the table the rules name (CK-493 rule 3).
    ///
    /// # Errors
    /// Returns a message for invalid rules.
    pub fn shipped(rules: TideRules) -> Result<Self, String> {
        static TABLE: OnceLock<Arc<[i64]>> = OnceLock::new();
        let cosine = TABLE.get_or_init(|| {
            crate::weather::WeatherRules::parse(include_str!("../../../assets/game/weather.toml"))
                .map_or_else(|_| Arc::from([]), |weather| Arc::from(weather.cosine))
        });
        rules.validate()?;
        if cosine.len() != COSINES {
            return Err("tide: the shipped cosine table is not 3,600 long".into());
        }
        Ok(Self {
            rules,
            cosine: Arc::clone(cosine),
        })
    }

    /// The rules.
    #[must_use]
    pub const fn rules(&self) -> &TideRules {
        &self.rules
    }

    /// The cosine of an angle in whole millionths of a degree, of any sign, in millionths.
    fn cos(&self, angle: i128) -> i128 {
        let reduced = angle.rem_euclid(TURN);
        let index = usize::try_from(reduced / STEP).unwrap_or(0);
        let rest = reduced % STEP;
        let low = i128::from(self.cosine[index]);
        let high = i128::from(self.cosine[(index + 1) % COSINES]);
        low + round_div((high - low) * rest, STEP)
    }

    /// What the latitude and longitude of a place (in ten-thousandths of a degree, north and east positive) fix of its tide.
    #[must_use]
    pub fn place(&self, latitude_e4: i32, longitude_e4: i32) -> TidePlace {
        let latitude = i128::from(latitude_e4) * 100;
        let longitude = i128::from(longitude_e4) * 100;
        let c = self.cos(latitude);
        let cos2 = round_div(c * c, 1_000_000);
        let sin2 = 1_000_000 - cos2;
        let gain = i128::from(self.rules.twice_daily_gain_thousandths);
        let weights: Vec<i128> = self
            .rules
            .components
            .iter()
            .map(|component| match component.kind {
                TideKind::TwiceDaily => round_div(gain * cos2, 1000),
                TideKind::Daily => self.cos(90_000_000 - 2 * latitude),
                TideKind::Long => round_div(3 * sin2 - 1_000_000, 2),
            })
            .collect();
        let greatest: i128 = self
            .rules
            .components
            .iter()
            .zip(&weights)
            .map(|(component, weight)| {
                round_div(weight.abs() * i128::from(component.strength), 1_000_000)
            })
            .sum();
        TidePlace {
            weights,
            longitude,
            greatest: i64::try_from(greatest).unwrap_or(i64::MAX),
        }
    }

    /// The height of the tide at a place in an hour of the game's clock, in the units of the strengths.
    #[must_use]
    pub fn height(&self, place: &TidePlace, hour: u64) -> i64 {
        let total: i128 = self
            .rules
            .components
            .iter()
            .zip(&place.weights)
            .map(|(component, weight)| {
                let angle = i128::from(component.speed_millionths) * i128::from(hour)
                    + component.kind.turns() * place.longitude;
                round_div(
                    weight * i128::from(component.strength) * self.cos(angle),
                    1_000_000_000_000,
                )
            })
            .sum();
        // The rules' bounds keep the sum far inside an i64 (`TideRules::validate`).
        i64::try_from(total).unwrap_or(if total < 0 { i64::MIN } else { i64::MAX })
    }

    /// Whether a tidal stretch at a place is open in an hour: the height is at or under the rules' level of the greatest height.
    #[must_use]
    pub fn is_open(&self, place: &TidePlace, hour: u64) -> bool {
        i128::from(self.height(place, hour)) * 1000
            <= i128::from(self.rules.open_thousandths) * i128::from(place.greatest)
    }

    /// The longest run of shut hours in the sample of `SAMPLE_HOURS` hours from `start`, a run counted within the sample only; `None`
    /// when the stretch is shut in every hour of it (CK-493 rule 6).
    #[must_use]
    pub fn worst_wait(&self, place: &TidePlace, start: u64) -> Option<u64> {
        let mut longest = 0;
        let mut run = 0;
        let mut opens = false;
        for hour in start..start.saturating_add(SAMPLE_HOURS) {
            if self.is_open(place, hour) {
                opens = true;
                run = 0;
            } else {
                run += 1;
                longest = longest.max(run);
            }
        }
        opens.then_some(longest)
    }
}

impl TidePlace {
    /// The greatest height of the place: the sum over the components of the size of the weight times the strength.
    #[must_use]
    pub const fn greatest(&self) -> i64 {
        self.greatest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{travel::TravelRules, weather::WeatherRules};

    const INISHKEEL: (i32, i32) = (548_475, -84_512);
    const ILLAUNLOUGHAN: (i32, i32) = (518_866, -103_734);
    const GREENWICH: (i32, i32) = (0, 0);
    /// The hour the rhythm tests start at (the owner's worked example).
    const FROM: u64 = 6_730_272;

    fn shipped_rules() -> TideRules {
        TravelRules::parse(include_str!("../../../assets/game/travel.toml"))
            .unwrap()
            .tide
    }

    fn with(rules: TideRules) -> Tide {
        let weather =
            WeatherRules::parse(include_str!("../../../assets/game/weather.toml")).unwrap();
        let tide = Tide::new(rules.clone(), &weather.cosine).unwrap();
        assert_eq!(tide, Tide::shipped(rules).unwrap());
        tide
    }

    fn shipped() -> Tide {
        with(shipped_rules())
    }

    fn heights(tide: &Tide, at: (i32, i32), from: u64, count: u64) -> Vec<i64> {
        let place = tide.place(at.0, at.1);
        (from..from + count)
            .map(|hour| tide.height(&place, hour))
            .collect()
    }

    /// Rule 3's worked values, as the spec gives them.
    #[test]
    fn the_worked_values_of_the_arithmetic_hold() {
        let tide = shipped();
        let equator = tide.place(0, 0);
        assert_eq!(
            equator.weights,
            [
                3_000_000, 3_000_000, 3_000_000, 3_000_000, 0, 0, 0, 0, -500_000, -500_000,
                -500_000
            ]
        );
        assert_eq!(equator.greatest(), 5_017);
        for (hour, height) in [(0, 4_703), (1, 4_085), (87_649_415, 3_940)] {
            assert_eq!(tide.height(&equator, hour), height, "hour {hour}");
        }
        let north = tide.place(548_500, -84_500);
        assert_eq!(north.weights[0], 994_353);
        assert_eq!(north.weights[4], 941_471);
        assert_eq!(north.weights[8], 502_824);
        assert_eq!(north.greatest(), 2_857);
        assert_eq!(tide.height(&north, FROM), -398);
        let south = tide.place(-333_333, 1_512_167);
        assert_eq!(south.weights[0], 2_094_120);
        assert_eq!(south.weights[4], -918_215);
        assert_eq!(south.weights[8], -47_060);
        assert_eq!(south.greatest(), 4_468);
        assert_eq!(tide.height(&south, 1_234_567), -2_494);
    }

    /// The heights and greatest heights at further places and hours, recorded from an independent computation of the same arithmetic: an
    /// angle off the table's steps (the last two places), a southern latitude, the two shipped places and an hour late in year 9999.
    #[test]
    fn heights_at_further_places_and_hours_are_the_recorded_ones() {
        const HOURS: [u64; 7] = [0, 1, 13, 6_730_272, 1_234_567, 87_649_415, 87_650_999];
        let recorded: [((i32, i32), i64, [i64; 7]); 6] = [
            (
                GREENWICH,
                5_017,
                [4_703, 4_085, 4_365, -1_539, -1_263, 3_940, -656],
            ),
            (
                INISHKEEL,
                2_857,
                [2_775, 2_814, 671, -398, -915, 2_413, -709],
            ),
            (
                ILLAUNLOUGHAN,
                3_108,
                [2_969, 3_084, 853, -554, -1_081, 2_653, -796],
            ),
            (
                (-333_333, 1_512_167),
                4_468,
                [2_735, 4_003, 1_679, -1_723, -2_494, 3_267, -1_531],
            ),
            (
                (123_457, -987_651),
                5_254,
                [-4_631, -4_626, -4_731, 1_518, 2_311, -4_041, 1_635],
            ),
            (
                (-851_234, 1_799_999),
                539,
                [539, 528, 144, 150, -163, 246, -231],
            ),
        ];
        let tide = shipped();
        for (at, greatest, expected) in recorded {
            let place = tide.place(at.0, at.1);
            assert_eq!(place.greatest(), greatest, "greatest at {at:?}");
            for (hour, height) in HOURS.into_iter().zip(expected) {
                assert_eq!(tide.height(&place, hour), height, "{at:?} hour {hour}");
            }
        }
    }

    #[test]
    fn rounding_goes_away_from_zero_at_a_half() {
        assert_eq!(round_div(5, 2), 3);
        assert_eq!(round_div(-5, 2), -3);
        assert_eq!(round_div(4, 2), 2);
        assert_eq!(round_div(-1, 3), 0);
        assert_eq!(round_div(-2, 3), -1);
        assert_eq!(round_div(1, 2), 1);
        assert_eq!(round_div(-1, 2), -1);
    }

    /// Two turns of longitude (90 degrees east) are half a period of the twice-daily M2: its height is the opposite at every hour.
    #[test]
    fn m2_at_ninety_east_is_the_opposite_of_m2_at_greenwich() {
        let mut rules = shipped_rules();
        rules.components.retain(|component| component.name == "M2");
        let tide = with(rules);
        let here = heights(&tide, (0, 0), 0, 48);
        let there = heights(&tide, (0, 900_000), 0, 48);
        assert!(here.iter().any(|height| *height != 0));
        for (hour, (a, b)) in here.iter().zip(&there).enumerate() {
            assert_eq!(*a, -*b, "hour {hour}");
        }
    }

    /// The lows over 720 hours, counted on the heights at whole hours (an hour lower than the one before and not higher than the one
    /// after): a little over two a day.
    #[test]
    fn a_month_holds_between_54_and_62_lows_at_each_place() {
        let tide = shipped();
        for at in [INISHKEEL, ILLAUNLOUGHAN, GREENWICH] {
            let series = heights(&tide, at, FROM - 1, 722);
            let lows = series
                .windows(3)
                .filter(|three| three[1] < three[0] && three[1] <= three[2])
                .count();
            assert!((54..=62).contains(&lows), "{at:?}: {lows} lows");
        }
    }

    /// Springs and neaps: the days whose range is not under the day before's, over the day after's and over the mean are 12 to 17 days
    /// apart.
    #[test]
    fn springs_come_twelve_to_seventeen_days_apart() {
        let tide = shipped();
        for at in [INISHKEEL, ILLAUNLOUGHAN, GREENWICH] {
            let place = tide.place(at.0, at.1);
            let ranges: Vec<i64> = (0..60_u64)
                .map(|day| {
                    let day_heights: Vec<i64> = (0..=24)
                        .map(|hour| tide.height(&place, FROM + day * 24 + hour))
                        .collect();
                    day_heights.iter().max().unwrap() - day_heights.iter().min().unwrap()
                })
                .collect();
            let total: i64 = ranges.iter().sum();
            let springs: Vec<usize> = (1..59)
                .filter(|&day| {
                    ranges[day] >= ranges[day - 1]
                        && ranges[day] > ranges[day + 1]
                        && ranges[day] * 60 > total
                })
                .collect();
            assert!(springs.len() >= 3, "{at:?}: springs on days {springs:?}");
            for pair in springs.windows(2) {
                assert!(
                    (12..=17).contains(&(pair[1] - pair[0])),
                    "{at:?}: {springs:?}"
                );
            }
        }
    }

    /// A fixture of two daily waves at 45 degrees north (weight 1,000,000), so that the greatest height is 2,000 and the two are never
    /// both at their lowest in the same hour of the sample.
    fn fixture(open_thousandths: i64) -> (Tide, TidePlace) {
        let wave = |name: &str, speed_millionths| TideComponent {
            name: name.into(),
            kind: TideKind::Daily,
            speed_millionths,
            strength: 1000,
        };
        let tide = with(TideRules {
            twice_daily_gain_thousandths: 0,
            open_thousandths,
            components: vec![wave("K1", 15_041_069), wave("O1", 13_943_035)],
        });
        let place = tide.place(450_000, 1_234);
        (tide, place)
    }

    #[test]
    fn an_hour_at_the_level_is_open_and_a_unit_over_is_shut() {
        // The level times the greatest height (2,000) over 1,000 is twice the level: an even height is exactly at one.
        let (probe, place) = fixture(0);
        assert_eq!(place.greatest(), 2000);
        let (hour, height) = (0..200)
            .map(|hour| (hour, probe.height(&place, hour)))
            .find(|(_, height)| *height > 100 && height % 2 == 0)
            .unwrap();
        let (tide, place) = fixture(height / 2);
        assert!(tide.is_open(&place, hour), "at the level");
        let (tide, place) = fixture(height / 2 - 1);
        assert!(!tide.is_open(&place, hour), "two units over the level");
        let (hour, height) = (0..200)
            .map(|hour| (hour, probe.height(&place, hour)))
            .find(|(_, height)| *height > 100 && height % 2 == 1)
            .unwrap();
        let (tide, place) = fixture((height - 1) / 2);
        assert!(!tide.is_open(&place, hour), "a unit over the level");
        let (tide, place) = fixture((height + 1) / 2);
        assert!(tide.is_open(&place, hour), "a unit under the level");
    }

    #[test]
    fn the_extreme_levels_open_every_hour_or_none() {
        let (tide, place) = fixture(1000);
        assert!((0..SAMPLE_HOURS).all(|hour| tide.is_open(&place, hour)));
        assert_eq!(tide.worst_wait(&place, 0), Some(0));
        let (tide, place) = fixture(-1000);
        assert!(!(0..SAMPLE_HOURS).any(|hour| tide.is_open(&place, hour)));
        assert_eq!(tide.worst_wait(&place, 0), None);
    }

    /// The worst wait is the longest run of shut hours in the sample, a run at either end counted within the sample only.
    #[test]
    fn the_worst_wait_is_the_longest_shut_run_of_the_sample() {
        let tide = shipped();
        for at in [INISHKEEL, ILLAUNLOUGHAN, GREENWICH] {
            let place = tide.place(at.0, at.1);
            for start in [0, FROM, 87_649_415] {
                let mut longest = 0_u64;
                let mut run = 0_u64;
                for hour in start..start + SAMPLE_HOURS {
                    if tide.is_open(&place, hour) {
                        run = 0;
                    } else {
                        run += 1;
                        longest = longest.max(run);
                    }
                }
                assert_eq!(tide.worst_wait(&place, start), Some(longest));
                assert!(
                    (1..=30).contains(&longest),
                    "{at:?} from {start}: a shut run of {longest} hours"
                );
            }
        }
    }

    #[test]
    fn rules_that_give_the_old_fixed_wait_are_refused_by_name() {
        let source = include_str!("../../../assets/game/travel.toml").replace(
            "transfer_thousandths = 2000",
            "transfer_thousandths = 2000\ntide_thousandths = 6000",
        );
        let error = TravelRules::parse(&source).unwrap_err();
        assert!(error.contains("tide_thousandths"), "{error}");
    }

    /// A legacy rules file has the removed key and no `[tide]` table: it is refused by the key's name, not as a missing table.
    #[test]
    fn a_legacy_file_with_the_old_key_and_no_tide_table_is_refused_by_the_key() {
        let source = include_str!("../../../assets/game/travel.toml");
        let legacy = source.split("\n[tide]").next().unwrap().replace(
            "transfer_thousandths = 2000",
            "transfer_thousandths = 2000\ntide_thousandths = 6000",
        );
        let profiles = source.split("\n[ground]").nth(1).unwrap();
        let error = TravelRules::parse(&format!("{legacy}\n[ground]{profiles}")).unwrap_err();
        assert!(error.contains("tide_thousandths"), "{error}");
    }

    /// The bounds that keep the arithmetic exact: a gain, strength, speed or number of components over them is refused when the rules load.
    #[test]
    fn a_tide_beyond_the_bounds_of_exact_arithmetic_is_refused() {
        let good = shipped_rules();
        let mut gain = good.clone();
        gain.twice_daily_gain_thousandths = 1_000_000_000_000_000;
        assert!(
            gain.validate()
                .unwrap_err()
                .contains("twice_daily_gain_thousandths")
        );
        let mut strong = good.clone();
        strong.components[0].strength = 1_000_000_000_000_000_000;
        assert!(strong.validate().unwrap_err().contains("strength"));
        let mut fast = good.clone();
        fast.components[0].speed_millionths = u64::MAX;
        assert!(fast.validate().unwrap_err().contains("speed"));
        let mut many = good.clone();
        many.components = vec![good.components[0].clone(); MOST_COMPONENTS + 1];
        assert!(many.validate().unwrap_err().contains("components"));
        // And through the file, as the game loads it.
        let source = include_str!("../../../assets/game/travel.toml").replace(
            "twice_daily_gain_thousandths = 3000",
            "twice_daily_gain_thousandths = 1000000000000000",
        );
        assert!(TravelRules::parse(&source).is_err());
    }

    /// At the bounds nothing overflows or saturates: the heights and the comparison are the exact ones. One twice-daily component of the
    /// greatest gain and strength at the equator weighs a billion millionths, so its height at hour 0 is `10^12`, which is also the
    /// place's greatest height; the strand is open at the level 1000 (equal) and shut a thousandth under it.
    #[test]
    fn the_bounds_themselves_are_exact_and_not_saturated() {
        let at_bounds = |level| {
            with(TideRules {
                twice_daily_gain_thousandths: MOST_GAIN,
                open_thousandths: level,
                components: vec![TideComponent {
                    name: "M2".into(),
                    kind: TideKind::TwiceDaily,
                    speed_millionths: MOST_SPEED,
                    strength: MOST_STRENGTH,
                }],
            })
        };
        let tide = at_bounds(1000);
        let place = tide.place(0, 0);
        assert_eq!(place.greatest(), 1_000_000_000_000);
        assert_eq!(tide.height(&place, 0), 1_000_000_000_000);
        assert!(
            tide.is_open(&place, 0),
            "equal to the level times the greatest"
        );
        let tide = at_bounds(999);
        assert!(
            !tide.is_open(&tide.place(0, 0), 0),
            "a thousandth over the level"
        );
        // The speed at its bound over the last hour of the calendar stays inside an i128 (and so does the sum of all the components).
        let place = tide.place(0, 0);
        let _ = tide.height(&place, 87_658_000);
    }

    /// A table the right length with an entry outside the weather rules' range is refused at the public constructor and the parser, and
    /// the largest legal table is computed exactly.
    #[test]
    fn a_cosine_table_outside_the_range_is_refused_at_the_public_boundary() {
        let weather =
            WeatherRules::parse(include_str!("../../../assets/game/weather.toml")).unwrap();
        for bad in [i64::MAX, 1_000_001, -1_000_001, i64::MIN] {
            let mut table = weather.cosine.clone();
            table[5] = bad;
            assert!(
                Tide::new(shipped_rules(), &table)
                    .unwrap_err()
                    .contains("cosine")
            );
            let source = include_str!("../../../assets/game/travel.toml");
            assert!(TravelRules::parse_with_cosine(source, &table).is_err());
        }
        let full = vec![1_000_000; COSINES];
        let tide = Tide::new(shipped_rules(), &full).unwrap();
        let place = tide.place(0, 0);
        assert!(tide.height(&place, 87_650_999) >= 0);
        assert!(tide.place(900_000, 0).greatest() >= 0);
    }

    /// The table the tide is computed over is the one given: a distinct table (the shipped one with an entry changed inside the accepted
    /// range) gives other heights, and `TravelRules::parse_with_cosine` computes its `tide()` over it.
    #[test]
    fn the_tide_is_computed_over_the_table_it_is_given() {
        let weather =
            WeatherRules::parse(include_str!("../../../assets/game/weather.toml")).unwrap();
        let mut table = weather.cosine.clone();
        // A tenth-degree step the shipped equator's hour 1 angle falls in (28.984104 degrees: index 289).
        table[289] += 100_000;
        let source = include_str!("../../../assets/game/travel.toml");
        let ours = TravelRules::parse_with_cosine(source, &table).unwrap();
        let shipped = TravelRules::parse(source).unwrap();
        assert_eq!(shipped.tide(), Tide::shipped(shipped.tide.clone()).unwrap());
        let (ours_tide, shipped_tide) = (ours.tide(), shipped.tide());
        let (a, b) = (ours_tide.place(0, 0), shipped_tide.place(0, 0));
        assert_ne!(
            ours_tide.height(&a, 1),
            shipped_tide.height(&b, 1),
            "the given table, not the embedded one, decides the height"
        );
        assert_eq!(
            ours_tide.height(&a, 0),
            shipped_tide.height(&b, 0),
            "an hour the entry does not touch"
        );
        assert!(TravelRules::parse_with_cosine(source, &table[..3599]).is_err());
    }

    #[test]
    fn a_level_outside_the_range_is_refused() {
        let mut rules = shipped_rules();
        rules.open_thousandths = 1001;
        assert!(rules.validate().is_err());
    }
}
