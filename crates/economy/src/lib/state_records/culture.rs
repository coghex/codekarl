//! What a place knows of the goods of other cultures, as it is saved, and the rules of it.

/// Starting cultural demand and per-place market parameters.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Parameters {
    /// Trial fraction at full wealth, per mille.
    pub trial_pm: u16,
    /// Annual movement toward the used/wanted ratio, per mille.
    pub drift_pm: u16,
    /// Minimum taste factor, per mille.
    pub floor_pm: u16,
    /// Maximum taste factor, per mille.
    pub ceiling_pm: u16,
    /// Consecutive absent days before a market member leaves.
    pub expiry_days: u16,
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            trial_pm: 100,
            drift_pm: 100,
            floor_pm: 250,
            ceiling_pm: 2000,
            expiry_days: 365,
        }
    }
}

/// An eligible profile row, in canonical good order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    /// Authored profile share in per-mille.
    pub share_pm: u16,
    /// Cultural weight in per-mille.
    pub factor_pm: u16,
    /// Whether this culture knows the good.
    pub known: bool,
    /// Whether the unknown good is present at the place.
    pub present: bool,
}

/// Data defaults inherited from a superculture and augmented by a culture.
#[derive(Clone, Debug, Default, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// Goods known to this level.
    #[serde(default)]
    pub known: Vec<String>,
    /// Demand factor overrides by good.
    #[serde(default)]
    pub factor: std::collections::BTreeMap<String, u16>,
    /// The historical AD year a good known at the start reached the culture (CK-463), by good.
    #[serde(default)]
    pub arrival: std::collections::BTreeMap<String, u16>,
}

/// When a good reached a culture: before the calendar starts, or in an AD year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalTime {
    /// Known from prehistory (shown ">0 BC").
    Prehistoric,
    /// An AD year.
    Year(u16),
}

/// What gave a good its arrival date (CK-463 section 1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalSource {
    /// Known at the opening, prehistoric.
    Start,
    /// Known at the opening, with a historical year from the data.
    StartByData,
    /// First contact; not yet adopted.
    Introduced,
    /// Adopted when its progress bar filled.
    AdoptedByUse,
    /// Adopted by an event.
    AdoptedByEvent,
}

/// A good's saved arrival: one date and its source, kept together (CK-463 owner r172).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// The date.
    pub time: ArrivalTime,
    /// What set it.
    pub source: ArrivalSource,
}

/// What a January comparison did to a good's taste factor, after clamping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The factor rose.
    Rose,
    /// The factor fell.
    Fell,
    /// The factor did not move.
    Unchanged,
}

/// The last January comparison of a culture's use and want of one good (CK-463 section 1.7), saved before the reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// The good's share of the culture's value-weighted use across its profiles, in parts per million.
    pub use_ppm: u32,
    /// The good's share of the culture's value-weighted want, in parts per million.
    pub want_ppm: u32,
    /// The year the comparison was made.
    pub year: u16,
    /// What it did to the factor.
    pub outcome: Outcome,
}

/// The population a culture's learning checks count, saved on each 1st of a month (CK-463 section 1.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CultureSample {
    /// People in the culture at the sample.
    pub people: u64,
    /// The sample's year.
    pub year: u16,
    /// The sample's month, 1 to 12; 0 for the opening's sample before any month.
    pub month: u8,
}

impl ck_sim::Canonical for CultureSample {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.people.encode(out)?;
        self.year.encode(out)?;
        self.month.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            people: u64::decode(input)?,
            year: u16::decode(input)?,
            month: u8::decode(input)?,
        })
    }
}

impl ck_sim::Canonical for Arrival {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        match self.time {
            ArrivalTime::Prehistoric => 0_u8.encode(out)?,
            ArrivalTime::Year(year) => {
                1_u8.encode(out)?;
                year.encode(out)?;
            }
        }
        match self.source {
            ArrivalSource::Start => 0_u8,
            ArrivalSource::StartByData => 1,
            ArrivalSource::Introduced => 2,
            ArrivalSource::AdoptedByUse => 3,
            ArrivalSource::AdoptedByEvent => 4,
        }
        .encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let time = match u8::decode(input)? {
            0 => ArrivalTime::Prehistoric,
            1 => ArrivalTime::Year(u16::decode(input)?),
            tag => {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "ArrivalTime",
                    tag,
                });
            }
        };
        let source = match u8::decode(input)? {
            0 => ArrivalSource::Start,
            1 => ArrivalSource::StartByData,
            2 => ArrivalSource::Introduced,
            3 => ArrivalSource::AdoptedByUse,
            4 => ArrivalSource::AdoptedByEvent,
            tag => {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "ArrivalSource",
                    tag,
                });
            }
        };
        Ok(Self { time, source })
    }
}

impl ck_sim::Canonical for Comparison {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.use_ppm.encode(out)?;
        self.want_ppm.encode(out)?;
        self.year.encode(out)?;
        match self.outcome {
            Outcome::Rose => 0_u8,
            Outcome::Fell => 1,
            Outcome::Unchanged => 2,
        }
        .encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            use_ppm: u32::decode(input)?,
            want_ppm: u32::decode(input)?,
            year: u16::decode(input)?,
            outcome: match u8::decode(input)? {
                0 => Outcome::Rose,
                1 => Outcome::Fell,
                2 => Outcome::Unchanged,
                tag => return Err(ck_sim::CanonicalError::BadTag { ty: "Outcome", tag }),
            },
        })
    }
}

/// Saved annual history and taste for one culture and good, in thousandths of a unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CultureGood {
    /// Knowledge is permanent after adoption.
    pub known: bool,
    /// Demand weight in whole per-mille.
    pub factor_pm: u16,
    /// Used units, in thousandths, during the current year.
    pub used_year: u128,
    /// Nominal wanted units, in thousandths, during the current year.
    pub wanted_year: u128,
    /// When the good first reached the culture, and what set that date; none if it never has (CK-463).
    pub arrival: Option<Arrival>,
    /// The last January comparison of use against want, kept across years it could not be made.
    pub comparison: Option<Comparison>,
    /// The latest January this good could not be compared, if any since its last comparison.
    pub skipped_year: Option<u16>,
}

impl CultureGood {
    /// First contact (CK-463 section 1.2): the first time the culture meets the good, its arrival becomes `year`, introduced.
    /// Every later contact leaves it alone.
    pub fn contact(&mut self, year: u16) {
        if self.arrival.is_none() {
            self.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::Introduced,
            });
        }
    }

    /// Mark a good known through an event or technology (CK-463 section 1.4): a good not yet adopted takes `year` and the source
    /// adopted by event; a good already adopted keeps its date and source.
    pub fn introduce(&mut self, year: u16) {
        if !self.known {
            self.known = true;
            self.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::AdoptedByEvent,
            });
        }
    }

    /// Credit use in thousandths of a good unit. Any use is first contact, functional use included (CK-463 section 1.2).
    ///
    /// # Errors
    /// Returns `None` if the saved annual total would overflow.
    #[must_use]
    pub fn add_used(&mut self, units_milli: u128, year: u16) -> Option<()> {
        self.used_year = self.used_year.checked_add(units_milli)?;
        if units_milli > 0 {
            self.contact(year);
        }
        Some(())
    }

    /// Add a nominal target in thousandths of a good unit.
    #[must_use]
    pub fn add_wanted(&mut self, units_milli: u128) -> Option<()> {
        self.wanted_year = self.wanted_year.checked_add(units_milli)?;
        Some(())
    }
}

impl ck_sim::Canonical for CultureGood {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.known.encode(out)?;
        self.factor_pm.encode(out)?;
        self.used_year.encode(out)?;
        self.wanted_year.encode(out)?;
        self.arrival.encode(out)?;
        self.comparison.encode(out)?;
        self.skipped_year.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            known: bool::decode(input)?,
            factor_pm: u16::decode(input)?,
            used_year: u128::decode(input)?,
            wanted_year: u128::decode(input)?,
            arrival: Option::decode(input)?,
            comparison: Option::decode(input)?,
            skipped_year: Option::decode(input)?,
        })
    }
}
