//! A farm with a mill, or with a closed room in its place (CK-877).

use crate::fixtures::level_farms::{hire_at_farm, mill_farm};
use crate::fixtures::{good, prepare_test_people, shipped};
use crate::forecast::monthly_forecasts::monthly_forecast_values;
use crate::wage_offers::commit_wage_offers;
use ck_economy::internal::storage_capacity::store_capacity_ml;
use ck_economy::{BuildingState, BuildingType, FarmlandQuality, LandCounts, PlaceState, Rules};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

pub const MONTH: u8 = 9;

pub const FARM: &[&str] = &["mixed_farming", "brewing", "beekeeping", "hand_milling"];

/// A farm with a field, a brewer and bees, some grain, and one unit more that a mill takes or a closed room of the same size.
pub struct Farm {
    pub rules: Rules,
    pub place: PlaceState,
}

impl Farm {
    /// With a mill. One of the owners is the miller.
    pub fn with_mill() -> Self {
        Self::with_miller_of(0)
    }

    /// With a mill and a miller of this pop: the owners' or the labourers'.
    pub fn with_miller_of(pop: usize) -> Self {
        let mut farm = Self::of(shipped(), FARM);
        farm.employ(pop, "miller", 1);
        farm
    }

    /// Two farms with these levels: one with the mill among them, and one with a closed room in its place.
    pub fn pair(levels: &[&str]) -> [Self; 2] {
        let mut mill = Self::of(shipped(), levels);
        mill.employ(0, "miller", 1);
        [mill, Self::with_room_in(levels)]
    }

    /// Wool up to the room for so many bushels of barley, and no grain.
    pub fn fill_but(&mut self, bushels: u128) {
        let [wool, oats, barley] = ["wool", "oats", "barley"].map(|id| good(&self.rules, id));
        let building = &self.place.buildings[0];
        let capacity = store_capacity_ml(&self.rules, building).unwrap();
        let volume = |good: usize| u128::from(self.rules.goods[good].volume_ml);
        let units = (capacity - bushels * volume(barley)) / volume(wool);
        let stock = &mut self.place.buildings[0].stock;
        (stock[oats], stock[barley]) = (0, 0);
        stock[wool] = u64::try_from(units).unwrap();
    }

    /// With a closed level in place of the mill, which makes and takes nothing. Its place counts for the store as a mill's does, and
    /// there is one worker fewer, for a real miller cannot do other work.
    pub fn with_closed_room() -> Self {
        Self::with_room_in(FARM)
    }

    pub fn with_room_in(levels: &[&str]) -> Self {
        let mut farm = Self::closed(shipped(), levels);
        farm.place.pops[0].workers -= 1;
        farm.place.pops[0].dependents += 1;
        prepare_test_people(&mut farm.place);
        farm
    }

    pub fn closed(mut rules: Rules, levels: &[&str]) -> Self {
        for kind in &mut rules.buildings {
            for method in &mut kind.methods {
                if method.made_to_order.take().is_some() {
                    method.producer = None;
                    method.recipes.clear();
                }
            }
        }
        let mut farm = Self::of(rules, levels);
        let mill = farm.mill();
        farm.place.buildings[0].level_records[mill].paused = true;
        farm
    }

    /// Give a pop so many workers more in a job.
    pub fn employ(&mut self, pop: usize, job: &str, count: u64) {
        hire_at_farm(&mut self.place, pop, job, count);
    }

    pub fn of(rules: Rules, levels: &[&str]) -> Self {
        let place = mill_farm(&rules, levels);
        Self { rules, place }
    }

    pub fn building(&self) -> &BuildingState {
        &self.place.buildings[0]
    }

    pub fn def(&self) -> &BuildingType {
        self.rules.building_def("farm").unwrap()
    }

    pub fn mill(&self) -> usize {
        let method = index(&self.rules, "hand_milling");
        let mut records = self.building().level_records.iter();
        records
            .position(|record| record.method as usize == method)
            .unwrap()
    }

    pub fn quality(&self) -> FarmlandQuality {
        FarmlandQuality::uniform(self.rules.fertility_reference_pm)
    }

    pub fn land() -> LandCounts {
        LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 40)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 40_000)]),
            fertile_cells: 40,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 40)]),
            ..LandCounts::default()
        }
    }

    pub fn month(&self) -> Vec<ExactRatio> {
        let (def, quality) = (self.def(), self.quality());
        monthly_forecast_values(&self.rules, &self.place, 0, def, MONTH, 30, &quality).unwrap()
    }

    /// The offers of every job after the month's pay is set, without the miller's.
    pub fn offers(&self) -> BTreeMap<String, u64> {
        let mut place = self.place.clone();
        let land = Self::land();
        commit_wage_offers(&self.rules, &mut place, Some(&land), MONTH, &self.quality()).unwrap();
        let mut offers = place.buildings[0].wage_offers.clone();
        offers.remove("miller");
        offers
    }
}

pub fn index(rules: &Rules, id: &str) -> usize {
    let farm = rules.building_def("farm").unwrap();
    farm.methods.iter().position(|item| item.id == id).unwrap()
}
