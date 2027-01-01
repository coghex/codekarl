//! Expedition configuration defaults, opening fleet rules, and exact ratio encoding.

use super::{
    BTreeMap, BigInt, BigUint, Canonical, CanonicalError, DataError, Deserialize, ExactRatio,
    Reader, Sign,
};

/// One herd species' numbers for travel: the pace it is driven at on land and the room it takes aboard a boat (section 3.2).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DrivenAnimal {
    /// The species, by its animal's good id.
    pub animal: String,
    /// Its pace on the hoof, in per-mille of walking pace.
    pub pace_pm: u32,
    /// What it takes up aboard a boat, in millilitres; its weight is its good's.
    pub aboard_ml: u64,
}

/// The numbers of an expedition that are not a vehicle's (trade spec sections 3.2 and 3.3), all rules data.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExpeditionRules {
    /// What a person's pack holds on foot, in grams.
    pub pack_g: u64,
    /// What a person's pack holds on foot, in millilitres.
    pub pack_ml: u64,
    /// Walking pace, in per-mille of itself.
    pub walking_pace_pm: u32,
    /// How many driven animals one drover looks after.
    pub animals_per_drover: u64,
    /// How much slower a vehicle goes with its full weight aboard, in per-mille of its pace (T15).
    pub full_load_slowing_pm: u32,
    /// How much slower a vehicle goes at its fewest crew than at its full, in per-mille of its pace (T25).
    pub short_crew_slowing_pm: u32,
    /// The share of its pace an expedition keeps when its supplies are gone, in per-mille (T25).
    pub no_supplies_pace_pm: u32,
    /// The hours of travel for which a vehicle uses up the units of its wear its kind gives (T23: 30 days).
    pub wear_hours: u64,
    /// Maximum expected market days accepted by a look.
    #[serde(default = "default_most_market_days")]
    pub most_market_days: u16,
    /// The driven animals' numbers, one for each herd species an expedition may take: a species with none cannot be taken (an
    /// assignment that needs them is not possible).
    #[serde(default)]
    pub animals: Vec<DrivenAnimal>,
    /// Whether traders look at all. Off in the shipped rules until part F opens a new game with its first looks (the designer, CK-433 intent
    /// answer 2026-11-26): part D's tests turn it on.
    #[serde(default)]
    pub looks: bool,
    /// The hours after its last look at which a trader looks again (r134, section 3.3: 720).
    #[serde(default = "default_look_hours")]
    pub look_hours: u64,
    /// The hours after an expedition has unloaded at which its trader looks (r158, section 3.3: 12).
    #[serde(default = "default_rest_hours")]
    pub rest_hours: u64,
    /// The travel limit of each pop type, in hours (r137, section 3.3; CK-461): the clipped way out plus the clipped way back, the wait for the
    /// noon exchange not counted. A type with none does not trade.
    #[serde(default)]
    pub limit_hours: BTreeMap<String, u64>,
    /// The visiting radius, in metres (r154, r155: 2 km): an expedition leaves home from the first point this far from its centre and
    /// arrives at the first point this near the destination's.
    #[serde(default = "default_visit_radius_m")]
    pub visit_radius_m: u64,
    /// The most people a plan on foot sends (rule 12: 4).
    #[serde(default = "default_foot_people")]
    pub foot_people: u64,
    /// The hours in a year, for the yearly test of a new vehicle (r5 3.5: 365 days).
    #[serde(default = "default_year_hours")]
    pub year_hours: u64,
    /// The numbers of the opening (CK-434, part F).
    #[serde(default)]
    pub opening: OpeningRules,
}

/// The fleets the opening gives (r141, r142): vehicle kinds by their ids, each optional so a rules file without them gives none.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OpeningFleets {
    /// A noble's land vehicle when its demesne's horses are above the standard level (the covered wagon).
    #[serde(default)]
    pub noble_horses: Option<String>,
    /// A noble's land vehicle otherwise (the ox-cart).
    #[serde(default)]
    pub noble: Option<String>,
    /// A noble's boat where its place has a landing a barge can use (the simple barge).
    #[serde(default)]
    pub barge: Option<String>,
    /// The boat of a place reached only by sea, which a noble gets if it has no barge landing (the currach).
    #[serde(default)]
    pub sea: Option<String>,
    /// A monastic pop's land vehicle (the ox-cart).
    #[serde(default)]
    pub monastic: Option<String>,
    /// A monastic pop's vehicle where its place is on an island (the currach).
    #[serde(default)]
    pub monastic_island: Option<String>,
}

/// The opening's numbers (trade spec section 10, 11b.6 and 11c.5): every one a placeholder the owner tunes (r22).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OpeningRules {
    /// The days of its want a pop's opening goods are at most (r136: 30).
    #[serde(default = "default_goods_days")]
    pub goods_days: u64,
    /// The days the target its buy orders use is reckoned for (economy design 3.16: 240).
    #[serde(default = "default_target_days")]
    pub target_days: u64,
    /// The seeded share of those days a pop is given, in per-mille: its lowest and highest (500 and 1000).
    #[serde(default = "default_share_pm")]
    pub share_pm: [u64; 2],
    /// How fast the nearness of a producer falls with the hours to it, in per-mille of the pop's travel limit: the goods given are
    /// `max(0, 1000 - reach_pm * t / limit)` per-mille (2000, so nothing from a place half the limit away).
    #[serde(default = "default_reach_pm")]
    pub reach_pm: u64,
    /// The fleets.
    #[serde(default)]
    pub fleets: OpeningFleets,
}

const fn default_goods_days() -> u64 {
    30
}

const fn default_target_days() -> u64 {
    240
}

const fn default_share_pm() -> [u64; 2] {
    [500, 1000]
}

const fn default_reach_pm() -> u64 {
    2000
}

impl Default for OpeningRules {
    fn default() -> Self {
        Self {
            goods_days: default_goods_days(),
            target_days: default_target_days(),
            share_pm: default_share_pm(),
            reach_pm: default_reach_pm(),
            fleets: OpeningFleets::default(),
        }
    }
}

const fn default_look_hours() -> u64 {
    720
}

const fn default_rest_hours() -> u64 {
    12
}

const fn default_visit_radius_m() -> u64 {
    2000
}

const fn default_foot_people() -> u64 {
    4
}

const fn default_most_market_days() -> u16 {
    30
}

const fn default_year_hours() -> u64 {
    8760
}

impl Default for ExpeditionRules {
    fn default() -> Self {
        Self {
            pack_g: 25_000,
            pack_ml: 50_000,
            walking_pace_pm: 1000,
            animals_per_drover: 20,
            full_load_slowing_pm: 250,
            short_crew_slowing_pm: 300,
            no_supplies_pace_pm: 500,
            wear_hours: 720,
            most_market_days: default_most_market_days(),
            animals: Vec::new(),
            looks: false,
            look_hours: default_look_hours(),
            rest_hours: default_rest_hours(),
            limit_hours: BTreeMap::new(),
            visit_radius_m: default_visit_radius_m(),
            foot_people: default_foot_people(),
            year_hours: default_year_hours(),
            opening: OpeningRules::default(),
        }
    }
}

impl ExpeditionRules {
    /// Refuses numbers an expedition could not be run with.
    pub(crate) fn validate(&self, file: &str) -> Result<(), DataError> {
        let refuse = |field: &str, problem: &str| DataError {
            file: file.to_owned(),
            entry: format!("expedition.{field}"),
            problem: problem.to_owned(),
        };
        if self.walking_pace_pm == 0
            || self.no_supplies_pace_pm == 0
            || self.no_supplies_pace_pm > 1000
        {
            return Err(refuse(
                "walking_pace_pm",
                "paces must be positive, and the no-supplies share at most 1000",
            ));
        }
        if self.full_load_slowing_pm >= 1000 || self.short_crew_slowing_pm >= 1000 {
            return Err(refuse(
                "full_load_slowing_pm",
                "a slowing is under 1000 per-mille",
            ));
        }
        if !(1..=366).contains(&self.most_market_days) {
            return Err(refuse("most_market_days", "must be between 1 and 366"));
        }
        if self.animals_per_drover == 0 || self.wear_hours == 0 {
            return Err(refuse("animals_per_drover", "must be positive"));
        }
        if self.pack_g == 0 || self.pack_ml == 0 {
            return Err(refuse("pack_g", "a pack holds something"));
        }
        if self.look_hours == 0
            || self.foot_people == 0
            || self.year_hours == 0
            || self.visit_radius_m == 0
        {
            return Err(refuse("look_hours", "must be positive"));
        }
        if self.limit_hours.values().any(|hours| *hours == 0) {
            return Err(refuse("limit_hours", "a travel limit is some hours"));
        }
        let opening = &self.opening;
        if opening.goods_days == 0
            || opening.target_days == 0
            || opening.reach_pm == 0
            || opening.share_pm[0] > opening.share_pm[1]
            || opening.share_pm[1] > 1000
        {
            return Err(refuse(
                "opening",
                "the opening's days and reach are positive and its share is a range within 1000 per-mille",
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for animal in &self.animals {
            if animal.pace_pm == 0 || !seen.insert(animal.animal.as_str()) {
                return Err(refuse(
                    "animals",
                    "names a repeated species, or a pace of nothing",
                ));
            }
        }
        Ok(())
    }

    /// The numbers of one herd species.
    #[must_use]
    pub fn driven(&self, animal: &str) -> Option<&DrivenAnimal> {
        self.animals.iter().find(|item| item.animal == animal)
    }
}

/// A non-negative exact number of hours, or of a fraction of a leg.
pub type Hours = ExactRatio;

/// The most bytes either part of a saved fraction may have: far above any journey a reachable game has.
const MOST_RATIO_BYTES: usize = 2048;

/// A whole number as an exact ratio.
#[must_use]
#[inline]
pub fn whole(value: u64) -> Hours {
    ExactRatio::from(value)
}

/// The ratio `numer / denom`, which must have a positive denominator.
#[must_use]
pub fn ratio(numer: u128, denom: u128) -> Hours {
    ExactRatio::from_unsigned(numer, denom)
}

/// Writes a ratio as it is saved.
///
/// # Errors
/// Returns an error for a number too long to save.
#[inline]
pub fn encode_ratio(value: &Hours, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    value.numer().magnitude().to_bytes_be().encode(out)?;
    value.denom().magnitude().to_bytes_be().encode(out)
}

/// Reads a saved ratio.
///
/// # Errors
/// Returns an error for a ratio that no game saves.
#[inline]
pub fn decode_ratio(input: &mut Reader<'_>) -> Result<Hours, CanonicalError> {
    let numer = Vec::<u8>::decode(input)?;
    let denom = Vec::<u8>::decode(input)?;
    if numer.len() > MOST_RATIO_BYTES || denom.len() > MOST_RATIO_BYTES {
        return Err(CanonicalError::BadTag {
            ty: "ratio",
            tag: 0,
        });
    }
    let numer = BigInt::from_biguint(Sign::Plus, BigUint::from_bytes_be(&numer));
    let denom = BigInt::from_biguint(Sign::Plus, BigUint::from_bytes_be(&denom));
    if denom == BigInt::from(0) {
        return Err(CanonicalError::BadTag {
            ty: "ratio",
            tag: 1,
        });
    }
    let value = ExactRatio::new(numer.clone(), denom.clone());
    // Only the reduced form is the canonical one.
    if value.numer() != numer || value.denom() != denom {
        return Err(CanonicalError::BadTag {
            ty: "ratio",
            tag: 2,
        });
    }
    Ok(value)
}
