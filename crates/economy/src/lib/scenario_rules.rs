//! Scenario rules.

use super::{BTreeMap, BuildingForm, DataError, Deserialize, Path, Peoples, fs, is_craft_workshop};
use ck_sim::{Date, GameTime};

/// Authored default population and buildings by location kind and size.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartDefaults {
    /// Starting peasant people; zero is allowed for some monasteries.
    pub peasants: u64,
    /// Starting clergy headcount.
    pub clergy: u64,
    /// Starting labourer people.
    pub labourers: u64,
    /// Guessed subsistence farm levels.
    pub farm_levels: u32,
    /// Guessed monastery levels.
    pub monastery_levels: u32,
    /// Guessed storehouse levels.
    pub storehouse_levels: u32,
    /// Authored wright's workshop levels (CK-495): a workshop where there is wood to hew, and none elsewhere.
    #[serde(default)]
    pub wright_levels: u32,
}

/// Sparse authored changes for one location.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartOverride {
    /// Per-building form overrides for this place.
    #[serde(default)]
    pub building_forms: BTreeMap<String, BuildingForm>,
    /// Regional culture for its Irish pops.
    pub culture: Option<String>,
    /// Culture for the clergy population.
    pub clergy_culture: Option<String>,
    /// Religion for the ordinary population.
    pub religion: Option<String>,
    /// Religion of the clergy pop.
    pub clergy_religion: Option<String>,
    /// Per-mille peasant population shares by culture; omitted means `culture` for all peasants.
    pub peasant_cultures_pm: Option<BTreeMap<String, u16>>,
    /// Share of peasants belonging to the pagan pocket, in per-mille.
    pub pagan_share_pm: Option<u16>,
    /// Override people counts.
    pub peasants: Option<u64>,
    /// Override the clergy headcount.
    pub clergy: Option<u64>,
    /// Override labourer count.
    pub labourers: Option<u64>,
    /// Override building levels: farm, monastery, storehouse.
    pub levels: Option<[u32; 3]>,
    /// Override the wright's workshop levels (CK-495).
    pub wright_levels: Option<u32>,
    /// Independently authored stone and iron craft workshops at this place.
    #[serde(default)]
    pub craft_workshops: BTreeMap<String, u32>,
    /// Independently authored pop-owned storage buildings at this place.
    #[serde(default)]
    pub storage: Vec<StorageStart>,
    /// Authored lumber camps at this place (CK-498): woodcutting, whoever it is for. At most one camp for each owner type.
    #[serde(default)]
    pub lumber_camps: Vec<CampStart>,
    /// The farm's capacity in units at this place (CK-498), replacing the farm levels of `levels` or the defaults times five: a farm
    /// whose methods cost 1, 2 or 5 units each is held exactly, and a remainder below 5 is no rounding.
    pub farm_units: Option<u32>,
}

/// A scenario's manually placed lumber camp (CK-498).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CampStart {
    /// Number of standing levels, each claiming its forest cells from the place's owned forest.
    pub levels: u32,
    /// Original owner type: noble, religious or peasant.
    pub owner_type: String,
}

/// A scenario's manually placed barn or granary.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StorageStart {
    /// `barn` or `granary`.
    pub kind: String,
    /// Number of standing levels.
    pub levels: u32,
    /// Original owner type: noble, religious or peasant.
    pub owner_type: String,
    /// Authored build method for this building.
    pub method: String,
}

/// The noble house a place starts with: its noble pop and the lord's demesne (CK-359).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NobleStart {
    /// Culture of the noble pop; it need not be the place's own.
    pub culture: String,
    /// Religion of the noble pop.
    pub religion: String,
    /// Noble heads, split into workers and dependents like any pop.
    pub people: u64,
    /// Authored demesne levels, cut to the place's remaining usable land.
    pub demesne_levels: u32,
}

/// One scenario opening contract already in force at scenario start (CK-475 §5).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OpeningContract {
    /// Location id where both parties live at opening.
    pub place: String,
    /// Contract kind key (`free_clientship`, `base_clientship`, or `loan`).
    pub kind: String,
    /// Pop kind of the offering side (`noble` or `clergy`).
    pub lord: String,
    /// Pop kind of the seeking side (`peasant`).
    pub client: String,
    /// ISO date `YYYY-MM-DD` when the contract was made before scenario start.
    pub made: String,
    /// Good id for an opening loan.
    #[serde(default)]
    pub good: Option<String>,
    /// Whole-unit principal amount for an opening loan.
    #[serde(default)]
    pub amount: Option<u64>,
}

/// Authored default and stone-built forms for one starting building type.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartingBuildingForms {
    /// Form at ordinary places.
    pub default: BuildingForm,
    /// Form at listed stone-built places.
    pub stone_built: BuildingForm,
}

/// Per-scenario authored economy starting data.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ScenarioEconomy {
    /// Places whose starting buildings use the stone-built column.
    #[serde(default)]
    pub stone_built: Vec<String>,
    /// Editable starting forms by building type and place.
    #[serde(default)]
    pub building_forms: BTreeMap<String, StartingBuildingForms>,
    /// Defaults indexed by location kind and decimal size.
    pub defaults: BTreeMap<String, BTreeMap<String, StartDefaults>>,
    /// Per-location exceptions.
    #[serde(default)]
    pub places: BTreeMap<String, StartOverride>,
    /// Noble houses by location id.
    #[serde(default)]
    pub nobles: BTreeMap<String, NobleStart>,
    /// Seats guaranteed to keep horses.
    #[serde(default)]
    pub horses_always: Vec<String>,
    /// Contracts already in force at scenario start (CK-475 §5).
    #[serde(default)]
    pub opening_contracts: Vec<OpeningContract>,
}

impl ScenarioEconomy {
    /// Load strict authored scenario economy data.
    ///
    /// # Errors
    /// Returns a source-qualified error for unreadable, malformed or invalid data.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref();
        let file = path.display().to_string();
        let text = fs::read_to_string(path).map_err(|error| DataError {
            file: file.clone(),
            entry: "<file>".to_owned(),
            problem: error.to_string(),
        })?;
        let data: Self = toml::from_str(&text).map_err(|error| DataError {
            file: file.clone(),
            entry: "<document>".to_owned(),
            problem: error.message().to_owned(),
        })?;
        data.validate(&file)?;
        Ok(data)
    }

    /// Check that the start numbers, the horses and the contracts of a scenario fit together.
    ///
    /// # Errors
    /// Returns an error that names the entry of `file` that is wrong.
    #[expect(
        clippy::too_many_lines,
        reason = "Scenario validation checks defaults, start overrides, horses and opening contracts together."
    )]
    pub fn validate(&self, file: &str) -> Result<(), DataError> {
        for (kind, sizes) in &self.defaults {
            for size in sizes.keys() {
                if size.parse::<u8>().map_or(true, |size| size == 0) {
                    return Err(DataError {
                        file: file.to_owned(),
                        entry: format!("defaults.{kind}.{size}"),
                        problem: "size must be an integer from 1 to 255".to_owned(),
                    });
                }
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for id in &self.stone_built {
            if !seen.insert(id) {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("stone_built.{id}"),
                    problem: "place is listed more than once".to_owned(),
                });
            }
        }
        for id in &self.horses_always {
            if !self.nobles.contains_key(id) {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("horses_always.{id}"),
                    problem: "seat has no noble and demesne".to_owned(),
                });
            }
        }
        for (id, noble) in &self.nobles {
            if id.is_empty() || noble.people == 0 {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("nobles.{id}"),
                    problem: "place id must be non-empty and people positive".to_owned(),
                });
            }
        }
        for (id, place) in &self.places {
            if id.is_empty() || place.pagan_share_pm.is_some_and(|share| share > 1000) {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("places.{id}"),
                    problem: "place id must be non-empty and pagan share at most 1000".to_owned(),
                });
            }
            if let Some(shares) = &place.peasant_cultures_pm {
                let total = shares.values().map(|share| u32::from(*share)).sum::<u32>();
                if shares.is_empty() || shares.values().any(|share| *share == 0) || total != 1000 {
                    return Err(DataError {
                        file: file.to_owned(),
                        entry: format!("places.{id}.peasant_cultures_pm"),
                        problem: "culture shares must be positive and sum to 1000".to_owned(),
                    });
                }
            }
            Self::validate_craft_workshops(file, id, &place.craft_workshops)?;
            for (index, camp) in place.lumber_camps.iter().enumerate() {
                if camp.levels == 0
                    || !matches!(camp.owner_type.as_str(), "noble" | "religious" | "peasant")
                    || place.lumber_camps[..index]
                        .iter()
                        .any(|earlier| earlier.owner_type == camp.owner_type)
                {
                    return Err(DataError {
                        file: file.to_owned(),
                        entry: format!("places.{id}.lumber_camps.{index}"),
                        problem:
                            "invalid camp levels or owner type, or a second camp of one owner type"
                                .to_owned(),
                    });
                }
            }
            for (index, storage) in place.storage.iter().enumerate() {
                if storage.levels == 0
                    || !matches!(
                        storage.owner_type.as_str(),
                        "noble" | "religious" | "peasant"
                    )
                    || !matches!(storage.kind.as_str(), "barn" | "granary")
                    || storage.method.is_empty()
                {
                    return Err(DataError {
                        file: file.to_owned(),
                        entry: format!("places.{id}.storage.{index}"),
                        problem: "invalid storage kind, levels, owner type or method".to_owned(),
                    });
                }
            }
        }
        for (index, entry) in self.opening_contracts.iter().enumerate() {
            if entry.place.is_empty()
                || entry.kind.is_empty()
                || entry.lord.is_empty()
                || entry.client.is_empty()
                || parse_opening_date(&entry.made).is_none()
            {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("opening_contracts[{index}]"),
                    problem: "opening contract requires non-empty place, kind, lord, client and valid YYYY-MM-DD made date".to_owned(),
                });
            }
        }
        Ok(())
    }

    fn validate_craft_workshops(
        file: &str,
        id: &str,
        workshops: &BTreeMap<String, u32>,
    ) -> Result<(), DataError> {
        for (kind, levels) in workshops {
            if !is_craft_workshop(kind) || kind == "wright" || *levels == 0 {
                return Err(DataError {
                    file: file.to_owned(),
                    entry: format!("places.{id}.craft_workshops.{kind}"),
                    problem: "expected a known craft workshop with positive levels".to_owned(),
                });
            }
        }
        Ok(())
    }

    /// Check all authored place cultures against the shared registry.
    ///
    /// # Errors
    /// Returns the source and entry of the first unknown culture.
    pub fn validate_cultures(&self, peoples: &Peoples, file: &str) -> Result<(), DataError> {
        for (id, place) in &self.places {
            for (field, key) in [
                ("culture", place.culture.as_deref()),
                ("clergy_culture", place.clergy_culture.as_deref()),
            ] {
                if let Some(key) = key
                    && peoples.culture(key).is_none()
                {
                    return Err(DataError {
                        file: file.into(),
                        entry: format!("places.{id}.{field}"),
                        problem: format!("unknown culture `{key}`"),
                    });
                }
            }
            for key in place
                .peasant_cultures_pm
                .iter()
                .flat_map(|shares| shares.keys())
            {
                if peoples.culture(key).is_none() {
                    return Err(DataError {
                        file: file.into(),
                        entry: format!("places.{id}.peasant_cultures_pm.{key}"),
                        problem: "unknown culture".into(),
                    });
                }
            }
        }
        for (id, noble) in &self.nobles {
            if peoples.culture(&noble.culture).is_none() {
                return Err(DataError {
                    file: file.into(),
                    entry: format!("nobles.{id}.culture"),
                    problem: format!("unknown culture `{}`", noble.culture),
                });
            }
        }
        Ok(())
    }

    /// Resolve the authored default and a sparse place override.
    ///
    /// # Errors
    /// Returns an error when the requested location kind and size have no authored default.
    pub fn resolve(
        &self,
        kind: &str,
        size: u8,
        id: &str,
    ) -> Result<(StartDefaults, StartOverride), DataError> {
        let file = "scenario economy data".to_owned();
        let defaults = self
            .defaults
            .get(kind)
            .and_then(|sizes| sizes.get(&size.to_string()))
            .cloned()
            .ok_or_else(|| DataError {
                file: file.clone(),
                entry: format!("defaults.{kind}.{size}"),
                problem: "no starting template for this location kind and size".to_owned(),
            })?;
        Ok((defaults, self.places.get(id).cloned().unwrap_or_default()))
    }
}

/// Parse an ISO `YYYY-MM-DD` date at noon for opening contracts.
#[must_use]
pub fn parse_opening_date(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let year: u16 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let date = Date {
        year,
        month,
        day,
        hour: 12,
    };
    GameTime::from_date(date).ok()?;
    Some(date)
}
