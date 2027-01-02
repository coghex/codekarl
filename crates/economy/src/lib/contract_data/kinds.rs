//! The kinds of contracts, and what they let a party make anew.

use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader};

/// When a contract kind considers new matches.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchTiming {
    /// Every contract stage.
    Daily,
    /// The first of each month.
    Monthly,
}

/// Calendar window for a limit on newly matched contracts.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LimitWindow {
    /// A calendar day.
    Day,
    /// A calendar month.
    Month,
    /// A calendar year.
    Year,
}

impl LimitWindow {
    pub(crate) fn number(self, date: Date) -> Option<u64> {
        let midnight = GameTime::from_date(Date { hour: 0, ..date }).ok()?;
        Some(match self {
            Self::Day => midnight.hours() / 24,
            Self::Month => u64::from(date.year) * 12 + u64::from(date.month - 1),
            Self::Year => u64::from(date.year),
        })
    }
}

impl Canonical for LimitWindow {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Day => 0_u8,
            Self::Month => 1,
            Self::Year => 2,
        }
        .encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Day),
            1 => Ok(Self::Month),
            2 => Ok(Self::Year),
            tag => Err(CanonicalError::BadTag {
                ty: "contract limit window",
                tag,
            }),
        }
    }
}

/// A side's limit and its independent calendar window.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NewLimit {
    /// Shared identity across all kinds and limited sides in this group.
    pub group: String,
    /// Maximum matched records made in the window.
    pub count: u32,
    /// Calendar window that resets the count.
    pub window: LimitWindow,
}

/// One saved counter for a pop and limit group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCounter {
    /// Shared limit group key.
    pub group: String,
    /// Window used by the group.
    pub window: LimitWindow,
    /// Calendar window number.
    pub number: u64,
    /// Matches made in that window.
    pub count: u32,
}

impl Canonical for NewCounter {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.group.encode(out)?;
        self.window.encode(out)?;
        self.number.encode(out)?;
        self.count.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let group = String::decode(input)?;
        if group.is_empty() {
            return Err(CanonicalError::BadTag {
                ty: "contract match counter",
                tag: 0,
            });
        }
        Ok(Self {
            group,
            window: LimitWindow::decode(input)?,
            number: u64::decode(input)?,
            count: u32::decode(input)?,
        })
    }
}

/// Consequence charged to a side when a contract ends by force.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ForcedEnd {
    /// What has changed hands stays where it is; remaining claims lapse.
    Forfeit,
    /// Settle the direction as if its term ended.
    CloseOut,
}

/// Protection granted by a contract kind to its protected side (CK-471).
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Protection {
    /// Name of the protected side (must match one entry of [`ContractKind::sides`]).
    pub protected_side: String,
    /// Protection buff in per-mille (points × 10), within `1..=1000`.
    pub amount_pm: u16,
}

/// One render good and its authored share of the fief's value in per-mille (CK-475).
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RenderShare {
    /// Shipped good identifier (for example `beef`, `pork`, `barley`, `cow_milk`).
    pub good: String,
    /// Share of the fief's value in per-mille; all shares on a kind sum to 1,000.
    pub share_pm: u16,
}

/// Allowed optional contract kind icon names (CK-476).
pub(crate) const VALID_ICONS: [&str; 3] = ["cow_head", "sack", "scroll"];

/// A data-defined contract kind; later slices supply the behavior named by its rule keys.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContractKind {
    /// Stable data key.
    pub id: String,
    /// Optional theme icon name (`cow_head`, `sack`, `scroll`); absent defaults to `scroll` (CK-476).
    #[serde(default)]
    pub icon: Option<String>,
    /// Optional culture, subgroup or superculture restricting which seekers use this kind (CK-475).
    #[serde(default)]
    pub culture: Option<String>,
    /// The two distinct side names, in saved party order.
    pub sides: [String; 2],
    /// Side that offers and sets terms, zero or one.
    pub offering_side: u8,
    /// When seekers check for an offer.
    pub timing: MatchTiming,
    /// Names of the seeking, term, offering acceptance and seeking acceptance rules.
    pub seeking_rule: String,
    /// Rule used by the offering side to set terms.
    pub term_rule: String,
    /// Rule used by the offering side to accept a seeker.
    pub offering_rule: String,
    /// Rule used by the seeking side to accept offered terms.
    pub seeker_rule: String,
    /// Maximum ground distance, or none for unlimited range.
    #[serde(default)]
    pub range_m: Option<u64>,
    /// Maximum active records by side name; absent limits are unrestricted.
    #[serde(default)]
    pub active_limits: std::collections::BTreeMap<String, u32>,
    /// Optional shared active-limit group key by side name (CK-475).
    #[serde(default)]
    pub active_limit_groups: std::collections::BTreeMap<String, String>,
    /// Maximum new records by side name in the kind's period.
    #[serde(default)]
    pub new_limits: std::collections::BTreeMap<String, NewLimit>,
    /// Minimum credit of the seeking side in whole per-mille.
    pub minimum_credit_pm: i64,
    /// Whether each side can choose to break the contract.
    pub breakable_sides: [bool; 2],
    /// Forced-end consequence for each charged side.
    pub forced_end: [ForcedEnd; 2],
    /// Whether each side may be traded in a later slice.
    pub tradable_sides: [bool; 2],
    /// Period in days, or none for monthly periods.
    #[serde(default)]
    pub period_days: Option<i64>,
    /// Number of periods, or none for an open-ended contract.
    #[serde(default)]
    pub duration_periods: Option<i64>,
    /// Whether this kind permits an open-ended term.
    pub allow_open_ended: bool,
    /// Whole per-mille term rate.
    pub rate_pm: i64,
    /// Named future effects, whose rules are supplied by their own slices.
    #[serde(default)]
    pub effects: Vec<String>,
    /// Optional security protection declared for the protected side (CK-471).
    #[serde(default)]
    pub protection: Option<Protection>,
    /// Live-animal species granted as a fief on clientship kinds (CK-475).
    #[serde(default)]
    pub fief_species: Option<String>,
    /// Fief heads per client person in per-mille (`500` = half a cow, `1000` = one cow; CK-475).
    #[serde(default)]
    pub fief_heads_per_person_pm: Option<u32>,
    /// Whether the client gives the fief back when the full term is served (CK-708). Every kind with a
    /// fief says it, and no other kind does. Ends before the term do not read it.
    #[serde(default)]
    pub fief_returned: Option<bool>,
    /// Ordered render bundle goods and their per-mille shares of fief value (CK-475).
    #[serde(default)]
    pub render_shares: Vec<RenderShare>,
}

impl ContractKind {
    /// Effective icon key (`scroll` when no icon is configured; CK-476).
    #[must_use]
    pub fn icon_name(&self) -> &str {
        self.icon.as_deref().unwrap_or("scroll")
    }

    /// Active-limit group key for `side`: the explicit group when declared, else the kind's own id.
    #[must_use]
    pub fn active_limit_group<'a>(&'a self, side: &str) -> &'a str {
        self.active_limit_groups
            .get(side)
            .map_or(self.id.as_str(), String::as_str)
    }

    /// Whether this kind declares the named effect.
    #[must_use]
    pub fn has_effect(&self, effect: &str) -> bool {
        self.effects.iter().any(|entry| entry == effect)
    }

    /// Return `(protected_side_index, amount_pm)` when this kind declares valid protection.
    #[must_use]
    pub fn protected_side_index(&self) -> Option<(usize, u16)> {
        let protection = self.protection.as_ref()?;
        let index = self
            .sides
            .iter()
            .position(|side| side == &protection.protected_side)?;
        Some((index, protection.amount_pm))
    }

    /// Return the invalid field and reason, if any.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "Validates all authored contract-kind fields together in one pass."
    )]
    pub fn invalid(&self) -> Option<(&'static str, &'static str)> {
        if self.id.is_empty() {
            return Some(("id", "a contract kind needs an id"));
        }
        if self.sides.iter().any(String::is_empty) || self.sides[0] == self.sides[1] {
            return Some(("sides", "two distinct side names are required"));
        }
        if self.offering_side > 1 {
            return Some(("offering_side", "the offering side must be 0 or 1"));
        }
        if self
            .active_limits
            .keys()
            .any(|side| !self.sides.contains(side))
        {
            return Some(("active_limits", "limit names an unknown side"));
        }
        if self
            .active_limit_groups
            .keys()
            .any(|side| !self.sides.contains(side) || !self.active_limits.contains_key(side))
        {
            return Some((
                "active_limit_groups",
                "group must name a side with an active limit",
            ));
        }
        if self.active_limit_groups.values().any(String::is_empty) {
            return Some((
                "active_limit_groups",
                "an active limit group name is required",
            ));
        }
        if let Some(icon) = self.icon.as_deref()
            && !VALID_ICONS.contains(&icon)
        {
            return Some(("icon", "unknown contract icon"));
        }
        if self.culture.as_deref().is_some_and(str::is_empty) {
            return Some(("culture", "culture filter must not be empty"));
        }
        if self
            .new_limits
            .keys()
            .any(|side| !self.sides.contains(side))
        {
            return Some(("new_limits", "limit names an unknown side"));
        }
        if self.new_limits.values().any(|limit| limit.group.is_empty()) {
            return Some(("new_limits", "a limit group name is required"));
        }
        for (key, value) in [
            ("seeking_rule", &self.seeking_rule),
            ("term_rule", &self.term_rule),
            ("offering_rule", &self.offering_rule),
            ("seeker_rule", &self.seeker_rule),
        ] {
            if value.is_empty() {
                return Some((key, "a rule name is required"));
            }
        }
        if self.seeking_rule != "never" && self.seeking_rule != "clientship" {
            return Some(("seeking_rule", "unknown contract seeking rule"));
        }
        if self.seeking_rule == "clientship" {
            if self.fief_species.as_deref().is_none_or(str::is_empty) {
                return Some(("fief_species", "clientship requires a fief species"));
            }
            if self.fief_heads_per_person_pm.is_none_or(|pm| pm == 0) {
                return Some((
                    "fief_heads_per_person_pm",
                    "clientship requires a positive fief rate",
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            let mut total = 0_u32;
            for entry in &self.render_shares {
                if entry.good.is_empty() || entry.share_pm == 0 || !seen.insert(&entry.good) {
                    return Some((
                        "render_shares",
                        "render shares require unique non-empty goods with positive shares",
                    ));
                }
                total += u32::from(entry.share_pm);
            }
            if total != 1000 {
                return Some(("render_shares", "render shares must sum to 1000"));
            }
        }
        if self.fief_species.is_some() != self.fief_returned.is_some() {
            return Some((
                "fief_returned",
                "a kind with a fief, and no other, says whether it is given back at the term",
            ));
        }
        if !(0..=1000).contains(&self.minimum_credit_pm) {
            return Some(("minimum_credit_pm", "credit must be within 0..=1000"));
        }
        if self
            .period_days
            .is_some_and(|days| days <= 0 || u16::try_from(days).is_err())
        {
            return Some((
                "period_days",
                "the period must be positive and representable",
            ));
        }
        if self
            .duration_periods
            .is_some_and(|duration| duration <= 0 || u32::try_from(duration).is_err())
        {
            return Some((
                "duration_periods",
                "the duration must be positive and representable",
            ));
        }
        if self.duration_periods.is_none() && !self.allow_open_ended {
            return Some(("duration_periods", "this kind requires a finite duration"));
        }
        if u16::try_from(self.rate_pm).is_err() {
            return Some(("rate_pm", "the rate must be nonnegative and representable"));
        }
        if self.effects.iter().any(String::is_empty) {
            return Some(("effects", "effect names must not be empty"));
        }
        if let Some(protection) = &self.protection {
            if !self.sides.contains(&protection.protected_side) {
                return Some(("protection", "protected_side names an unknown side"));
            }
            if protection.amount_pm == 0 || protection.amount_pm > 1000 {
                return Some(("protection", "protection amount must be within 1..=1000"));
            }
        }
        None
    }
}
