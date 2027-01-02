//! Ownership shares.

use std::collections::BTreeMap;

use super::{
    BuildingState, DataError, PlaceState, PopState, StorageIdentity, largest_remainder,
    missing_data, workshop_earnings::WorkshopEarnings,
};

#[path = "ownership_shares/may_leave.rs"]
mod may_leave;
pub use may_leave::may_leave;

/// The kind of people that owns a building of this `kind`, if one does.
#[must_use]
pub fn owner_kind(kind: &str) -> Option<&'static str> {
    match kind {
        kind if is_farm_like(kind) => Some("peasant"),
        "monastery" | "nunnery" => Some("clergy"),
        "demesne" => Some("noble"),
        _ => None,
    }
}

/// The culture whose recipes a building follows at the start: that of the largest pop of the kind that owns it, else of the largest pop.
#[must_use]
pub fn opening_recipe_culture(pops: &[PopState], kind: &str) -> Option<String> {
    let owner_kind = owner_kind(kind).unwrap_or_default();
    let largest = |owner_only: bool| {
        pops.iter()
            .enumerate()
            .filter(|(_, pop)| !owner_only || pop.kind == owner_kind)
            .filter(|(_, pop)| pop.workers > 0 || pop.dependents > 0)
            .max_by(|(a, left), (b, right)| {
                (u128::from(left.workers) + u128::from(left.dependents))
                    .cmp(&(u128::from(right.workers) + u128::from(right.dependents)))
                    .then_with(|| b.cmp(a))
            })
            .map(|(_, pop)| pop.culture.clone())
    };
    largest(true).or_else(|| largest(false))
}

pub(super) fn update_recipe_culture(
    pops: &[PopState],
    building: &mut BuildingState,
    shares: &[u64],
) {
    if !building.employment.iter().any(|entry| entry.workers > 0)
        && building.paused_owners.is_empty()
    {
        return;
    }
    if let Some((index, _)) = shares
        .iter()
        .enumerate()
        .filter(|(_, share)| **share > 0)
        .max_by(|(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)))
        && let Some(pop) = pops.get(index)
    {
        building.recipe_state.culture = Some(pop.culture.clone());
    }
}

/// Whether a building of this kind is a craft workshop.
#[must_use]
#[inline]
pub fn is_craft_workshop(kind: &str) -> bool {
    matches!(
        kind,
        "wright" | "masons_yard" | "lime_kiln" | "charcoal_pile" | "bloomery" | "smithy"
    )
}

/// Whether the start keeps peasants without work for the places of a building, to become labourers there: a craft workshop or a lumber
/// camp (CK-821).
#[must_use]
pub fn is_workshop_or_camp(kind: &str) -> bool {
    kind == "lumber_camp" || is_craft_workshop(kind)
}

/// Whether a building's owners are the pops that work it, as a farm's are (the wright's workshop is one: CK-495).
#[must_use]
pub fn is_farm_like(kind: &str) -> bool {
    kind == "farm" || is_craft_workshop(kind)
}

/// Resolve ownership in pop order, persisting inheritance and abandonment.
/// Returned shares add to 1000 unless the building is abandoned.
///
/// # Errors
/// Returns an error for malformed dimensions or arithmetic overflow.
pub fn resolve_owner_shares(
    place: &mut PlaceState,
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    let shares = resolve_owner_shares_for(&place.pops, &mut place.buildings, building_index)?;
    for (index, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
        let slot = u32::try_from(index)
            .map_err(|_| missing_data("ownership".into(), "pop index overflow"))?;
        place.buildings[building_index].wage_arrears.remove(&slot);
        place.buildings[building_index].wage_current.remove(&slot);
        place.buildings[building_index]
            .workers_part
            .drawn
            .remove(&slot);
    }
    Ok(shares)
}

/// Resolve every building of a place in building order. A step that empties a pop does this before its result can be saved: until
/// the next noon or supper, the place could otherwise owe wages to the pop that is now the owner.
///
/// # Errors
/// Returns the first building's error, with the buildings before it already resolved.
pub fn resolve_place_ownership(place: &mut PlaceState) -> Result<(), DataError> {
    for index in 0..place.buildings.len() {
        resolve_owner_shares(place, index)?;
    }
    Ok(())
}

/// [`resolve_place_ownership`] after people left a pop, if nobody is left in it.
///
/// # Errors
/// Returns the error of [`resolve_place_ownership`].
pub fn resolve_emptied_pop(place: &mut PlaceState, pop_index: usize) -> Result<(), DataError> {
    if place.pops[pop_index].workers == 0 && place.pops[pop_index].dependents == 0 {
        resolve_place_ownership(place)?;
    }
    Ok(())
}

fn retained_paused_owners(
    building: &mut BuildingState,
    people: &[u64],
) -> Result<Option<Vec<u64>>, DataError> {
    if building.employment.iter().any(|entry| entry.workers > 0) {
        // A workshop keeps the record of its last owners while people work there (CK-657).
        if !is_craft_workshop(&building.kind) {
            building.paused_owners.clear();
        }
    } else if !building.paused_owners.is_empty() {
        let weights = (0..people.len())
            .map(|index| {
                if people[index] == 0 {
                    0
                } else {
                    u32::try_from(index)
                        .ok()
                        .and_then(|slot| building.paused_owners.get(&slot).copied())
                        .unwrap_or(0)
                }
            })
            .collect::<Vec<_>>();
        if weights.iter().any(|weight| *weight > 0) {
            let retained = largest_remainder(1000, &weights)
                .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
            building.paused_owners = retained
                .iter()
                .enumerate()
                .filter(|(_, share)| **share > 0)
                .map(|(index, share)| (u32::try_from(index).expect("saved pop slot fits"), *share))
                .collect();
            return Ok(Some(retained));
        }
        building.paused_owners.clear();
    }
    Ok(None)
}

/// Save this morning's owners of every workshop that has workers, so that it keeps them when nobody works there (CK-657).
///
/// # Errors
/// Returns an error if the owners cannot be resolved.
pub fn record_workshop_owners(place: &mut PlaceState) -> Result<(), DataError> {
    for index in 0..place.buildings.len() {
        let building = &place.buildings[index];
        if building.abandoned
            || !is_craft_workshop(&building.kind)
            || building.employment.iter().all(|entry| entry.workers == 0)
        {
            continue;
        }
        let (shares, _) = owner_shares_readonly(place, index)?;
        let owners = shares
            .into_iter()
            .enumerate()
            .filter(|(_, share)| *share > 0)
            .map(|(slot, share)| u32::try_from(slot).map(|slot| (slot, share)))
            .collect::<Result<_, _>>()
            .map_err(|_| missing_data("ownership".into(), "pop slot overflow"))?;
        let building = &mut place.buildings[index];
        building.paused_owners = owners;
        // The first hire ends the opening owner's part for good.
        building.opening_owner = None;
    }
    Ok(())
}

/// What the buildings of a place recorded of a pop that has no people left, kept so that a staged removal can put it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgottenOwner {
    /// Buildings the pop had inherited.
    heirs: Vec<usize>,
    /// Workshops it opened that nobody was hired to.
    openers: Vec<usize>,
    /// Buildings whose record of last owners named it, with that record as it was.
    records: Vec<(usize, BTreeMap<u32, u64>)>,
    /// Ruins whose record of last standing owners named it, with that record as it was.
    ruins: Vec<(usize, BTreeMap<u32, u64>)>,
}

/// Take a slot off a record of owners and scale the others back to 1000. Returns the record as it was, or `None` if the slot was not
/// in it. A record left empty stays empty: a ruin then has no owner, and any other building is resolved by the usual rule.
fn forget_recorded_owner(record: &mut BTreeMap<u32, u64>, slot: u32) -> Option<BTreeMap<u32, u64>> {
    if !record.contains_key(&slot) {
        return None;
    }
    let before = record.clone();
    record.remove(&slot);
    let weights = record.values().copied().collect::<Vec<_>>();
    if let Ok(shares) = largest_remainder(1000, &weights) {
        for (share, scaled) in record.values_mut().zip(shares) {
            *share = scaled;
        }
        record.retain(|_, share| *share > 0);
    }
    Some(before)
}

impl ForgottenOwner {
    /// Stop every building of the place from naming a pop with no people as its heir, opening owner or recorded owner (a ruin's
    /// too), and scale the other recorded owners back to 1000 (CK-675). A pop that still has people keeps its records. Every
    /// step that can take a pop's last person calls this at once: a save must not name an owner with no people, and a later
    /// pop of the slot must not own what the old one did.
    pub fn clear(place: &mut PlaceState, pop_index: usize) -> Self {
        let mut forgotten = Self::default();
        let empty = place
            .pops
            .get(pop_index)
            .is_some_and(|pop| pop.workers == 0 && pop.dependents == 0);
        // The records are keyed by `u32`, so a slot past it has none.
        let (true, Ok(slot)) = (empty, u32::try_from(pop_index)) else {
            return forgotten;
        };
        for (index, building) in place.buildings.iter_mut().enumerate() {
            if building.heir == Some(slot) {
                building.heir = None;
                forgotten.heirs.push(index);
            }
            if building.opening_owner == Some(slot) {
                building.opening_owner = None;
                forgotten.openers.push(index);
            }
            if let Some(record) = forget_recorded_owner(&mut building.paused_owners, slot) {
                forgotten.records.push((index, record));
            }
            if let Some(record) = forget_recorded_owner(&mut building.condition.ruin_owners, slot) {
                forgotten.ruins.push((index, record));
            }
        }
        forgotten
    }

    /// Put back exactly what [`clear`](Self::clear) removed.
    pub(super) fn restore(&self, place: &mut PlaceState, pop_index: usize) {
        let slot = u32::try_from(pop_index).ok();
        for index in &self.heirs {
            if let Some(building) = place.buildings.get_mut(*index) {
                building.heir = slot;
            }
        }
        for index in &self.openers {
            if let Some(building) = place.buildings.get_mut(*index) {
                building.opening_owner = slot;
            }
        }
        for (index, record) in &self.records {
            if let Some(building) = place.buildings.get_mut(*index) {
                building.paused_owners.clone_from(record);
            }
        }
        for (index, record) in &self.ruins {
            if let Some(building) = place.buildings.get_mut(*index) {
                building.condition.ruin_owners.clone_from(record);
            }
        }
    }
}

fn storage_owner_weights(
    storage: &StorageIdentity,
    pops: &[PopState],
    people: &[u64],
) -> Result<Vec<u64>, DataError> {
    owner_type_weights(&storage.owner_type, pops, people)
}

/// The people of the pops of an owner type: `religious` is the clergy, `noble` the nobles and `peasant` the peasants.
/// The kind of pop that a building of its sort belongs to, whoever holds it now.
#[must_use]
pub fn owner_pop_kind(building: &BuildingState) -> &'static str {
    match building.owner_type.as_deref() {
        Some("religious") => "clergy",
        Some("noble") => "noble",
        Some(_) => "peasant",
        None => match building.kind.as_str() {
            "demesne" => "noble",
            "monastery" | "nunnery" => "clergy",
            _ => "peasant",
        },
    }
}

fn owner_type_weights(
    owner_type: &str,
    pops: &[PopState],
    people: &[u64],
) -> Result<Vec<u64>, DataError> {
    let owner = match owner_type {
        "religious" => "clergy",
        "noble" => "noble",
        "peasant" => "peasant",
        _ => {
            return Err(missing_data(
                "ownership.storage".into(),
                "unknown storage owner type",
            ));
        }
    };
    Ok(pops
        .iter()
        .zip(people)
        .map(|(pop, count)| if pop.kind == owner { *count } else { 0 })
        .collect())
}

/// For each pop, whether it may keep a store: the owners, and for an abandoned store the pops of its original owners or, without those, every pop with people.
///
/// # Errors
/// Returns an error for a store whose owners cannot be worked out.
pub fn storage_keeper_pool(
    place: &mut PlaceState,
    building: usize,
) -> Result<Vec<bool>, DataError> {
    if !place.buildings[building].abandoned {
        return Ok(resolve_owner_shares(place, building)?
            .into_iter()
            .map(|share| share > 0)
            .collect());
    }
    let people = place
        .pops
        .iter()
        .map(|pop| {
            pop.workers
                .checked_add(pop.dependents)
                .ok_or_else(|| missing_data("ownership".into(), "population overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let storage = place.buildings[building]
        .storage
        .as_ref()
        .ok_or_else(|| missing_data("ownership.storage".into(), "missing storage identity"))?;
    let original = storage_owner_weights(storage, &place.pops, &people)?;
    let has_original = original.iter().any(|&count| count > 0);
    Ok(original
        .iter()
        .zip(people)
        .map(|(original, people)| {
            if has_original {
                *original > 0
            } else {
                people > 0
            }
        })
        .collect())
}

/// The shares of the opening owner of an unstaffed workshop, its sole owner until the first hire, which clears it for good, or the day
/// its pop has no people, which clears it as it clears an heir (the workshop is then resolved like any building with nobody employed).
/// `None` when there is no opening owner left.
fn opening_owner_shares(
    pops: &[PopState],
    building: &mut BuildingState,
    people: &[u64],
) -> Option<Vec<u64>> {
    let slot = usize::try_from(building.opening_owner?).ok();
    let staffed = building.employment.iter().any(|entry| entry.workers > 0);
    let alive = slot
        .and_then(|index| people.get(index))
        .is_some_and(|count| *count > 0);
    if staffed || !alive {
        building.opening_owner = None;
        return None;
    }
    let mut shares = vec![0; people.len()];
    *shares.get_mut(slot?)? = 1000;
    update_recipe_culture(pops, building, &shares);
    Some(shares)
}

/// The weights of a storehouse's owners: the pops that own any building before it.
fn storehouse_owner_weights(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    people: &[u64],
) -> Result<Vec<u64>, DataError> {
    let mut served = vec![false; people.len()];
    for prior in 0..building_index {
        let prior_shares = resolve_owner_shares_for(pops, buildings, prior)?;
        for (owned, share) in served.iter_mut().zip(prior_shares) {
            *owned |= share > 0;
        }
    }
    Ok(people
        .iter()
        .zip(served)
        .map(|(count, owns)| if owns { *count } else { 0 })
        .collect())
}

fn release_departed_maintenance_owners(building: &mut BuildingState) {
    if building.abandoned {
        building.condition.repair_intent = None;
        building.condition.repair_reserve.clear();
    }
}

fn normalized_ruin_owners(
    building: &BuildingState,
    people: &[u64],
) -> Result<Option<Vec<u64>>, DataError> {
    let weights = people
        .iter()
        .enumerate()
        .map(|(index, count)| {
            if *count == 0 {
                0
            } else {
                u32::try_from(index)
                    .ok()
                    .and_then(|slot| building.condition.ruin_owners.get(&slot).copied())
                    .unwrap_or(0)
            }
        })
        .collect::<Vec<_>>();
    if weights.iter().any(|weight| *weight != 0) {
        let shares = largest_remainder(1000, &weights)
            .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
        for (slot, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
            let _ = u32::try_from(slot)
                .map_err(|_| missing_data("ownership".into(), "ruin owner slot overflow"))?;
        }
        Ok(Some(shares))
    } else {
        Ok(None)
    }
}

/// Settle who owns a building now and give the share of each pop.
///
/// # Errors
/// Returns an error for a building that is not there or a number that overflows.
#[expect(
    clippy::too_many_lines,
    reason = "Ownership resolution retains and releases every saved ownership form."
)]
pub fn resolve_owner_shares_for(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    if building_index >= buildings.len() {
        return Err(missing_data(
            "ownership".to_owned(),
            "building index out of range",
        ));
    }
    let people = pops
        .iter()
        .map(|pop| {
            pop.workers
                .checked_add(pop.dependents)
                .ok_or_else(|| missing_data("ownership".to_owned(), "population overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let heir = buildings[building_index]
        .heir
        .and_then(|slot| usize::try_from(slot).ok())
        .filter(|slot| people.get(*slot).copied().unwrap_or(0) > 0);
    if heir.is_none() {
        buildings[building_index].heir = None;
    }
    let mut shares = vec![0; people.len()];
    if buildings[building_index].abandoned {
        buildings[building_index].paused_owners.clear();
        buildings[building_index].opening_owner = None;
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(shares);
    }
    if buildings[building_index].condition.ruins_only {
        if let Some(retained) = normalized_ruin_owners(&buildings[building_index], &people)? {
            shares = retained;
            buildings[building_index].condition.ruin_owners = shares
                .iter()
                .enumerate()
                .filter(|(_, share)| **share != 0)
                .map(|(slot, &share)| u32::try_from(slot).map(|slot| (slot, share)))
                .collect::<Result<_, _>>()
                .map_err(|_| missing_data("ownership".into(), "ruin owner slot overflow"))?;
        }
        update_recipe_culture(pops, &mut buildings[building_index], &shares);
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(shares);
    }
    if let Some(owner) = opening_owner_shares(pops, &mut buildings[building_index], &people) {
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(owner);
    }
    if let Some(retained) = retained_paused_owners(&mut buildings[building_index], &people)? {
        update_recipe_culture(pops, &mut buildings[building_index], &retained);
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(retained);
    }
    if let Some(slot) = heir {
        shares[slot] = 1000;
        update_recipe_culture(pops, &mut buildings[building_index], &shares);
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(shares);
    }
    let kind = buildings[building_index].kind.clone();
    let weights = if let Some(storage) = &buildings[building_index].storage {
        storage_owner_weights(storage, pops, &people)?
    } else if let Some(owner_type) = &buildings[building_index].owner_type {
        owner_type_weights(owner_type, pops, &people)?
    } else if kind == "storehouse" {
        storehouse_owner_weights(pops, buildings, building_index, &people)?
    } else {
        let employment = &buildings[building_index].employment;
        if employment.len() != people.len() {
            return Err(missing_data(
                "ownership".to_owned(),
                "employment dimensions do not match",
            ));
        }
        people
            .iter()
            .enumerate()
            .map(|(index, count)| match kind.as_str() {
                "demesne" if pops[index].kind == "noble" => *count,
                "monastery" | "nunnery" if pops[index].kind == "clergy" => *count,
                kind if is_farm_like(kind) && *count > 0 => employment[index].workers,
                _ => 0,
            })
            .collect()
    };
    if weights.iter().any(|weight| *weight > 0) {
        let result = largest_remainder(1000, &weights)
            .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
        update_recipe_culture(pops, &mut buildings[building_index], &result);
        release_departed_maintenance_owners(&mut buildings[building_index]);
        return Ok(result);
    }
    let employment = &buildings[building_index].employment;
    if employment.len() != people.len() {
        return Err(missing_data(
            "ownership".to_owned(),
            "employment dimensions do not match",
        ));
    }
    let heir = employment
        .iter()
        .enumerate()
        .filter(|(index, entry)| people[*index] > 0 && entry.workers > 0)
        .max_by(|(a, left), (b, right)| left.workers.cmp(&right.workers).then_with(|| b.cmp(a)))
        .map(|(index, _)| index);
    if let Some(index) = heir {
        buildings[building_index].heir = Some(
            u32::try_from(index)
                .map_err(|_| missing_data("ownership".to_owned(), "pop index overflow"))?,
        );
        shares[index] = 1000;
    } else {
        buildings[building_index].abandoned = true;
        buildings[building_index].earnings = WorkshopEarnings::default();
        buildings[building_index].recipe_state.church_light = 0;
    }
    update_recipe_culture(pops, &mut buildings[building_index], &shares);
    release_departed_maintenance_owners(&mut buildings[building_index]);
    Ok(shares)
}

/// Read-only ownership shares under `OwnershipRead::Existing` (used by market/building callers
/// that deliberately preserve CK-532's pre-ruin semantics without mutating `PlaceState`).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn owner_shares_readonly(
    place: &PlaceState,
    building_index: usize,
) -> Result<(Vec<u64>, bool), DataError> {
    checked_readonly_shares(place, building_index, OwnershipRead::Existing)
}

/// Read-only equivalent of `resolve_owner_shares`: preserves ruin-owner precedence (including
/// recursive storehouse reads) and returns `(shares, abandoned)` without cloning or mutating
/// `PlaceState` or `BuildingState`. Allocates memoization only when recursive storehouse
/// resolution is actually entered.
///
/// # Errors
/// Rejects out-of-range building indices, invalid ownership share totals, or inconsistent place state.
pub fn resolved_owner_shares_readonly(
    place: &PlaceState,
    building_index: usize,
) -> Result<(Vec<u64>, bool), DataError> {
    checked_readonly_shares(place, building_index, OwnershipRead::Contract)
}

/// Per-place memo for read-only ownership resolution across buildings and storehouse chains.
/// Tracks the cumulative `served` bitmap over `0..served_prefix` so in-order traversals resolve
/// every building at most once (`O(N)`) with zero repeated predecessor scans or cached clones.
pub struct ReadonlyMemo {
    entries: Vec<Option<(Vec<u64>, bool)>>,
    served: Vec<bool>,
    served_prefix: usize,
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) resolutions: usize,
}

impl ReadonlyMemo {
    /// An empty memo for a place with so many buildings and pops.
    #[must_use]
    pub fn new(building_count: usize, pop_count: usize) -> Self {
        Self {
            entries: vec![None; building_count],
            served: vec![false; pop_count],
            served_prefix: 0,
            #[cfg(any(test, feature = "test-fixtures"))]
            resolutions: 0,
        }
    }

    pub(crate) fn into_entries(self) -> Vec<(Vec<u64>, bool)> {
        self.entries
            .into_iter()
            .map(|entry| entry.expect("all buildings resolved"))
            .collect()
    }

    /// The shares of every building.
    ///
    /// # Panics
    /// For a memo that has not been filled.
    #[must_use]
    pub fn into_shares(self) -> Vec<Vec<u64>> {
        self.entries
            .into_iter()
            .map(|entry| entry.expect("all buildings resolved").0)
            .collect()
    }
}

/// Resolves every building's read-only shares under `OwnershipRead::Existing` in place order,
/// sharing one `ReadonlyMemo` so storehouse chains stay `O(N)` with zero extra vector clones.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn owner_shares_readonly_all(place: &PlaceState) -> Result<Vec<(Vec<u64>, bool)>, DataError> {
    let mut memo = ReadonlyMemo::new(place.buildings.len(), place.pops.len());
    owner_shares_readonly_all_into(place, OwnershipRead::Existing, &mut memo)?;
    Ok(memo.into_entries())
}

/// Resolves every building's read-only shares in place order into `memo`.
///
/// # Errors
/// Returns an error for a memo of another place or impossible owners.
pub fn owner_shares_readonly_all_into(
    place: &PlaceState,
    mode: OwnershipRead,
    memo: &mut ReadonlyMemo,
) -> Result<(), DataError> {
    if memo.entries.len() != place.buildings.len() || memo.served.len() != place.pops.len() {
        return Err(missing_data(
            "ownership".to_owned(),
            "building index out of range",
        ));
    }
    for index in 0..place.buildings.len() {
        ensure_readonly_cached(&place.pops, &place.buildings, index, mode, memo)?;
    }
    Ok(())
}

/// Memoized read-only equivalent of `resolve_owner_shares` sharing resolved entries and
/// cumulative storehouse coverage across one immutable `PlaceState`.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn resolved_owner_shares_cached<'a>(
    place: &PlaceState,
    building_index: usize,
    memo: &'a mut ReadonlyMemo,
) -> Result<&'a [u64], DataError> {
    if building_index >= place.buildings.len()
        || memo.entries.len() != place.buildings.len()
        || memo.served.len() != place.pops.len()
    {
        return Err(missing_data(
            "ownership".to_owned(),
            "building index out of range",
        ));
    }
    ensure_readonly_cached(
        &place.pops,
        &place.buildings,
        building_index,
        OwnershipRead::Contract,
        memo,
    )?;
    Ok(&memo.entries[building_index]
        .as_ref()
        .expect("populated above")
        .0)
}

/// Memoized read-only equivalent of `owner_shares_readonly` (`OwnershipRead::Existing`)
/// sharing resolved entries and cumulative storehouse coverage lazily per building index.
///
/// # Errors
/// Returns an error for an unknown building, or a `memo` of another place.
///
/// # Panics
/// It does not in practice: the entry is made just before it is read.
pub fn owner_shares_readonly_cached<'a>(
    place: &PlaceState,
    building_index: usize,
    memo: &'a mut ReadonlyMemo,
) -> Result<&'a [u64], DataError> {
    if building_index >= place.buildings.len()
        || memo.entries.len() != place.buildings.len()
        || memo.served.len() != place.pops.len()
    {
        return Err(missing_data(
            "ownership".to_owned(),
            "building index out of range",
        ));
    }
    ensure_readonly_cached(
        &place.pops,
        &place.buildings,
        building_index,
        OwnershipRead::Existing,
        memo,
    )?;
    Ok(&memo.entries[building_index]
        .as_ref()
        .expect("populated above")
        .0)
}

/// Which households own a building, by [`owner_shares_readonly`]: those with a share above 0. A step that takes workers out of a
/// building reads this before it does, because shares follow who works there (CK-700).
///
/// # Errors
/// Returns an error if the owners cannot be worked out.
pub fn building_owners(
    pops: &[PopState],
    buildings: &[BuildingState],
    building_index: usize,
) -> Result<Vec<bool>, DataError> {
    owner_shares_readonly_for(pops, buildings, building_index, OwnershipRead::Existing)
        .map(|(shares, _)| shares.into_iter().map(|share| share > 0).collect())
}

/// Raw opening shares for a contract asset snapshot. Includes the saved ruin
/// owners and never feeds estate-adjusted weights into later storehouse reads.
pub(crate) fn contract_owner_shares(
    place: &PlaceState,
    building_index: usize,
) -> Result<Vec<u64>, DataError> {
    checked_readonly_shares(place, building_index, OwnershipRead::Contract)
        .map(|(shares, _)| shares)
}

/// Whose shares a reader wants.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OwnershipRead {
    /// The owners of a building as it stands.
    Existing,
    /// The owners for a contract, with the saved ones of a ruin.
    Contract,
}

fn checked_readonly_shares(
    place: &PlaceState,
    building_index: usize,
    mode: OwnershipRead,
) -> Result<(Vec<u64>, bool), DataError> {
    let (shares, abandoned) =
        owner_shares_readonly_for(&place.pops, &place.buildings, building_index, mode)?;
    for (index, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
        let _ = u32::try_from(index)
            .map_err(|_| missing_data("ownership".into(), "pop index overflow"))?;
    }
    Ok((shares, abandoned))
}

fn retained_paused_owners_readonly(
    building: &BuildingState,
    people: &[u64],
    staffed: bool,
) -> Result<Option<Vec<u64>>, DataError> {
    if staffed || building.paused_owners.is_empty() {
        return Ok(None);
    }
    let weights = (0..people.len())
        .map(|index| {
            if people[index] == 0 {
                0
            } else {
                u32::try_from(index)
                    .ok()
                    .and_then(|slot| building.paused_owners.get(&slot).copied())
                    .unwrap_or(0)
            }
        })
        .collect::<Vec<_>>();
    if weights.iter().any(|weight| *weight > 0) {
        let retained = largest_remainder(1000, &weights)
            .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
        return Ok(Some(retained));
    }
    Ok(None)
}

fn owner_shares_readonly_for(
    pops: &[PopState],
    buildings: &[BuildingState],
    building_index: usize,
    mode: OwnershipRead,
) -> Result<(Vec<u64>, bool), DataError> {
    owner_shares_readonly_with_memo(pops, buildings, building_index, mode, None)
}

fn ensure_readonly_cached(
    pops: &[PopState],
    buildings: &[BuildingState],
    building_index: usize,
    mode: OwnershipRead,
    memo: &mut ReadonlyMemo,
) -> Result<(), DataError> {
    if memo.entries[building_index].is_some() {
        return Ok(());
    }
    #[cfg(any(test, feature = "test-fixtures"))]
    {
        memo.resolutions += 1;
    }
    let result =
        owner_shares_readonly_with_memo(pops, buildings, building_index, mode, Some(memo))?;
    for (index, _) in result.0.iter().enumerate().filter(|(_, share)| **share > 0) {
        let _ = u32::try_from(index)
            .map_err(|_| missing_data("ownership".into(), "pop index overflow"))?;
    }
    memo.entries[building_index] = Some(result);
    Ok(())
}

fn storehouse_served_weights(
    pops: &[PopState],
    buildings: &[BuildingState],
    building_index: usize,
    mode: OwnershipRead,
    people: &[u64],
    memo: Option<&mut ReadonlyMemo>,
) -> Result<Vec<u64>, DataError> {
    let mut local_memo;
    let memo = if let Some(shared) = memo {
        shared
    } else {
        local_memo = ReadonlyMemo::new(buildings.len(), people.len());
        &mut local_memo
    };
    let out_of_order;
    let served: &[bool] = if memo.served_prefix <= building_index {
        while memo.served_prefix < building_index {
            let prior = memo.served_prefix;
            ensure_readonly_cached(pops, buildings, prior, mode, memo)?;
            let prior_shares = &memo.entries[prior].as_ref().expect("populated above").0;
            for (owned, &share) in memo.served.iter_mut().zip(prior_shares) {
                *owned |= share > 0;
            }
            memo.served_prefix = prior + 1;
        }
        &memo.served
    } else {
        let mut subset = vec![false; people.len()];
        for prior in 0..building_index {
            let prior_shares = &memo.entries[prior]
                .as_ref()
                .expect("covered by served_prefix")
                .0;
            for (owned, &share) in subset.iter_mut().zip(prior_shares) {
                *owned |= share > 0;
            }
        }
        out_of_order = subset;
        &out_of_order
    };
    Ok(people
        .iter()
        .zip(served)
        .map(|(count, &owns)| if owns { *count } else { 0 })
        .collect())
}

fn owner_shares_readonly_with_memo(
    pops: &[PopState],
    buildings: &[BuildingState],
    building_index: usize,
    mode: OwnershipRead,
    memo: Option<&mut ReadonlyMemo>,
) -> Result<(Vec<u64>, bool), DataError> {
    let Some(building) = buildings.get(building_index) else {
        return Err(missing_data(
            "ownership".to_owned(),
            "building index out of range",
        ));
    };
    let people = pops
        .iter()
        .map(|pop| {
            pop.workers
                .checked_add(pop.dependents)
                .ok_or_else(|| missing_data("ownership".to_owned(), "population overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let heir = building
        .heir
        .and_then(|slot| usize::try_from(slot).ok())
        .filter(|slot| people.get(*slot).copied().unwrap_or(0) > 0);
    let mut shares = vec![0; people.len()];
    if building.abandoned {
        return Ok((shares, true));
    }
    if mode == OwnershipRead::Contract && building.condition.ruins_only {
        return Ok((
            normalized_ruin_owners(building, &people)?.unwrap_or(shares),
            false,
        ));
    }
    let staffed = building.employment.iter().any(|entry| entry.workers > 0);
    if let Some(raw_slot) = building.opening_owner
        && let Ok(slot) = usize::try_from(raw_slot)
        && !staffed
        && people.get(slot).copied().unwrap_or(0) > 0
    {
        shares[slot] = 1000;
        return Ok((shares, false));
    }
    if let Some(retained) = retained_paused_owners_readonly(building, &people, staffed)? {
        return Ok((retained, false));
    }
    if let Some(slot) = heir {
        shares[slot] = 1000;
        return Ok((shares, false));
    }
    let weights = if let Some(storage) = &building.storage {
        storage_owner_weights(storage, pops, &people)?
    } else if let Some(owner_type) = &building.owner_type {
        owner_type_weights(owner_type, pops, &people)?
    } else if building.kind == "storehouse" {
        storehouse_served_weights(pops, buildings, building_index, mode, &people, memo)?
    } else {
        let employment = &building.employment;
        if employment.len() != people.len() {
            return Err(missing_data(
                "ownership".to_owned(),
                "employment dimensions do not match",
            ));
        }
        people
            .iter()
            .enumerate()
            .map(|(index, count)| match building.kind.as_str() {
                "demesne" if pops[index].kind == "noble" => *count,
                "monastery" | "nunnery" if pops[index].kind == "clergy" => *count,
                kind if is_farm_like(kind) && *count > 0 => employment[index].workers,
                _ => 0,
            })
            .collect()
    };
    if weights.iter().any(|weight| *weight > 0) {
        let result = largest_remainder(1000, &weights)
            .map_err(|problem| missing_data("ownership".to_owned(), problem))?;
        return Ok((result, false));
    }
    let employment = &building.employment;
    if employment.len() != people.len() {
        return Err(missing_data(
            "ownership".to_owned(),
            "employment dimensions do not match",
        ));
    }
    let fallback_heir = employment
        .iter()
        .enumerate()
        .filter(|(index, entry)| people[*index] > 0 && entry.workers > 0)
        .max_by(|(a, left), (b, right)| left.workers.cmp(&right.workers).then_with(|| b.cmp(a)))
        .map(|(index, _)| index);
    if let Some(index) = fallback_heir {
        let _ = u32::try_from(index)
            .map_err(|_| missing_data("ownership".to_owned(), "pop index overflow"))?;
        shares[index] = 1000;
        Ok((shares, false))
    } else {
        Ok((shares, true))
    }
}

/// Return `Some(index)` when `weights` has exactly one positive entry, allowing zero-allocation
/// single-owner share assignment without sorting remainders.
#[must_use]
#[inline]
pub fn single_owner_index(weights: &[u64]) -> Option<usize> {
    let mut sole = None;
    for (index, &weight) in weights.iter().enumerate() {
        if weight > 0 {
            if sole.is_some() {
                return None;
            }
            sole = Some(index);
        }
    }
    sole
}

/// `largest_remainder` for a total as wide as u128: each share is the total times its weight over the weights' sum, rounded down, and
/// the units left over go one each to the largest remainders, the earlier pop on a tie. The product is never formed whole: the total
/// is divided by the sum first, so any total and any weights that fit are shared exactly.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn wide_shares(total: u128, weights: &[u64]) -> Result<Vec<u128>, &'static str> {
    if let Some(sole) = single_owner_index(weights) {
        let mut shares = vec![0; weights.len()];
        shares[sole] = total;
        return Ok(shares);
    }
    let sum = weights.iter().try_fold(0_u128, |sum, weight| {
        sum.checked_add(u128::from(*weight))
            .ok_or("weight sum overflow")
    })?;
    if sum == 0 {
        return Ok(vec![0; weights.len()]);
    }
    let (whole, rest) = (total / sum, total % sum);
    let mut shares = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut assigned = 0_u128;
    for (index, weight) in weights.iter().enumerate() {
        let weight = u128::from(*weight);
        let part = rest.checked_mul(weight).ok_or("share product overflow")?;
        let share = whole * weight + part / sum;
        assigned += share;
        shares.push(share);
        remainders.push((part % sum, index));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let left = usize::try_from(total - assigned).map_err(|_| "remainder too large")?;
    for (_, index) in remainders.into_iter().take(left) {
        shares[index] += 1;
    }
    Ok(shares)
}
