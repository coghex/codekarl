//! Fixtures shared across forecasts, sizing and worker placement tests.

use super::*;

/// Whether the saved levels of one method still fit once the sources are gone.
#[expect(
    clippy::too_many_arguments,
    reason = "The check needs the exact saved claims, the place and the sources."
)]
pub(super) fn saved_grounds_fit(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    def: &BuildingType,
    sources: &[&LevelRecord],
    target: &Method,
    grounds: &[Option<String>],
    ore_claims: &[crate::ore_claims::SavedOreClaim],
) -> Result<bool, DataError> {
    let method = def.methods.iter().position(|method| method.id == target.id);
    let saved = crate::PlannedLevels {
        method: u32::try_from(method.unwrap()).unwrap(),
        grounds: grounds.to_vec(),
        ore_claims: ore_claims.to_vec(),
    };
    saved_groups(rules, place, land, def, sources, &[&saved], (768, 5))
        .map(|groups| groups.is_some())
}

pub(super) fn capacity_review_fixture() -> (Rules, PlaceState, LandCounts, Vec<u64>) {
    let (mut rules, mut place) = fixture(100, "oats");
    for good in &mut rules.goods {
        good.hunger_centi = 0;
        good.niceties_centi = 0;
        good.luxuries_centi = 0;
    }
    for pop_type in &mut rules.pop_types {
        pop_type.fuel_need_milli_day = 0;
    }
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods.truncate(2);
    let job = crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 5,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    };
    def.methods[0].jobs = vec![job];
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 0)]);
    def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
    def.methods[0].grows = false;
    def.methods[1] = def.methods[0].clone();
    def.methods[1].id = "processor".into();
    def.methods[1].resource = "none".into();
    def.methods[1].size_units = 1;
    def.methods[1].jobs[0].places = 1;
    def.methods[1].annual_output.insert("oats".into(), 10);
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default()];
    }
    place.pops[0].workers = 5;
    let entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers: 5,
        jobs: BTreeMap::from([("maker".into(), 5)]),
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = entry.clone();
    let building = &mut place.buildings[0];
    building.levels = 1;
    building.units = 5;
    building.method_levels = vec![1, 0];
    building.level_records.truncate(1);
    building.level_records[0].unpaid_work = BTreeMap::from([("oats".into(), Big::default())]);
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.employment[0] = entry;
    building.production_carries.truncate(2);
    building.method_suitability.truncate(2);
    building.herds.fill(0);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
        fertile_cells: 20,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 20)]),
        sea: 0,
        ..Default::default()
    };
    let prices = vec![1; rules.goods.len()];
    (rules, place, land, prices)
}
