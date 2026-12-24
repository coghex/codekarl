//! Pop security: protection, local strength, retinue and violence (CK-471).

use crate::{
    DataError, EconomyState, NearbyPlace, PlaceState, Rules, contracts::ContractBook, missing_data,
};
use ck_sim::{Canonical, CanonicalError, Reader};
use std::collections::{BTreeMap, BTreeSet};

/// Baseline security before modifiers, in per-mille (50 points).
pub const DEFAULT_PM: u16 = 500;

/// Maximum representable security value, in per-mille (100 points).
pub const MAX_PM: u16 = 1000;

/// Place headcount strictly above which pops receive the strength-at-home buff.
pub const HOME_STRENGTH_PEOPLE: u64 = 1000;

/// Strength-at-home buff in per-mille (+5 points).
pub const HOME_STRENGTH_PM: i32 = 50;

/// Maximum violence debuff in whole points (−25 points = −250 per-mille).
pub const MAX_VIOLENCE_POINTS: u64 = 25;

/// Reason a security modifier applies to a pop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModifierSource {
    /// Protection granted by the winning eligible contract.
    Protection {
        /// Winning contract creation number.
        contract: u64,
        /// Protecting contract kind identifier.
        kind: String,
        /// Protector pop identifier.
        protector: u64,
    },
    /// Additional strength from the winning protector's same-snapshot status.
    ProtectorStrength {
        /// Winning contract creation number.
        contract: u64,
        /// Protector pop identifier.
        protector: u64,
        /// Protector status in per-mille from the same snapshot.
        status_pm: u16,
    },
    /// Local strength from living at a place with more than 1,000 people.
    HomeStrength,
    /// Armed following granted by the pop type or a culture override.
    Retinue,
    /// Local violence from homicides over the 12 completed calendar months.
    Violence,
}

/// One signed security modifier saved alongside a pop's security value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modifier {
    /// Why this modifier applies.
    pub source: ModifierSource,
    /// Signed modifier amount in per-mille (points × 10).
    pub amount_pm: i32,
}

/// Saved security sample for one pop, with its resolved wanted level and modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Security in per-mille, clamped to `0..=1000`.
    pub security_pm: u16,
    /// Resolved wanted security in per-mille at the sample.
    pub wanted_pm: u16,
    /// Active modifiers applied to the baseline of 500 per-mille.
    pub modifiers: Vec<Modifier>,
}

impl Snapshot {
    /// Build a snapshot from a wanted level and modifier list, clamping security to `0..=1000`.
    #[must_use]
    pub fn from_modifiers(wanted_pm: u16, modifiers: Vec<Modifier>) -> Self {
        let total = modifiers
            .iter()
            .fold(i64::from(DEFAULT_PM), |sum, item| {
                sum + i64::from(item.amount_pm)
            })
            .clamp(0, i64::from(MAX_PM));
        let security_pm = u16::try_from(total).unwrap_or(MAX_PM);
        Self {
            security_pm,
            wanted_pm,
            modifiers,
        }
    }

    /// Verify that the saved value matches its modifiers and every field is in range.
    #[must_use]
    pub fn valid(&self) -> bool {
        if self.security_pm > MAX_PM || self.wanted_pm > MAX_PM {
            return false;
        }
        let mut total = i64::from(DEFAULT_PM);
        for modifier in &self.modifiers {
            if let ModifierSource::ProtectorStrength { status_pm, .. } = modifier.source
                && status_pm > MAX_PM
            {
                return false;
            }
            let Some(next) = total.checked_add(i64::from(modifier.amount_pm)) else {
                return false;
            };
            total = next;
        }
        let expected = u16::try_from(total.clamp(0, i64::from(MAX_PM))).unwrap_or(MAX_PM);
        expected == self.security_pm
    }
}

/// Saved per-place homicide record: 12 completed calendar-month buckets plus the current month.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViolenceRecord {
    /// Serial `year * 12 + month` of the open calendar month, or `None` before opening.
    pub open_month: Option<u64>,
    /// Homicide deaths recorded in the currently open calendar month.
    pub current: u64,
    /// Homicide deaths in the 12 completed calendar months before `open_month`, oldest first.
    pub completed: [u64; 12],
}

impl ViolenceRecord {
    /// Construct an empty record opened at `(year, month)`.
    #[must_use]
    pub fn for_month(year: u16, month: u8) -> Self {
        Self {
            open_month: Some(month_serial(year, month)),
            current: 0,
            completed: [0; 12],
        }
    }

    /// Advance the open calendar month, shifting completed months and dropping month 13 back.
    pub fn prepare_month(&mut self, year: u16, month: u8) {
        let next = month_serial(year, month);
        let Some(prev) = self.open_month else {
            self.open_month = Some(next);
            return;
        };
        if next <= prev {
            return;
        }
        let advance = next - prev;
        self.completed.copy_within(1..12, 0);
        self.completed[11] = self.current;
        self.current = 0;
        let gap = advance - 1;
        if gap >= 12 {
            self.completed = [0; 12];
        } else if gap > 0 {
            let shift = usize::try_from(gap).unwrap_or(12);
            self.completed.copy_within(shift..12, 0);
            self.completed[12 - shift..].fill(0);
        }
        self.open_month = Some(next);
    }

    /// Record one homicide death in the currently open month, refusing overflow without mutation.
    pub fn record_homicide(&mut self) -> bool {
        let Some(next) = self.current.checked_add(1) else {
            return false;
        };
        self.current = next;
        true
    }

    /// Roll back one homicide death from the currently open month.
    pub fn undo_homicide(&mut self) -> bool {
        let Some(next) = self.current.checked_sub(1) else {
            return false;
        };
        self.current = next;
        true
    }

    /// Total homicides across the 12 completed calendar months before the current month.
    #[must_use]
    pub fn completed_total(&self) -> Option<u64> {
        self.completed
            .iter()
            .try_fold(0_u64, |sum, &count| sum.checked_add(count))
    }
}

/// Saved per-place security state: the violence history and the latest snapshot's place headcount.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceRecord {
    /// Calendar-month homicide record belonging to this place.
    pub violence: ViolenceRecord,
    /// Total place people counted at the latest security snapshot, used by pops created afterwards.
    pub snapshot_people: Option<u64>,
}

impl PlaceRecord {
    /// Construct an empty place security record opened at `(year, month)`.
    #[must_use]
    pub fn for_month(year: u16, month: u8) -> Self {
        Self {
            violence: ViolenceRecord::for_month(year, month),
            snapshot_people: None,
        }
    }
}

const fn month_serial(year: u16, month: u8) -> u64 {
    (year as u64) * 12 + (month as u64)
}

impl Canonical for ModifierSource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Protection {
                contract,
                kind,
                protector,
            } => {
                0_u8.encode(out)?;
                contract.encode(out)?;
                kind.encode(out)?;
                protector.encode(out)
            }
            Self::ProtectorStrength {
                contract,
                protector,
                status_pm,
            } => {
                1_u8.encode(out)?;
                contract.encode(out)?;
                protector.encode(out)?;
                status_pm.encode(out)
            }
            Self::HomeStrength => 2_u8.encode(out),
            Self::Retinue => 3_u8.encode(out),
            Self::Violence => 4_u8.encode(out),
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Protection {
                contract: u64::decode(input)?,
                kind: String::decode(input)?,
                protector: u64::decode(input)?,
            }),
            1 => Ok(Self::ProtectorStrength {
                contract: u64::decode(input)?,
                protector: u64::decode(input)?,
                status_pm: u16::decode(input)?,
            }),
            2 => Ok(Self::HomeStrength),
            3 => Ok(Self::Retinue),
            4 => Ok(Self::Violence),
            tag => Err(CanonicalError::BadTag {
                ty: "security modifier source",
                tag,
            }),
        }
    }
}

impl Canonical for Modifier {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.source.encode(out)?;
        self.amount_pm.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            source: ModifierSource::decode(input)?,
            amount_pm: i32::decode(input)?,
        })
    }
}

impl Canonical for Snapshot {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.security_pm.encode(out)?;
        self.wanted_pm.encode(out)?;
        self.modifiers.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let snapshot = Self {
            security_pm: u16::decode(input)?,
            wanted_pm: u16::decode(input)?,
            modifiers: Vec::<Modifier>::decode(input)?,
        };
        if !snapshot.valid() {
            return Err(CanonicalError::BadTag {
                ty: "security snapshot",
                tag: 0,
            });
        }
        Ok(snapshot)
    }
}

impl Canonical for ViolenceRecord {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.open_month.encode(out)?;
        self.current.encode(out)?;
        for count in self.completed {
            count.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let open_month = Option::<u64>::decode(input)?;
        let current = u64::decode(input)?;
        let mut completed = [0_u64; 12];
        for slot in &mut completed {
            *slot = u64::decode(input)?;
        }
        Ok(Self {
            open_month,
            current,
            completed,
        })
    }
}

impl Canonical for PlaceRecord {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.violence.encode(out)?;
        self.snapshot_people.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            violence: ViolenceRecord::decode(input)?,
            snapshot_people: Option::<u64>::decode(input)?,
        })
    }
}

fn culture_chain<'a>(rules: &'a Rules, culture: &'a str) -> (&'a str, &'a str, &'a str) {
    rules
        .peoples
        .culture(culture)
        .map_or(("", culture, culture), |entry| {
            (
                entry.superculture.as_str(),
                entry.subgroup.as_str(),
                entry.id.as_str(),
            )
        })
}

/// Resolve wanted security in per-mille for one pop, applying culture, subgroup and superculture overrides.
#[must_use]
pub fn resolve_wanted(rules: &Rules, culture: &str, pop_kind: &str) -> Option<u16> {
    let (superculture, subgroup, id) = culture_chain(rules, culture);
    let default = match pop_kind {
        "noble" | "peasant" => 600,
        "labourer" => 300,
        "clergy" => 400,
        _ => 0,
    };
    let level = [id, subgroup, superculture]
        .into_iter()
        .find_map(|key| {
            rules
                .security_wanted
                .get(key)
                .and_then(|levels| levels.get(pop_kind))
                .copied()
        })
        .unwrap_or(default);
    let level = u16::try_from(level).ok()?;
    (level <= MAX_PM).then_some(level)
}

/// Resolve the pop-type retinue security modifier in per-mille, with culture inheritance overrides.
#[must_use]
pub fn resolve_retinue(rules: &Rules, culture: &str, pop_kind: &str) -> Option<u16> {
    let (superculture, subgroup, id) = culture_chain(rules, culture);
    let default = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop_kind)
        .map_or(0, |kind| i64::from(kind.security_retinue_pm));
    let level = [id, subgroup, superculture]
        .into_iter()
        .find_map(|key| {
            rules
                .security_retinue
                .get(key)
                .and_then(|levels| levels.get(pop_kind))
                .copied()
        })
        .unwrap_or(default);
    let level = u16::try_from(level).ok()?;
    (level <= MAX_PM).then_some(level)
}

/// Strength bonus in per-mille from a protector's same-snapshot status:
/// `⌊10 × status / 100⌋` whole points × 10 = `⌊status_pm / 100⌋ × 10`.
#[must_use]
pub const fn protector_strength_pm(status_pm: u16) -> i32 {
    ((status_pm / 100) as i32) * 10
}

/// Violence debuff in per-mille: −10 per homicide per 1,000 place people over 12 completed months, floored, down to −250.
#[must_use]
pub fn violence_modifier_pm(homicides: u64, place_people: u64) -> i32 {
    if place_people == 0 || homicides == 0 {
        return 0;
    }
    let points = ((u128::from(homicides) * 1000) / u128::from(place_people))
        .min(u128::from(MAX_VIOLENCE_POINTS));
    let points = i32::try_from(points).unwrap_or(25);
    -points * 10
}

struct BestProtection {
    contract: u64,
    kind: String,
    protector: u64,
    protection_pm: i32,
    strength: Option<(u16, i32)>,
    total_pm: i32,
}

fn place_headcount(place: &PlaceState) -> Option<u64> {
    place.pops.iter().try_fold(0_u64, |sum, pop| {
        pop.workers
            .checked_add(pop.dependents)
            .and_then(|heads| sum.checked_add(heads))
    })
}

impl BestProtection {
    /// The modifiers of this contract: its protection, and its protector's strength when there is any.
    fn modifiers(&self) -> impl Iterator<Item = Modifier> {
        let strength =
            self.strength
                .filter(|&(_, amount_pm)| amount_pm > 0)
                .map(|(status_pm, amount_pm)| Modifier {
                    source: ModifierSource::ProtectorStrength {
                        contract: self.contract,
                        protector: self.protector,
                        status_pm,
                    },
                    amount_pm,
                });
        std::iter::once(Modifier {
            source: ModifierSource::Protection {
                contract: self.contract,
                kind: self.kind.clone(),
                protector: self.protector,
            },
            amount_pm: self.protection_pm,
        })
        .chain(strength)
    }
}

/// People and sampled status of every pop, for the choice of a protector.
fn protectors(state: &EconomyState) -> Option<BTreeMap<u64, (u64, Option<u16>)>> {
    state
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| {
            let status_pm = pop
                .consumption
                .status
                .as_ref()
                .map(|sample| sample.status_pm);
            Some((
                pop.id,
                (pop.workers.checked_add(pop.dependents)?, status_pm),
            ))
        })
        .collect()
}

/// Whether `pop` would want a lord if contract `number` were not there (CK-708).
///
/// The two modifiers that name the contract leave the pop's saved sample, the best other protection in
/// `book` takes their place, and the sum is capped once. A sample that does not name the contract is
/// read as it stands, and a pop without a sample wants none. Nothing saved changes.
pub(crate) fn wants_lord_without(
    rules: &Rules,
    state: &EconomyState,
    book: &ContractBook,
    pop: &crate::PopState,
    number: u64,
) -> Option<bool> {
    let Some(saved) = pop.consumption.security.as_ref() else {
        return Some(false);
    };
    let (own, mut modifiers): (Vec<Modifier>, Vec<Modifier>) =
        saved.modifiers.iter().cloned().partition(|modifier| {
            matches!(
                modifier.source,
                ModifierSource::Protection { contract, .. }
                    | ModifierSource::ProtectorStrength { contract, .. } if contract == number
            )
        });
    if own.is_empty() {
        return Some(saved.security_pm < saved.wanted_pm);
    }
    let best = best_protections(rules, book, &BTreeSet::from([number]), &protectors(state)?);
    if let Some(other) = best.get(&pop.id) {
        modifiers.extend(other.modifiers());
    }
    let without = Snapshot::from_modifiers(saved.wanted_pm, modifiers);
    Some(without.security_pm < without.wanted_pm)
}

fn build_snapshot(
    rules: &Rules,
    pop: &crate::PopState,
    place_people: u64,
    homicides: u64,
    protection: Option<&BestProtection>,
) -> Option<Snapshot> {
    let wanted_pm = resolve_wanted(rules, &pop.culture, &pop.kind)?;
    let retinue_pm = resolve_retinue(rules, &pop.culture, &pop.kind)?;
    let mut modifiers = Vec::new();
    if let Some(chosen) = protection {
        modifiers.extend(chosen.modifiers());
    }
    if place_people > HOME_STRENGTH_PEOPLE {
        modifiers.push(Modifier {
            source: ModifierSource::HomeStrength,
            amount_pm: HOME_STRENGTH_PM,
        });
    }
    if retinue_pm > 0 {
        modifiers.push(Modifier {
            source: ModifierSource::Retinue,
            amount_pm: i32::from(retinue_pm),
        });
    }
    let violence_pm = violence_modifier_pm(homicides, place_people);
    if violence_pm != 0 {
        modifiers.push(Modifier {
            source: ModifierSource::Violence,
            amount_pm: violence_pm,
        });
    }
    Some(Snapshot::from_modifiers(wanted_pm, modifiers))
}

fn best_protections(
    rules: &Rules,
    book: &ContractBook,
    pending_ends: &BTreeSet<u64>,
    pop_info: &BTreeMap<u64, (u64, Option<u16>)>,
) -> BTreeMap<u64, BestProtection> {
    let protecting_kinds: BTreeMap<&str, (usize, u16)> = rules
        .contract_kinds
        .iter()
        .filter_map(|kind| {
            kind.protected_side_index()
                .map(|pair| (kind.id.as_str(), pair))
        })
        .collect();

    let mut best = BTreeMap::<u64, BestProtection>::new();
    for (&number, record) in &book.records {
        if pending_ends.contains(&number)
            || book.estates.contains_key(&record.parties[0])
            || book.estates.contains_key(&record.parties[1])
        {
            continue;
        }
        let Some(&(protected_idx, amount_pm)) = protecting_kinds.get(record.kind.as_str()) else {
            continue;
        };
        let client_id = record.parties[protected_idx];
        let protector_id = record.parties[1 - protected_idx];
        let Some(&(protector_people, protector_status_pm)) = pop_info.get(&protector_id) else {
            continue;
        };
        if protector_people == 0 {
            continue;
        }
        let protection_pm = i32::from(amount_pm);
        let strength =
            protector_status_pm.map(|status_pm| (status_pm, protector_strength_pm(status_pm)));
        let total_pm = protection_pm + strength.map_or(0, |(_, bonus)| bonus);
        // Records iterate in ascending creation number order, so strict `>` keeps the older contract on ties.
        if best
            .get(&client_id)
            .is_none_or(|existing| total_pm > existing.total_pm)
        {
            best.insert(
                client_id,
                BestProtection {
                    contract: number,
                    kind: record.kind.clone(),
                    protector: protector_id,
                    protection_pm,
                    strength,
                    total_pm,
                },
            );
        }
    }
    best
}

/// Sample security for every pop across the world in the monthly or opening snapshot,
/// reading protector status from the same snapshot and excluding contracts pending a forced end.
///
/// # Errors
/// Rejects missing contract range data, population overflow, or invalid security rules.
pub fn sample_world(
    rules: &Rules,
    state: &mut EconomyState,
    date: (u16, u8),
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
) -> Result<(), DataError> {
    let fail = |entry: String, problem: &str| missing_data(entry, problem);
    let pending_ends: BTreeSet<u64> = state
        .contracts
        .pending_forced_ends(&rules.contract_kinds, nearby)
        .map_err(|problem| fail("contracts.security".into(), problem))?
        .into_iter()
        .map(|(number, _)| number)
        .collect();

    let mut place_people = Vec::with_capacity(state.places.len());
    for place in &state.places {
        place_people.push(place_headcount(place).ok_or_else(|| {
            fail(
                format!("places.{}.security", place.id),
                "population overflow",
            )
        })?);
    }
    let pop_info =
        protectors(state).ok_or_else(|| fail("places.security".into(), "population overflow"))?;
    let best = best_protections(rules, &state.contracts, &pending_ends, &pop_info);

    for (place, people) in state.places.iter_mut().zip(place_people) {
        place.security.violence.prepare_month(date.0, date.1);
        place.security.snapshot_people = Some(people);
        let homicides = place.security.violence.completed_total().ok_or_else(|| {
            fail(
                format!("places.{}.security.violence", place.id),
                "homicide count overflow",
            )
        })?;
        let place_id = place.id.clone();
        for pop in &mut place.pops {
            let snapshot = build_snapshot(rules, pop, people, homicides, best.get(&pop.id))
                .ok_or_else(|| {
                    fail(
                        format!("places.{place_id}.security"),
                        "invalid security rules for pop",
                    )
                })?;
            pop.consumption.security_pm = snapshot.security_pm;
            pop.consumption.security = Some(snapshot);
        }
    }
    Ok(())
}

/// Immediately compute security, modifiers and wanted level for a pop created or refilled from
/// zero people after the monthly snapshot, using that day's snapshot inputs and no contracts.
///
/// # Errors
/// Rejects missing pop slots, population or homicide overflow, or invalid security rules.
pub fn sample_new_pop(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
) -> Result<(), DataError> {
    let fail = |problem: &str| missing_data(format!("places.{}.security", place.id), problem);
    let place_people = match place.security.snapshot_people {
        Some(people) => people,
        None => place_headcount(place).ok_or_else(|| fail("population overflow"))?,
    };
    let homicides = place
        .security
        .violence
        .completed_total()
        .ok_or_else(|| fail("homicide count overflow"))?;
    let pop = place
        .pops
        .get_mut(pop_index)
        .ok_or_else(|| fail("pop slot missing"))?;
    let snapshot = build_snapshot(rules, pop, place_people, homicides, None)
        .ok_or_else(|| fail("invalid security rules for pop"))?;
    pop.consumption.security_pm = snapshot.security_pm;
    pop.consumption.security = Some(snapshot);
    Ok(())
}

#[cfg(test)]
mod tests;
