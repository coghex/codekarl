//! Construction rules.

use super::{
    BTreeMap, Canonical, CanonicalError, Deserialize, HerdCapacity, LookCadence, Method,
    ProductionJob, Reader, SpoilageModifiers,
};

/// A building's job positions, land use, management penalty and production methods.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BuildingType {
    /// Storage spoilage multipliers by good and class.
    #[serde(default)]
    pub spoil_pm: SpoilageModifiers,
    /// Named construction methods; materials and founding are separate work.
    #[serde(default)]
    pub build_methods: Vec<BuildMethod>,
    /// Positions for a building without production methods.
    #[serde(default)]
    pub jobs: Vec<ProductionJob>,
    /// Stable key.
    pub id: String,
    /// Cells used by a farming level.
    pub land_per_level: u16,
    /// Output penalty when manager positions are unfilled, in ‰.
    pub penalty_pm: u16,
    /// Share of expected profit offered before wage floors, in per-mille.
    #[serde(default)]
    pub labour_share_pm: u16,
    /// Maximum ground-distance in metres for recruiting into this building.
    /// `None` is retained during deserialization so validation can name a missing key.
    pub recruit_range_m: Option<u32>,
    /// Market capacity one unit gives to the place's pool, in millilitres a day. Nothing when left out.
    #[serde(default)]
    pub market_capacity_ml_per_unit: u64,
    /// Market capacity one unit gives to the place's pool, in grams a day. Nothing when left out.
    #[serde(default)]
    pub market_capacity_g_per_unit: u64,
    /// Whether this building receives local surplus as a church building.
    #[serde(default)]
    pub church: bool,
    /// Whether this building digs by the day for its owners and for paying orders (CK-680).
    #[serde(default)]
    pub digs: bool,
    /// Calendar window in which this building considers a method change.
    #[serde(default)]
    pub look: LookCadence,
    /// Species kept by this building, keyed by animal good.
    #[serde(default)]
    pub herds: BTreeMap<String, HerdCapacity>,
    /// Ordered methods; their order resolves equal estimates.
    #[serde(default)]
    pub methods: Vec<Method>,
}

/// A named method for constructing a building.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BuildMethod {
    /// Stable method key.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// Construction form shared by every standing building and its ruins.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BuildingForm {
    /// Wattle walls with clay and a thatched roof.
    WattleClay,
    /// Timber walls with a thatched roof.
    Timber,
    /// Dry stone walls with a thatched roof.
    Drystone,
    /// Mortared masonry and cut stone.
    Masonry,
}

impl BuildingForm {
    /// Map an authored CK-481 storage build method to its structural form.
    #[must_use]
    pub fn from_storage_method(method: &str) -> Option<Self> {
        match method {
            "timber_wattle" | "wattle_clay" => Some(Self::WattleClay),
            "raised_timber" | "timber" => Some(Self::Timber),
            "drystone" => Some(Self::Drystone),
            "masonry" => Some(Self::Masonry),
            _ => None,
        }
    }

    /// Select the fallback starting form for a building kind.
    #[must_use]
    pub fn for_start(kind: &str) -> Option<Self> {
        match kind {
            "farm" | "demesne" | "monastery" | "nunnery" | "storehouse" | "barn" => {
                Some(Self::WattleClay)
            }
            "granary" | "wright" | "charcoal_pile" | "lumber_camp" | "smithy" | "bloomery"
            | "masons_yard" | "lime_kiln" => Some(Self::Timber),
            _ => None,
        }
    }

    /// The stable key used by construction cost data.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::WattleClay => "wattle_clay",
            Self::Timber => "timber",
            Self::Drystone => "drystone",
            Self::Masonry => "masonry",
        }
    }
}

impl Canonical for BuildingForm {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        let tag = match self {
            Self::WattleClay => 0_u8,
            Self::Timber => 1,
            Self::Drystone => 2,
            Self::Masonry => 3,
        };
        tag.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::WattleClay),
            1 => Ok(Self::Timber),
            2 => Ok(Self::Drystone),
            3 => Ok(Self::Masonry),
            tag => Err(CanonicalError::BadTag {
                ty: "building form",
                tag,
            }),
        }
    }
}

/// Authored materials and work required for one five-unit structural level.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct BuildingCost {
    /// Whole beams of the timber class.
    pub timber: u64,
    /// Whole faggots of the wood class.
    pub wood: u64,
    /// Loads of clay.
    pub clay: u64,
    /// Trusses of straw.
    pub straw: u64,
    /// Loads of the stone class.
    pub stone: u64,
    /// Blocks of cut stone.
    pub cut_stone: u64,
    /// Loads of lime.
    pub lime: u64,
    /// Work-days required to build the level.
    pub work_days: u64,
}

impl BuildingCost {
    /// Exact recoverable material for a ruin of one through five units.
    ///
    /// # Errors
    /// Returns an error if a ruin has no units or more than five.
    pub fn ruin_salvage(
        &self,
        form: BuildingForm,
        units: u32,
    ) -> Result<BTreeMap<&'static str, ck_sim::exact_ratio::ExactRatio>, &'static str> {
        use ck_sim::exact_ratio::ExactRatio;
        use num_bigint::BigInt;
        if !(1..=5).contains(&units) {
            return Err("ruin units must be between one and five");
        }
        let shares = match form {
            BuildingForm::WattleClay => [("stone", 0, 0, 1), ("cut_stone", 0, 0, 1)],
            BuildingForm::Timber => [("timber", self.timber, 1, 10), ("stone", 0, 0, 1)],
            BuildingForm::Drystone => [("stone", self.stone, 7, 10), ("cut_stone", 0, 0, 1)],
            BuildingForm::Masonry => [
                ("stone", self.stone, 1, 2),
                ("cut_stone", self.cut_stone, 1, 5),
            ],
        };
        let mut recovered = BTreeMap::new();
        for (class, amount, numerator, denominator) in shares {
            if amount != 0 {
                recovered.insert(
                    class,
                    ExactRatio::new(
                        BigInt::from(amount) * BigInt::from(units) * BigInt::from(numerator),
                        BigInt::from(5 * denominator),
                    ),
                );
            }
        }
        Ok(recovered)
    }

    /// Exact monthly structural upkeep for the given capacity units.
    ///
    /// # Errors
    /// Returns an error when `form` is not a recognized structural form.
    pub fn monthly_upkeep(
        &self,
        form: &str,
        units: u32,
    ) -> Result<BTreeMap<&'static str, ck_sim::exact_ratio::ExactRatio>, &'static str> {
        use ck_sim::exact_ratio::ExactRatio;
        use num_bigint::BigInt;
        let timber_share = match form {
            "wattle_clay" | "timber" => 50_u64,
            "drystone" | "masonry" => 20_u64,
            _ => return Err("unknown building form"),
        };
        let mut needs = BTreeMap::new();
        for (class, amount, share_pm) in [
            ("timber", self.timber, timber_share),
            ("wood", self.wood, 50),
            ("clay", self.clay, 40),
            ("straw", self.straw, 80),
            ("stone", self.stone, 5),
            ("cut_stone", self.cut_stone, 10),
            ("lime", self.lime, 10),
        ] {
            if amount != 0 && units != 0 {
                needs.insert(
                    class,
                    ExactRatio::new(
                        BigInt::from(amount) * BigInt::from(units) * BigInt::from(share_pm),
                        BigInt::from(5 * 12 * 1000),
                    ),
                );
            }
        }
        if units != 0 {
            needs.insert("tools", ExactRatio::from_signed(i128::from(units), 500));
        }
        Ok(needs)
    }
}
