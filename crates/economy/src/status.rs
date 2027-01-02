//! Exact status components and deterministic placement of herd targets.

use crate::fractions::Fraction;
use ck_sim::{Canonical, CanonicalError, Reader};
use serde::Deserialize;
use std::cmp::{Ordering, Reverse};
use std::collections::BTreeMap;

/// A complete profile at one level of culture inheritance.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Component kinds and their shares of full status.
    pub components: Vec<ProfileComponent>,
    /// Full amounts per person, stored as exact numerator/denominator pairs.
    pub full: BTreeMap<String, BTreeMap<String, [i64; 2]>>,
    #[serde(default)]
    /// Sources describing the profile.
    pub sources: Vec<String>,
}

/// The weight of one kind in a culture's status profile.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfileComponent {
    /// Holding or luxury component key.
    pub kind: String,
    /// Share of full status in per-mille.
    pub share: u16,
}

/// One saved component of the monthly status sample, with exact quantities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleComponent {
    /// Component kind.
    pub kind: String,
    /// Weight in the profile, in per-mille.
    pub share: u16,
    /// Holdings measured at the start of the month.
    pub held: Fraction,
    /// Amount that fills this component at that time.
    pub full: Fraction,
    /// Exact fraction of the component filled.
    pub fill: Fraction,
    /// Full amount for one person, absent for luxuries.
    pub per_person: Option<Fraction>,
}

/// Monthly status sample and herd targets; `None` means the pop is not tracked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Status in per-mille, floored once.
    pub status_pm: u16,
    /// Wanted status at the sample.
    pub wanted_pm: u16,
    /// Culture from which the sample was resolved.
    pub culture: String,
    /// The sampled parts in profile order.
    pub components: Vec<SampleComponent>,
    /// Saved exact cattle and horse targets, if the gap made them eligible.
    pub targets: [Option<Fraction>; 2],
}

fn encode_fraction(value: &Fraction, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    value.numerator.to_le_bytes().encode(out)?;
    value.denominator.to_le_bytes().encode(out)
}

fn decode_fraction(input: &mut Reader<'_>) -> Result<Fraction, CanonicalError> {
    let numerator = crate::bigint::Big::from_le_bytes(&Vec::<u8>::decode(input)?);
    let denominator = crate::bigint::Big::from_le_bytes(&Vec::<u8>::decode(input)?);
    if denominator == crate::bigint::Big::default() {
        return Err(CanonicalError::BadTag {
            ty: "status fraction",
            tag: 0,
        });
    }
    Ok(Fraction::new(numerator, denominator))
}

impl Canonical for SampleComponent {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.kind.encode(out)?;
        self.share.encode(out)?;
        encode_fraction(&self.held, out)?;
        encode_fraction(&self.full, out)?;
        encode_fraction(&self.fill, out)?;
        self.per_person.is_some().encode(out)?;
        if let Some(amount) = &self.per_person {
            encode_fraction(amount, out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            kind: String::decode(input)?,
            share: u16::decode(input)?,
            held: decode_fraction(input)?,
            full: decode_fraction(input)?,
            fill: decode_fraction(input)?,
            per_person: if bool::decode(input)? {
                Some(decode_fraction(input)?)
            } else {
                None
            },
        })
    }
}

impl Canonical for Snapshot {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.status_pm.encode(out)?;
        self.wanted_pm.encode(out)?;
        self.culture.encode(out)?;
        self.components.encode(out)?;
        for target in &self.targets {
            target.is_some().encode(out)?;
            if let Some(target) = target {
                encode_fraction(target, out)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let status_pm = u16::decode(input)?;
        let wanted_pm = u16::decode(input)?;
        let culture = String::decode(input)?;
        let components = Vec::<SampleComponent>::decode(input)?;
        let mut targets = [None, None];
        for target in &mut targets {
            if bool::decode(input)? {
                *target = Some(decode_fraction(input)?);
            }
        }
        Ok(Self {
            status_pm,
            wanted_pm,
            culture,
            components,
            targets,
        })
    }
}

/// Resolve a complete inherited profile and the wanted level for one population type.
///
/// Culture overrides replace a profile; wanted levels inherit per population type.
#[must_use]
pub fn resolve<'a>(
    profiles: &'a BTreeMap<String, Profile>,
    wanted: &BTreeMap<String, BTreeMap<String, i64>>,
    superculture: &str,
    subgroup: &str,
    culture: &str,
    pop_kind: &str,
) -> Option<(&'a Profile, u16)> {
    let profile = [culture, subgroup, superculture]
        .into_iter()
        .find_map(|key| profiles.get(key))?;
    if profile.full.get(pop_kind).is_none_or(BTreeMap::is_empty) {
        return Some((profile, 0));
    }
    let default = match pop_kind {
        "noble" => 900,
        "peasant" => 50,
        _ => 0,
    };
    let level = [culture, subgroup, superculture]
        .into_iter()
        .find_map(|key| {
            wanted
                .get(key)
                .and_then(|levels| levels.get(pop_kind))
                .copied()
        })
        .unwrap_or(default);
    let level = u16::try_from(level).ok()?;
    (level <= 1000).then_some((profile, level))
}

impl Profile {
    /// Validate an inherited profile with enough context to identify a bad rule.
    pub(crate) fn validate(&self, culture: &str) -> Result<(), String> {
        let mut kinds = std::collections::BTreeSet::new();
        let mut sum = 0_u32;
        for component in &self.components {
            if !matches!(
                component.kind.as_str(),
                "cattle" | "horses" | "land" | "luxuries"
            ) || !kinds.insert(component.kind.as_str())
            {
                return Err(format!(
                    "status_profile.{culture}.{}: unknown or duplicate kind",
                    component.kind
                ));
            }
            sum += u32::from(component.share);
        }
        if sum != 1000 {
            return Err(format!("status_profile.{culture}: shares must sum to 1000"));
        }
        for (kind, amounts) in &self.full {
            for (component, ratio) in amounts {
                if !kinds.contains(component.as_str())
                    || component == "luxuries"
                    || ratio[0] < 0
                    || ratio[1] <= 0
                {
                    return Err(format!(
                        "status_profile.{culture}.{kind}.{component}: invalid full amount"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Check the required amounts on the profile a culture actually inherits.
    pub(crate) fn validate_full(&self, culture: &str) -> Result<(), String> {
        for kind in ["noble", "peasant"] {
            for component in self
                .components
                .iter()
                .map(|part| part.kind.as_str())
                .filter(|part| *part != "luxuries")
            {
                if !self
                    .full
                    .get(kind)
                    .is_some_and(|amounts| amounts.contains_key(component))
                {
                    return Err(format!(
                        "status_profile.{culture}.{kind}.{component}: missing full amount"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// A component's share and its exact monthly fill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Component {
    pub(crate) share: u16,
    pub(crate) held: Fraction,
    pub(crate) full: Fraction,
}

impl Component {
    fn fill(&self) -> Fraction {
        if self.full == Fraction::integer(0) {
            Fraction::integer(1)
        } else {
            self.held.div(&self.full).min(&Fraction::integer(1))
        }
    }
}

/// Add exact weighted fills and floor once, as opposed to flooring each component.
pub(crate) fn value(people: u64, components: &[Component]) -> Option<u16> {
    if people == 0 {
        return Some(0);
    }
    let total = components
        .iter()
        .fold(Fraction::integer(0), |sum, component| {
            sum.add(
                &component
                    .fill()
                    .mul(&Fraction::integer(u128::from(component.share))),
            )
        });
    let whole = total.numerator.divmod(&total.denominator).0.to_u128()?;
    u16::try_from(whole).ok().filter(|value| *value <= 1000)
}

/// Form one immutable monthly sample from exact holdings.
#[expect(
    clippy::option_option,
    reason = "Distinguish an untracked pop from an invalid sample."
)]
pub(crate) fn sample(
    profile: &Profile,
    kind: &str,
    culture: &str,
    people: u64,
    wanted: u16,
    holdings: &BTreeMap<String, Fraction>,
    luxuries_pm: u16,
) -> Option<Option<Snapshot>> {
    let Some(full_amounts) = profile.full.get(kind) else {
        return Some(None);
    };
    if full_amounts.is_empty() {
        return Some(None);
    }
    let mut components = Vec::with_capacity(profile.components.len());
    let mut weighted = Vec::with_capacity(profile.components.len());
    for component in &profile.components {
        let (held, full, per_person) = if component.kind == "luxuries" {
            (
                Fraction::ratio(u128::from(luxuries_pm), 1000),
                Fraction::integer(1),
                None,
            )
        } else {
            let ratio = full_amounts.get(&component.kind).copied().unwrap_or([0, 1]);
            if ratio[0] < 0 || ratio[1] <= 0 {
                return None;
            }
            let numerator = u128::try_from(ratio[0]).ok()?;
            let denominator = u128::try_from(ratio[1]).ok()?;
            (
                holdings
                    .get(&component.kind)
                    .cloned()
                    .unwrap_or_else(|| Fraction::integer(0)),
                Fraction::ratio(numerator * u128::from(people), denominator),
                Some(Fraction::ratio(numerator, denominator)),
            )
        };
        let part = Component {
            share: component.share,
            held: held.clone(),
            full: full.clone(),
        };
        let filled = part.fill();
        weighted.push(part);
        components.push(SampleComponent {
            kind: component.kind.clone(),
            share: component.share,
            held,
            full,
            fill: filled,
            per_person,
        });
    }
    let status_pm = value(people, &weighted)?;
    let mut targets = [None, None];
    if people > 0 && status_pm < wanted {
        for (index, kind) in ["cattle", "horses"].into_iter().enumerate() {
            if let Some(part) = components.iter().find(|part| part.kind == kind)
                && part.fill.cmp(&Fraction::integer(1)) == Ordering::Less
            {
                targets[index] = Some(part.full.clone());
            }
        }
    }
    Some(Some(Snapshot {
        status_pm,
        wanted_pm: wanted,
        culture: culture.into(),
        components,
        targets,
    }))
}

/// Resolve the living shares without assigning an unsettled estate to its co-owners.
pub(crate) fn owner_shares(
    place: &crate::PlaceState,
    book: &crate::contracts::ContractBook,
) -> Option<Vec<Vec<u16>>> {
    let mut result = Vec::with_capacity(place.buildings.len());
    for building in 0..place.buildings.len() {
        let (mut shares, _) = crate::owner_shares_readonly(place, building).ok()?;
        let slot = u32::try_from(building).ok()?;
        let held: Vec<u16> = book
            .estates
            .values()
            .filter(|estate| estate.place == place.id)
            .filter_map(|estate| estate.owner_shares.get(&slot).copied())
            .collect();
        if !held.is_empty() {
            for (pop, share) in place.pops.iter().zip(&mut shares) {
                if book.estates.contains_key(&pop.id) {
                    *share = 0;
                }
            }
            shares = crate::contracts::EstateHold::living_shares(&shares, &held)?;
        }
        result.push(
            shares
                .into_iter()
                .map(u16::try_from)
                .collect::<Result<_, _>>()
                .ok()?,
        );
    }
    Some(result)
}

/// Capture all status components before the day's other phases.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The monthly snapshot samples every building before any pop is updated."
)]
pub fn sample_place(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
) -> Result<(), crate::DataError> {
    if rules.status_profile.is_empty() {
        return Ok(());
    }
    let fail = || {
        crate::missing_data(
            format!("places.{}.status", place.id),
            "invalid status holdings or profile",
        )
    };
    let shares = owner_shares(place, book).ok_or_else(fail)?;
    let mut holdings = vec![BTreeMap::<String, Fraction>::new(); place.pops.len()];
    for (index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        let mut land = 0_u128;
        for record in &building.level_records {
            let method = definition
                .methods
                .get(usize::try_from(record.method).map_err(|_| fail())?)
                .ok_or_else(fail)?;
            let amount = if method.herding.is_some() {
                u128::from(method.herding_land_size.unwrap_or(0))
            } else if method.resource == "usable_land" {
                u128::from(definition.land_per_level)
            } else if matches!(method.resource.as_str(), "forest" | "bog") {
                u128::from(method.cells_per_level.unwrap_or(0))
            } else {
                0
            };
            land = land.checked_add(amount).ok_or_else(fail)?;
        }
        for (owner, &share) in shares[index]
            .iter()
            .enumerate()
            .filter(|(_, share)| **share > 0)
        {
            let factor = Fraction::ratio(u128::from(share), 1000);
            let add = |row: &mut BTreeMap<String, Fraction>, key: &str, amount: u128| {
                let entry = row
                    .entry(key.to_owned())
                    .or_insert_with(|| Fraction::integer(0));
                *entry = entry.add(&Fraction::integer(amount).mul(&factor));
            };
            add(&mut holdings[owner], "land", land);
            for (species, amount) in building.herds.iter().enumerate() {
                let id = &rules.herd_species.get(species).ok_or_else(fail)?.animal;
                if id == "cattle" || id == "horses" {
                    add(&mut holdings[owner], id, u128::from(*amount));
                }
            }
        }
    }
    // The animals a household has in harness are its own and count beside its share of the herds, at home or away (CK-731, CK-882). So do
    // those of its jobs that were given up, until somebody takes them.
    for (species, definition) in rules.herd_species.iter().enumerate() {
        let id = &definition.animal;
        if id == "cattle" || id == "horses" {
            for (holding, heads) in holdings
                .iter_mut()
                .zip(crate::trade_data::in_harness(place, species))
                .enumerate()
                .map(|(pop, (holding, heads))| {
                    let loose = place.trade.offered(pop, species);
                    (holding, heads.saturating_add(loose))
                })
                .filter(|(_, heads)| *heads > 0)
            {
                let entry = holding
                    .entry(id.clone())
                    .or_insert_with(|| Fraction::integer(0));
                *entry = entry.add(&Fraction::integer(u128::from(heads)));
            }
        }
    }
    let id = place.id.clone();
    for (pop, holding) in place.pops.iter_mut().zip(&holdings) {
        let fail = || {
            crate::missing_data(
                format!("places.{id}.status"),
                "invalid status holdings or profile",
            )
        };
        let culture = rules.peoples.culture(&pop.culture);
        let (superculture, subgroup, id) = culture.map_or(
            ("", pop.culture.as_str(), pop.culture.as_str()),
            |culture| {
                (
                    culture.superculture.as_str(),
                    culture.subgroup.as_str(),
                    culture.id.as_str(),
                )
            },
        );
        let (profile, wanted) = resolve(
            &rules.status_profile,
            &rules.status_wanted,
            superculture,
            subgroup,
            id,
            &pop.kind,
        )
        .ok_or_else(fail)?;
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
        pop.consumption.status = sample(
            profile,
            &pop.kind,
            &pop.culture,
            people,
            wanted,
            holding,
            pop.consumption.luxuries_pm,
        )
        .ok_or_else(fail)?;
        pop.consumption.status_pm = pop
            .consumption
            .status
            .as_ref()
            .map_or(0, |sample| sample.status_pm);
    }
    Ok(())
}

/// Place each owner's remaining exact need into its buildings in descending share order.
/// `initial` and `limits` select either purchase lines or the live-head reserve.
/// Shares are per-mille, indexed by building then owner; estate shares may sum below 1000.
pub(crate) fn place_targets(
    targets: &[Option<Fraction>],
    shares: &[Vec<u16>],
    initial: &[u64],
    limits: &[u64],
) -> Option<(Vec<u64>, Vec<Vec<u64>>)> {
    if shares.len() != initial.len()
        || limits.len() != initial.len()
        || shares.iter().any(|row| row.len() != targets.len())
    {
        return None;
    }
    let mut lines = initial.to_vec();
    let mut raises = vec![vec![0_u64; targets.len()]; lines.len()];
    for (owner, target) in targets.iter().enumerate() {
        let Some(target) = target else { continue };
        let credited = lines
            .iter()
            .zip(shares)
            .fold(Fraction::integer(0), |sum, (line, row)| {
                sum.add(&Fraction::ratio(
                    u128::from(*line) * u128::from(row[owner]),
                    1000,
                ))
            });
        let Some(mut need) = target.sub(&credited) else {
            continue;
        };
        let mut order: Vec<usize> = (0..lines.len()).filter(|&b| shares[b][owner] > 0).collect();
        order.sort_by_key(|&b| (Reverse(shares[b][owner]), b));
        for building in order {
            if need == Fraction::integer(0) {
                break;
            }
            let share = Fraction::ratio(u128::from(shares[building][owner]), 1000);
            let exact = need.div(&share);
            let (whole, remainder) = exact.numerator.divmod(&exact.denominator);
            let rounded = whole
                .to_u128()?
                .checked_add(u128::from(remainder != crate::bigint::Big::default()))?;
            let room = limits[building].saturating_sub(lines[building]);
            let delta = u64::try_from(rounded.min(u128::from(room))).ok()?;
            lines[building] = lines[building].checked_add(delta)?;
            raises[building][owner] = delta;
            let contribution = share.mul(&Fraction::integer(u128::from(delta)));
            need = if contribution.cmp(&need) == Ordering::Less {
                need.sub(&contribution)?
            } else {
                Fraction::integer(0)
            };
        }
    }
    Some((lines, raises))
}

/// Status-only additions and protected heads by building and species.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HerdPlan {
    /// The heads that stay for their standing.
    pub reserve: Vec<Vec<u64>>,
    pub(crate) increments: Vec<Vec<Vec<u64>>>,
    pub(crate) room: Vec<[bool; 2]>,
    pub(crate) unmet: Vec<[bool; 2]>,
}

/// Rebuild the claim at a reader that carries the place's estate snapshot.
pub fn herd_plan_with_locks(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
    unlocked: bool,
) -> Option<HerdPlan> {
    let mut book = crate::contracts::ContractBook::default();
    book.estates.clone_from(locks.status_estates());
    herd_plan(rules, place, &book, unlocked.then_some(locks))
}

type FundedStatusRead = (Vec<crate::StatusOrder>, Vec<[bool; 2]>, Vec<[bool; 2]>);

/// The funded orders for status herds among the `rows` of a place's homes, and for each home whether it has room for cattle and horses and
/// whether it still needs them.
///
/// # Errors
/// Returns an error for rows or herds that do not fit the place.
pub fn funded_status_rows(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
    rows: &[Vec<crate::market_data::Want>],
) -> Result<FundedStatusRead, crate::DataError> {
    let fail = || crate::missing_data("market.status".into(), "invalid funded status row");
    let plan = herd_plan_with_locks(rules, place, locks, true).ok_or_else(fail)?;
    let mut result = Vec::new();
    for (pop, rows) in rows.iter().enumerate() {
        for row in rows {
            if let crate::market_data::Destination::Herd {
                building, species, ..
            } = row.destination
            {
                let extra = u128::from(
                    *plan
                        .increments
                        .get(building)
                        .and_then(|row| row.get(pop))
                        .and_then(|row| row.get(species))
                        .ok_or_else(fail)?,
                );
                let funded = row
                    .funded
                    .saturating_sub(row.units.saturating_sub(extra))
                    .min(extra);
                if funded > 0 {
                    result.push(crate::StatusOrder {
                        pop,
                        building,
                        species,
                        heads: u64::try_from(funded).map_err(|_| fail())?,
                    });
                }
            }
        }
    }
    Ok((result, plan.room, plan.unmet))
}

/// Compute one live view of status claims. For market and jobs, `locks` selects
/// the unlocked herd; daily carcass commitments pass `None` for physical heads.
#[expect(
    clippy::too_many_lines,
    reason = "Purchase placement and both reserve views use the same ownership snapshot."
)]
pub(crate) fn herd_plan(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    book: &crate::contracts::ContractBook,
    locks: Option<&crate::contracts::PlaceEstateLocks>,
) -> Option<HerdPlan> {
    let buildings = place.buildings.len();
    let owners = place.pops.len();
    let species = rules.herd_species.len();
    let mut plan = HerdPlan {
        reserve: vec![vec![0; species]; buildings],
        increments: vec![vec![vec![0; species]; owners]; buildings],
        room: if place
            .pops
            .iter()
            .any(|pop| pop.consumption.status.is_some())
        {
            vec![[false; 2]; owners]
        } else {
            Vec::new()
        },
        unmet: if place
            .pops
            .iter()
            .any(|pop| pop.consumption.status.is_some())
        {
            vec![[false; 2]; owners]
        } else {
            Vec::new()
        },
    };
    if !place.pops.iter().any(|pop| {
        pop.consumption
            .status
            .as_ref()
            .is_some_and(|status| status.targets.iter().any(Option::is_some))
    }) {
        return Some(plan);
    }
    let shares = owner_shares(place, book)?;
    let maxima = place
        .buildings
        .iter()
        .map(|building| crate::herd_maximums(rules, building).ok())
        .collect::<Option<Vec<_>>>()?;
    for (target_index, animal) in ["cattle", "horses"].into_iter().enumerate() {
        let Some(species_index) = rules
            .herd_species
            .iter()
            .position(|entry| entry.animal == animal)
        else {
            continue;
        };
        let targets: Vec<_> = place
            .pops
            .iter()
            .map(|pop| {
                pop.consumption
                    .status
                    .as_ref()
                    .and_then(|status| status.targets[target_index].clone())
            })
            .collect();
        let physical: Vec<u64> = place
            .buildings
            .iter()
            .map(|building| building.herds.get(species_index).copied().unwrap_or(0))
            .collect();
        let mut base = Vec::with_capacity(buildings);
        let mut limits = Vec::with_capacity(buildings);
        for building in 0..buildings {
            let max = maxima[building][species_index];
            let ordinary = max.map_or(0, |max| crate::herd_standard_level(rules, max));
            base.push(physical[building].max(ordinary));
            limits.push(max.unwrap_or(0).max(base[building]));
        }
        let (lines, additions) = place_targets(&targets, &shares, &base, &limits)?;
        for owner in 0..owners {
            if let Some(target) = &targets[owner] {
                let credited =
                    lines
                        .iter()
                        .zip(&shares)
                        .fold(Fraction::integer(0), |sum, (line, shares)| {
                            sum.add(&Fraction::ratio(
                                u128::from(*line) * u128::from(shares[owner]),
                                1000,
                            ))
                        });
                let raised = additions.iter().any(|row| row[owner] > 0);
                plan.unmet[owner][target_index] =
                    raised || target.cmp(&credited) == Ordering::Greater;
                plan.room[owner][target_index] = raised
                    || lines
                        .iter()
                        .enumerate()
                        .any(|(b, line)| shares[b][owner] > 0 && *line < limits[b]);
            }
        }
        let present = physical
            .iter()
            .enumerate()
            .map(|(building, &heads)| {
                locks.map_or(Some(heads), |locks| {
                    locks.building_available(
                        building,
                        crate::contracts::Resource::Herd(u32::try_from(species_index).ok()?),
                        heads,
                    )
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let (reserve, _) = place_targets(&targets, &shares, &vec![0; buildings], &present)?;
        for building in 0..buildings {
            plan.reserve[building][species_index] = reserve[building];
            for (owner, &increment) in additions[building].iter().enumerate() {
                plan.increments[building][owner][species_index] = increment;
            }
        }
    }
    Some(plan)
}

#[cfg(test)]
mod tests;
