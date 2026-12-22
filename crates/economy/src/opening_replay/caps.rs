//! Lazy storage caps for one place-year. Stock and employment remain live.

use std::{
    cell::{RefCell, RefMut},
    collections::{BTreeMap, btree_map::Entry},
};

use crate::{
    BuildingForm, BuildingState, DataError, LevelRecord, ReceiptCaps, Rules,
    building_condition::RepairIntent, building_target_cap, daily_capacity,
};
use ck_sim::exact_ratio::ExactRatio;

#[derive(Debug)]
pub(super) struct BuildingCaps {
    kind: String,
    form: BuildingForm,
    units: u32,
    levels: u32,
    method_levels: Vec<u32>,
    level_records: Vec<LevelRecord>,
    condition_value: u32,
    recovery_carry: ExactRatio,
    repair_intent: Option<RepairIntent>,
    pub(super) target: BTreeMap<usize, u64>,
    pub(super) own_make: BTreeMap<usize, u64>,
}

impl BuildingCaps {
    fn new(building: &BuildingState) -> Self {
        Self {
            kind: building.kind.clone(),
            form: building.form,
            units: building.units,
            levels: building.levels,
            method_levels: building.method_levels.clone(),
            level_records: building.level_records.clone(),
            condition_value: building.condition.value,
            recovery_carry: building.condition.recovery_carry.clone(),
            repair_intent: building.condition.repair_intent.clone(),
            target: BTreeMap::new(),
            own_make: BTreeMap::new(),
        }
    }

    fn matches(&self, building: &BuildingState) -> bool {
        self.kind == building.kind
            && self.form == building.form
            && self.units == building.units
            && self.levels == building.levels
            && self.method_levels == building.method_levels
            && self.level_records == building.level_records
            && self.condition_value == building.condition.value
            && self.recovery_carry == building.condition.recovery_carry
            && self.repair_intent == building.condition.repair_intent
    }
}

#[derive(Debug, Default)]
pub(super) struct CapTable {
    pub(super) entries: RefCell<BTreeMap<usize, BuildingCaps>>,
}

impl CapTable {
    pub(super) fn at(&self, index: usize) -> BuildingCapSource<'_> {
        BuildingCapSource { table: self, index }
    }

    fn entry(&self, index: usize, building: &BuildingState) -> RefMut<'_, BuildingCaps> {
        RefMut::map(self.entries.borrow_mut(), |entries| {
            let entry = entries
                .entry(index)
                .or_insert_with(|| BuildingCaps::new(building));
            if !entry.matches(building) {
                *entry = BuildingCaps::new(building);
            }
            entry
        })
    }
}

pub(super) struct BuildingCapSource<'a> {
    table: &'a CapTable,
    index: usize,
}

fn cached(
    values: &mut BTreeMap<usize, u64>,
    good: usize,
    compute: impl FnOnce() -> Result<u64, DataError>,
) -> Result<u64, DataError> {
    match values.entry(good) {
        Entry::Occupied(entry) => Ok(*entry.get()),
        Entry::Vacant(entry) => {
            let value = compute()?;
            entry.insert(value);
            Ok(value)
        }
    }
}

impl ReceiptCaps for BuildingCapSource<'_> {
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        let mut entry = self.table.entry(self.index, building);
        cached(&mut entry.target, good, || {
            building_target_cap(rules, building, good)
        })
    }

    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        let mut entry = self.table.entry(self.index, building);
        cached(&mut entry.own_make, good, || {
            daily_capacity::good_cap(rules, building, good)
        })
    }
}
