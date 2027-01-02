//! The season's wood for the fires of the salt pans, as it lies in their buildings' stores (CK-836).
//!
//! These loads are part of what a store holds: they take its room and age with the rest. Beyond that nobody counts on them. The salt
//! boilers of the building burn them, and an owner of it who has nothing else left opens what today's fire still lacks.

use super::{DataError, PlaceState, Rules, add, error, salt_containers::WOOD};

/// Loads of wood by building. The year before the start counts them, and nothing of it is saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Firewood {
    wood: Option<usize>,
    loads: Vec<u64>,
}

impl Firewood {
    pub(super) fn new(rules: &Rules, buildings: usize) -> Self {
        Self {
            wood: rules.goods.iter().position(|good| good.id == WOOD),
            loads: vec![0; buildings],
        }
    }

    /// The loads that lie in a building, with the good they are of. None where there are none.
    pub(super) fn lying(&self, building: usize) -> Option<(usize, u64)> {
        let loads = self.loads.get(building).copied().filter(|&n| n > 0)?;
        Some((self.wood?, loads))
    }

    /// How many units of a building's `good` they are.
    pub(super) fn of(&self, building: usize, good: usize) -> u64 {
        self.lying(building)
            .map_or(0, |(wood, loads)| if wood == good { loads } else { 0 })
    }

    pub(super) fn put(&mut self, building: usize, units: u64) -> Result<(), DataError> {
        let loads = self.loads.get_mut(building);
        add(loads.ok_or_else(|| error("unknown building"))?, units)
    }

    /// What came today lies there now.
    pub(super) fn put_all(&mut self, come: &Self) -> Result<(), DataError> {
        (0..come.loads.len())
            .filter_map(|building| Some((building, come.lying(building)?.1)))
            .try_for_each(|(building, units)| self.put(building, units))
    }

    /// Loads that are about to leave the building's store.
    pub(super) fn take(&mut self, building: usize, units: u64) -> Result<(), DataError> {
        if units == 0 {
            return Ok(());
        }
        let loads = self.loads.get_mut(building);
        let loads = loads.ok_or_else(|| error("unknown building"))?;
        *loads = loads
            .checked_sub(units)
            .ok_or_else(|| error("more firewood opened than lies there"))?;
        Ok(())
    }

    /// Some of the store has spoiled: at most this much of `good` can still be firewood.
    pub(super) fn clip(&mut self, building: usize, good: usize, most: u64) {
        if self.wood == Some(good)
            && let Some(loads) = self.loads.get_mut(building)
        {
            *loads = (*loads).min(most);
        }
    }

    /// The season is over: what is left is wood like any other in the store.
    pub(super) fn release(&mut self, building: usize) {
        if let Some(loads) = self.loads.get_mut(building) {
            *loads = 0;
        }
    }

    pub(super) fn release_all(&mut self, buildings: impl Iterator<Item = usize>) {
        buildings.for_each(|building| self.release(building));
    }

    /// Reckon something of the place as if this wood were not in its stores.
    pub(super) fn without<T>(
        &self,
        place: &mut PlaceState,
        reckon: impl FnOnce(&PlaceState) -> Result<T, DataError>,
    ) -> Result<T, DataError> {
        let lying = (0..self.loads.len())
            .filter_map(|building| Some((building, self.lying(building)?)))
            .collect::<Vec<_>>();
        let short = |&(building, (wood, loads)): &(usize, (usize, u64))| {
            place.buildings[building].stock[wood] < loads
        };
        if lying.iter().any(short) {
            return Err(error("more firewood than the store holds"));
        }
        for &(building, (wood, loads)) in &lying {
            place.buildings[building].stock[wood] -= loads;
        }
        let reckoned = reckon(place);
        for (building, (wood, loads)) in lying {
            place.buildings[building].stock[wood] += loads;
        }
        reckoned
    }
}
