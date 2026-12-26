//! Life-cycle data: death, majority, marriageable age, relations, conception and name pools (CK-364, characters slice 5a).
//!
//! Nothing here uses floating point. A decimal is read from its digits and stored as an exact integer: a probability or a factor in
//! parts per billion, a per-point value in millionths, every other quantity in thousandths. The `[marriage.*]` tables are read and
//! validated here (CK-366), and so are `[upbringing]` and `[nutrition]` (CK-367). `names.toml` also holds the namesake rules (CK-365) and `epithets.toml` the epithets (CK-365).
#![deny(clippy::float_arithmetic)]

use crate::{
    DataError, EventRules, Genetics, Peoples,
    bigint::Big,
    events::{self, Epithet},
    genetics::{Node, PPB, Source, Table},
};
use std::{collections::BTreeMap, fs, path::Path};

/// The latest age death is certain from (the tables have a row for every age).
const MOST_CERTAIN_AT: u32 = 200;
/// The most years of `infant_years` and `old_doubling`.
const MOST_YEARS: u32 = 1000;
/// One in parts per billion, as a wide integer.
const ONE: u128 = 1_000_000_000;

/// The three relation modes, in the order of [`RelationRules::mode_factor`].
pub const MODES: [&str; 3] = ["trying", "neutral", "avoidance"];

/// An age in whole years for men and for women.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ages {
    /// Men.
    pub m: u32,
    /// Women.
    pub f: u32,
}

/// `[death]`: the age cause for living characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveDeathRules {
    /// Age when the age cause begins.
    pub live_age_from: u32,
    /// Annual chance at the starting age, in ppb.
    pub live_age_ppb: u32,
    /// Years over which the chance doubles.
    pub live_age_doubling: u32,
    /// Age at which a living character certainly dies.
    pub live_certain_at: u32,
    /// Age-cause powers in ppb, built from the live data.
    pub live_exponent: Vec<Big>,
}

impl LiveDeathRules {
    /// The live-character age-cause multiplier at an age, in ppb.
    #[must_use]
    pub fn live_age_factor(&self, age: u32) -> Big {
        age.checked_sub(self.live_age_from)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.live_exponent.get(offset))
            .cloned()
            .unwrap_or_default()
    }
}

/// `[generation_death]`: the all-cause curve for generated historical relatives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeathRules {
    /// The infant term at age 0, in ppb.
    pub infant_ppb: u32,
    /// Years over which the infant term falls by a factor of e (a positive whole number).
    pub infant_years: u32,
    /// The base term, in ppb.
    pub base_ppb: u32,
    /// The old-age term at `old_from`, in ppb.
    pub old_ppb: u32,
    /// The age at which the old-age term equals `old_ppb`.
    pub old_from: u32,
    /// Years for the old-age term to double (a positive whole number).
    pub old_doubling: u32,
    /// The age from which death is certain.
    pub certain_at: u32,
    /// Longevity's scaling of the old-age term per point from 10, in millionths.
    pub longevity_per_point: i64,
    /// Constitution's scaling of the base term per point from 10, in millionths.
    pub constitution_per_point: i64,
    /// Whether the pop's death multipliers apply.
    pub use_pop_curves: bool,
    /// A shown weight below this share of the rolled weight is an extreme, in thousandths. (A heavy weight is obesity, which
    /// the body rules handle, CK-459 §3.3.)
    pub weight_low: i64,
    /// The multiplier of the first step beyond the limit, in thousandths.
    pub weight_factor: i64,
    /// Added for each further 5% step, in thousandths.
    pub weight_step: i64,
    /// A mother's chance of dying at a delivery, in ppb.
    pub childbirth_ppb: u32,
    /// The tables of the infant and old-age terms, built when the data loads.
    pub tables: DeathTables,
}

/// The two tables the annual chance reads, in ppb, built from the rules when they load (CK-364 §2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeathTables {
    /// `E(a) = e^(-a / infant_years)` for every age `0..=certain_at`.
    pub infant: Vec<u64>,
    /// `P(k) = R^k` for `k = 0..=max(old_from, certain_at - old_from)`, `R` being `2^(1 / old_doubling)`.
    pub exponent: Vec<Big>,
}

/// What the annual chance of dying depends on besides the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeathInputs {
    /// Age in whole years.
    pub age: u32,
    /// The character's constitution, in thousandths.
    pub constitution: i64,
    /// The character's longevity, in thousandths.
    pub longevity: i64,
    /// The product of the pop's three death multipliers in ‰ each (`1_000_000_000` when they are all 1).
    pub pressure: u64,
    /// The weight multiplier in thousandths (`1000` for none): see [`DeathRules::weight_multiplier`].
    pub weight: i64,
}

/// `[majority]`: the age at which a character is of age.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Majority {
    /// The ages when the culture's subgroup has none of its own.
    pub default: Ages,
    /// The ages by culture subgroup (CK-356).
    pub by_group: BTreeMap<String, Ages>,
}

impl Majority {
    /// The ages of a culture subgroup.
    #[must_use]
    pub fn of_group(&self, group: &str) -> Ages {
        self.by_group.get(group).copied().unwrap_or(self.default)
    }
}

/// `[relations]`: how willing a couple is to conceive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelationRules {
    /// The factor on the monthly chance by mode (`trying`, `neutral`, `avoidance`), in ppb.
    pub mode_factor: [u64; 3],
    /// Children a couple wants, by the husband's pop type.
    pub wanted_children: BTreeMap<String, u32>,
    /// The wife's age from which the couple avoids conception.
    pub avoid_age: u32,
    /// The household's necessities (‰) below which the couple avoids conception.
    pub avoid_necessities: u32,
    /// The lust/chastity value (thousandths) at which the mode moves a step.
    pub shift_at: i64,
    /// The chance in ppb that a lover is trying for a calendar year (CK-368 §10).
    pub lover_trying_ppb: u32,
}

/// `[conception]`: the monthly chance, fecundity by age, nursing and multiple births.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConceptionRules {
    /// The monthly chance before its factors, in ppb.
    pub monthly_ppb: u32,
    /// A woman's fecundity by age: `(age, factor in ppb)` points, linear between.
    pub women: Vec<(u32, u64)>,
    /// A man's fecundity by age.
    pub men: Vec<(u32, u64)>,
    /// Months after a delivery in which she cannot conceive.
    pub nursing_months: u32,
    /// The factor for the days of abstinence of Latin Christianity, in ppb.
    pub church_abstinence_ppb: u64,
    /// The chance of twins at a delivery, in ppb.
    pub twins_ppb: u32,
    /// The chance of triplets at a delivery, in ppb.
    pub triplets_ppb: u32,
    /// The multiplier on both for a mother who shows `twin_bearer`, in thousandths.
    pub twin_bearer_milli: u32,
}

/// The patronymic words of a pool: "son of" and "daughter of".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patronym {
    /// For a son.
    pub m: String,
    /// For a daughter.
    pub f: String,
}

/// A culture's name pool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamePool {
    /// The patronymic words, when the culture uses them.
    pub patronym: Option<Patronym>,
    /// Men's names with their genitives, in file order.
    pub men: Vec<(String, String)>,
    /// Women's names, in file order.
    pub women: Vec<String>,
}

/// The kinds of relative a child may be named for, the keys of `[namesakes].order`.
pub const NAMESAKE_KINDS: [&str; 5] = [
    "father",
    "grandfather",
    "uncle",
    "fathers_friend",
    "ancestor",
];

/// `[namesakes]`: the kinds of relative tried in order, each with its base chance (CK-365).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Namesakes {
    /// `(kind, base chance in ppb)` in the order they are tried.
    pub order: Vec<(String, u32)>,
}

/// The relationships between a seeker and a candidate that the marriage score reads, the keys of a table of `[marriage.kinship]`.
pub const KIN_KINDS: [&str; 7] = [
    "parent_child",
    "sibling",
    "grandparent",
    "uncle_niece",
    "first_cousin",
    "second_cousin",
    "in_law",
];

/// `[marriage.wish]`: the yearly chance that an unmarried character of marriageable age seeks a marriage (CK-366).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriageWish {
    /// A woman's chance by age: `(age, chance in ppb)` points, linear between, the end values beyond.
    pub women: Vec<(u32, u64)>,
    /// A man's chance by age.
    pub men: Vec<(u32, u64)>,
    /// The factor `1 + per point x lust_chastity` takes per point of lust/chastity, in millionths (negative: lust raises the wish).
    pub lust_per_point: i64,
    /// The factor `1 + per point x solitary_gregarious` takes per point of solitary/gregarious, in millionths.
    pub gregarious_per_point: i64,
    /// A factor on the chance by pop type, in ppb (a pop type left out is 1).
    pub pop_type: BTreeMap<String, u64>,
}

/// `[marriage.pool]`: who a seeker may be matched with (CK-366).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriagePool {
    /// Places within this many metres of the seeker's are near.
    pub near_m: u64,
    /// Places within this many metres of the seeker's are in reach.
    pub far_m: u64,
    /// Fewer candidates than this with any chance of accepting are topped up with generated ones.
    pub min_candidates: u32,
}

/// `[marriage.score]`: how the seeker's side scores a candidate (CK-366). A "point" is the unit of the score.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriageScore {
    /// The rank of each pop type.
    pub rank: BTreeMap<String, i64>,
    /// Points per rank of difference, in thousandths.
    pub rank_gap: i64,
    /// Years of age difference without a penalty.
    pub age_gap_free: u32,
    /// Points per further year of difference, in thousandths.
    pub age_gap: i64,
    /// The weight of the seeker's opinion of the candidate (thousandths of a point), in millionths.
    pub opinion: i64,
    /// The weight of the candidate's fame (thousandths of a point), in millionths.
    pub fame: i64,
    /// The points for a candidate under marriageable age, in thousandths (read for the betrothals of L3; unused here).
    pub child_age_penalty: i64,
}

/// `[marriage.kinship]`: the points of each relationship of [`KIN_KINDS`], in thousandths and never positive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriageKinship {
    /// The numbers of each religion, all seven of them.
    pub by_religion: BTreeMap<String, BTreeMap<String, i64>>,
    /// The customs: the numbers a culture group replaces.
    pub by_group: BTreeMap<String, BTreeMap<String, i64>>,
}

impl MarriageKinship {
    /// The points of the relationship `kind` for a seeker of `religion` and of the culture group `group`: the group's custom, else the
    /// religion's number. `None` when neither gives one.
    #[must_use]
    pub fn points(&self, religion: &str, group: Option<&str>, kind: &str) -> Option<i64> {
        let custom = group.and_then(|group| self.by_group.get(group)?.get(kind));
        custom
            .or_else(|| self.by_religion.get(religion)?.get(kind))
            .copied()
    }
}

/// `[marriage.accept]`: the chance the candidate's side accepts, `clamp(base + per_score x score, 0, 0.95)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriageAccept {
    /// The chance at a score of 0, in ppb.
    pub base_ppb: u32,
    /// The change of the chance per point of score, in ppb.
    pub per_score_ppb: i64,
}

/// The `[marriage.*]` tables (CK-366).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarriageRules {
    /// `[marriage.wish]`.
    pub wish: MarriageWish,
    /// `[marriage.pool]`.
    pub pool: MarriagePool,
    /// `[marriage.score]`.
    pub score: MarriageScore,
    /// `[marriage.kinship]`.
    pub kinship: MarriageKinship,
    /// `[marriage.accept]`.
    pub accept: MarriageAccept,
}

/// `[upbringing]`: the yearly pull of a child's personality toward its household and the noise of its childhood (CK-367).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpbringingRules {
    /// A character younger than this (1..=18) is brought up on its birthday.
    pub to_age: u32,
    /// The share of the way to the household's average that a value moves each year, in ppb (0..=1).
    pub pull_ppb: u32,
    /// The spread of a vice/virtue value's yearly noise, in thousandths.
    pub noise_vice_virtue: i64,
    /// The spread of a manner value's yearly noise, in thousandths.
    pub noise_manner: i64,
}

/// `[nutrition]`: height from the food of childhood and weight that follows the food of the month (CK-367).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NutritionRules {
    /// Thousandths of a centimetre of adult height per permille of mean childhood necessities above the reference (not negative).
    pub height_per_food_milli: i64,
    /// The lowest adult height adjustment, in thousandths of a centimetre (not above 0).
    pub height_low: i64,
    /// The highest adult height adjustment, in thousandths of a centimetre (not below 0).
    pub height_high: i64,
    /// The necessities level the adjustment is measured from, in thousandths of a permille (not negative).
    pub height_reference_milli: i64,
    /// Thousandths of a centimetre of adult height per permille of the pop's protein record above the reference (not
    /// negative; zero leaves protein out of the height). CK-459 §1.5.
    pub height_per_protein_milli: i64,
    /// The protein level the adjustment is measured from, in thousandths of a permille (not negative).
    pub height_protein_reference_milli: i64,
    /// The share added per point of `gluttony_temperance` below 0, in millionths.
    pub weight_gluttony: i64,
}

/// The loaded life-cycle data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LifeCycle {
    /// `[death]`.
    pub death: LiveDeathRules,
    /// `[generation_death]`: the historical relative generator's all-cause curve.
    pub generation_death: DeathRules,
    /// `[majority]`.
    pub majority: Majority,
    /// `[marriageable]`: the ages by religion.
    pub marriageable: BTreeMap<String, Ages>,
    /// `[relations]`.
    pub relations: RelationRules,
    /// `[conception]`.
    pub conception: ConceptionRules,
    /// `[marriage.*]` (CK-366).
    pub marriage: MarriageRules,
    /// `[upbringing]` (CK-367).
    pub upbringing: UpbringingRules,
    /// `[nutrition]` (CK-367).
    pub nutrition: NutritionRules,
    /// The name pools by pool key.
    pub pools: BTreeMap<String, NamePool>,
    /// The pool key of each culture.
    pub culture_pool: BTreeMap<String, String>,
    /// `[namesakes]` of `names.toml` (CK-365).
    pub namesakes: Namesakes,
    /// The epithets of `epithets.toml`, in the order the file writes them (CK-365).
    pub epithets: Vec<Epithet>,
    /// `connections.toml`: contact, strands, orientation, passions, opinion terms and log lines (CK-368).
    pub connections: events::Connections,
    /// `generator.toml`: the recipe order, the generated past, the reference rates, languages and slots (CK-369).
    pub generator: events::Generator,
}

/// The text of the five files, each with the name errors report it by.
pub struct Files<'a> {
    /// `life-cycle.toml`: `(file name, text)`.
    pub life: (&'a str, &'a str),
    /// `names.toml`.
    pub names: (&'a str, &'a str),
    /// `epithets.toml`.
    pub epithets: (&'a str, &'a str),
    /// `connections.toml` (CK-368).
    pub connections: (&'a str, &'a str),
    /// `generator.toml` (CK-369).
    pub generator: (&'a str, &'a str),
}

/// What the life-cycle data is validated against.
pub struct Registry<'a> {
    /// The loaded character events, whose catalog, skills and deed counters an epithet's conditions are checked against (CK-365).
    pub events: &'a EventRules,
    /// The genetic rules the event data was checked against.
    pub genetics: &'a Genetics,
    /// The culture registry.
    pub peoples: &'a Peoples,
    /// The population type keys.
    pub pop_types: &'a [&'a str],
    /// The religion keys.
    pub religions: &'a [String],
}

/// The oldest age `[upbringing].to_age` may name: the age at which a character's height is final.
pub const ADULT_AGE: u32 = 18;

// ---------------------------------------------------------------------------------------------------------------------
// Death arithmetic (CK-364 §2). No floating point: the tables and the chance are exact integers over big-integer fractions.

impl DeathTables {
    /// Build both tables from the rules.
    ///
    /// `E1 = e^(-1 / infant_years)` is the alternating series summed exactly as a rational until the next term is below 10^-12,
    /// then rounded down to ppb; `E(a) = E1^a`, rounded down after each multiplication. `R` is the largest ppb value with
    /// `R^old_doubling <= 2` (an exact big-integer comparison); `P(k) = R^k`, rounded down after each multiplication.
    ///
    /// # Errors
    /// A message when an intermediate does not fit.
    pub fn build(rules: &DeathRules) -> Result<Self, String> {
        let one = ONE;
        let e1 = series_e1(rules.infant_years)?;
        let mut infant = vec![one];
        for age in 1..=rules.certain_at {
            let previous = infant[usize::try_from(age - 1).map_err(|e| e.to_string())?];
            infant.push(previous * e1 / one);
        }
        let exponent = death_powers(
            rules.old_doubling,
            rules.old_from.max(rules.certain_at - rules.old_from),
        );
        let infant = infant
            .into_iter()
            .map(|value| u64::try_from(value).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { infant, exponent })
    }
}

fn death_powers(doubling: u32, most: u32) -> Vec<Big> {
    let one = ONE;
    let limit = Big::new(2).mul(&Big::new(one).pow(doubling));
    let (mut low, mut high) = (one, 2 * one);
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if Big::new(mid).pow(doubling).cmp(&limit) == std::cmp::Ordering::Greater {
            high = mid - 1;
        } else {
            low = mid;
        }
    }
    let root = low;
    // `P(k) = P(k - 1) x R / 10^9`, rounded down, in unbounded integers, and kept so: a short doubling over a long span of ages
    // makes the powers larger than any fixed width, and the table holds them exactly.
    let mut exponent = vec![Big::new(one)];
    for _ in 1..=most {
        let previous = exponent.last().cloned().unwrap_or_default();
        let (next, _) = previous.mul(&Big::new(root)).divmod(&Big::new(one));
        exponent.push(next);
    }
    exponent
}

/// `e^(-1 / years)` in ppb, rounded down: the series `sum (-1)^n / (years^n n!)` taken exactly up to the term before the first that is
/// below 10^-12.
fn series_e1(years: u32) -> Result<u128, String> {
    let years = u128::from(years);
    // The last index N whose successor's term `1 / (years^(N+1) (N+1)!)` is below 10^-12.
    let (mut last, mut size) = (0_u128, 1_u128);
    loop {
        let next = last + 1;
        size = size
            .checked_mul(years)
            .and_then(|s| s.checked_mul(next))
            .ok_or("the infant series does not fit")?;
        if size > 1_000_000_000_000 {
            break;
        }
        last = next;
    }
    // Over the common denominator `years^N N!` the term n is `years^(N-n) (N! / n!)`.
    let denominator = Big::new(years)
        .pow(u32::try_from(last).map_err(|e| e.to_string())?)
        .mul(&Big::new(factorial(1, last)?));
    let (mut even, mut odd) = (Big::new(0), Big::new(0));
    for n in 0..=last {
        let term = Big::new(years)
            .pow(u32::try_from(last - n).map_err(|e| e.to_string())?)
            .mul(&Big::new(factorial(n + 1, last)?));
        if n % 2 == 0 {
            even = even.add(&term);
        } else {
            odd = odd.add(&term);
        }
    }
    let sum = even.sub(&odd).ok_or("the infant series is negative")?;
    let (rounded, _) = sum.mul(&Big::new(ONE)).divmod(&denominator);
    rounded
        .to_u128()
        .ok_or_else(|| "e1 does not fit".to_owned())
}

/// `from x (from + 1) x ... x to` (1 when `from > to`).
fn factorial(from: u128, to: u128) -> Result<u128, String> {
    (from..=to).try_fold(1_u128, |product, k| {
        product
            .checked_mul(k)
            .ok_or_else(|| "the infant series does not fit".to_owned())
    })
}

impl DeathRules {
    /// `E(a)`: the infant term's factor at an age, in ppb.
    #[must_use]
    pub fn infant_factor(&self, age: u32) -> u64 {
        let last = self.tables.infant.len().saturating_sub(1);
        self.tables
            .infant
            .get(usize::try_from(age).unwrap_or(last).min(last))
            .copied()
            .unwrap_or(0)
    }

    /// `G(a)`: the old-age term's factor at an age, in ppb: `P(a - old_from)` from `old_from` on, and `10^18 / P(old_from - a)` before.
    #[must_use]
    pub fn old_age_factor(&self, age: u32) -> Big {
        let power = |k: u32| {
            usize::try_from(k)
                .ok()
                .and_then(|k| self.tables.exponent.get(k))
                .cloned()
                .unwrap_or_else(|| Big::new(1))
        };
        if age >= self.old_from {
            power(age - self.old_from)
        } else {
            let (quotient, _) =
                Big::new(u128::from(PPB) * u128::from(PPB)).divmod(&power(self.old_from - age));
            quotient
        }
    }

    /// The annual chance of dying in ppb: `infant x E(a) + base x c x K + old x G(a) x l x K`, multiplied by the weight multiplier and
    /// capped at 1, as one exact rational rounded down once. `c = max(0.3, 1 + constitution_per_point x (constitution - 10))` and
    /// `l` likewise with longevity. From `certain_at` on the chance is 1.
    #[must_use]
    pub fn annual_ppb(&self, inputs: &DeathInputs) -> u32 {
        if inputs.age >= self.certain_at {
            return PPB;
        }
        let scale = |per_point: i64, value: i64| -> u128 {
            // `1 + per_point x (value - 10)` over 10^9, held at 0.3 or above: `per_point` in millionths, `value` in thousandths.
            let raw = 1_000_000_000_i128 + i128::from(per_point) * (i128::from(value) - 10_000);
            u128::try_from(raw.max(300_000_000)).unwrap_or(300_000_000)
        };
        let pressure = if self.use_pop_curves {
            u128::from(inputs.pressure)
        } else {
            ONE
        };
        let infant = Big::new(u128::from(self.infant_ppb))
            .mul(&Big::new(u128::from(self.infant_factor(inputs.age))))
            .mul(&Big::new(ONE * ONE));
        let base = Big::new(u128::from(self.base_ppb))
            .mul(&Big::new(scale(
                self.constitution_per_point,
                inputs.constitution,
            )))
            .mul(&Big::new(pressure))
            .mul(&Big::new(ONE));
        let old = Big::new(u128::from(self.old_ppb))
            .mul(&self.old_age_factor(inputs.age))
            .mul(&Big::new(scale(self.longevity_per_point, inputs.longevity)))
            .mul(&Big::new(pressure));
        let weight = Big::new(u128::try_from(inputs.weight.max(0)).unwrap_or(0));
        let numerator = infant.add(&base).add(&old).mul(&weight);
        let denominator = Big::new(ONE).pow(4).mul(&Big::new(1000));
        if numerator.cmp(&denominator) != std::cmp::Ordering::Less {
            return PPB;
        }
        let (floor, _) = numerator.mul(&Big::new(ONE)).divmod(&denominator);
        floor
            .to_u128()
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(PPB)
    }

    /// The multiplier on the whole annual chance when the shown weight is an underweight extreme of the rolled weight, in thousandths
    /// (`1000` for none): below `weight_low` of it, `weight_factor + weight_step x` the whole 5% steps further out. Obesity is not
    /// here: it is the body rules' (CK-459 §3.3).
    #[must_use]
    pub fn weight_multiplier(&self, shown: i64, rolled: i64) -> i64 {
        if rolled <= 0 {
            return 1000;
        }
        let (shown, rolled) = (i128::from(shown) * 1000, i128::from(rolled));
        let low = i128::from(self.weight_low) * rolled;
        let beyond = if shown < low {
            low - shown
        } else {
            return 1000;
        };
        let steps = beyond / (50 * rolled);
        i64::try_from(i128::from(self.weight_factor) + i128::from(self.weight_step) * steps)
            .unwrap_or(i64::MAX)
    }

    /// The monthly chance in ppb that twelve rolls give at least the annual chance `annual`: the smallest `m` with
    /// `(10^9 - m)^12 <= (10^9 - annual) x 10^99`, tested exactly. Twelve rolls overshoot the annual chance by less than twelve ppb.
    #[must_use]
    pub fn monthly_ppb(annual: u32) -> u32 {
        let target = Big::new(u128::from(PPB - annual.min(PPB))).mul(&Big::new(ONE).pow(11));
        let (mut low, mut high) = (0_u32, annual.min(PPB));
        while low < high {
            let mid = low + (high - low) / 2;
            if Big::new(u128::from(PPB - mid)).pow(12).cmp(&target) == std::cmp::Ordering::Greater {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }
}

mod loading;
