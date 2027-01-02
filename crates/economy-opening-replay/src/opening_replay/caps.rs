//! Lazy storage caps for one place-year. Stock and employment remain live.

use std::{
    cell::{RefCell, RefMut},
    collections::{BTreeMap, btree_map::Entry},
    rc::Rc,
};

use crate::{
    BuildingForm, BuildingState, DataError, LevelRecords, ReceiptCaps, Rules,
    building_condition::RepairIntent, building_good_cap_with_caps, daily_capacity,
    daily_recipe::keeping::is_fresh, kept_capacity_ml, receipt_capacity_ml, replayed_target_cap,
    standing_places, supply::reserve::YearlyNeeds,
};
use ck_sim::exact_ratio::ExactRatio;

use super::pans::seen_by;
use crate::building_records::unclaimed;

/// The caps of one building.
#[derive(Debug)]
pub struct BuildingCaps {
    kind: String,
    form: BuildingForm,
    units: u32,
    levels: u32,
    method_levels: Vec<u32>,
    level_records: LevelRecords,
    condition_value: u32,
    recovery_carry: ExactRatio,
    repair_intent: Option<RepairIntent>,
    /// The most it takes in, by good.
    pub target: BTreeMap<usize, u64>,
    /// The most it keeps of its own make, by good.
    pub own_make: BTreeMap<usize, u64>,
    /// The standing places and the capacity for a good that gives heat: without those of a pan (CK-697), and with the room that opened feed
    /// takes, which changes from day to day.
    bare_room: Option<(u128, u128)>,
    /// A craft workshop's needs for the year, which do not depend on what it holds (CK-684).
    needs: Option<Rc<YearlyNeeds>>,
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
            bare_room: None,
            needs: None,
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

/// What each store holds at most of each good, worked out once and kept until the building changes.
#[derive(Debug, Default)]
pub struct CapTable {
    /// The caps worked out so far, by building.
    pub entries: RefCell<BTreeMap<usize, BuildingCaps>>,
}

impl CapTable {
    /// The caps of one building.
    pub fn at(&self, index: usize) -> BuildingCapSource<'_> {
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

/// The caps of one building in the table of its place.
pub struct BuildingCapSource<'a> {
    table: &'a CapTable,
    index: usize,
}

impl BuildingCapSource<'_> {
    /// The needs of a craft workshop for the year of this table.
    pub(super) fn needs(
        &self,
        rules: &Rules,
        building: &BuildingState,
        year: u16,
        prices: &[u64],
    ) -> Result<Rc<YearlyNeeds>, DataError> {
        let mut entry = self.table.entry(self.index, building);
        if let Some(needs) = &entry.needs {
            return Ok(needs.clone());
        }
        let needs = Rc::new(YearlyNeeds::with_a_year_of_ore(
            rules, building, year, prices,
        )?);
        entry.needs = Some(needs.clone());
        Ok(needs)
    }

    /// The standing places and the capacity that a good which gives heat finds here: the people and the room of a pan are not for it
    /// (CK-697).
    fn bare_room(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<(u128, u128), DataError> {
        let mut entry = self.table.entry(self.index, building);
        if let Some(room) = entry.bare_room {
            return Ok(room);
        }
        let bare = seen_by(rules, building, good)?;
        let room = (
            standing_places(rules, &bare)?,
            kept_capacity_ml(rules, &bare)?,
        );
        entry.bare_room = Some(room);
        Ok(room)
    }
}

/// The caps of a building as the replay sees it, reckoned without a table: no recipe has a target for fresh food (CK-775).
struct ReplayedCaps;

impl ReceiptCaps for ReplayedCaps {
    fn target(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        replayed_target_cap(rules, building, good)
    }

    fn own_make(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u64, DataError> {
        if rules.goods.get(good).is_some_and(is_fresh) {
            return building_good_cap_with_caps(rules, building, good, self);
        }
        daily_capacity::good_cap(rules, building, good)
    }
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
            ReplayedCaps.target(rules, &*seen_by(rules, building, good)?, good)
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
            ReplayedCaps.own_make(rules, &*seen_by(rules, building, good)?, good)
        })
    }

    fn places(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u128, DataError> {
        if !unclaimed(&rules.goods[good]) {
            return standing_places(rules, building);
        }
        Ok(self.bare_room(rules, building, good)?.0)
    }

    fn capacity(
        &self,
        rules: &Rules,
        building: &BuildingState,
        good: usize,
    ) -> Result<u128, DataError> {
        // The keepers of a barn or a granary change from day to day, and neither has a pan.
        if !unclaimed(&rules.goods[good]) || building.storage.is_some() {
            return receipt_capacity_ml(rules, building);
        }
        let capacity = self.bare_room(rules, building, good)?.1;
        Ok(capacity.saturating_sub(crate::open_feed_ml(building, rules)?))
    }
}
