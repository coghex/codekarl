//! Raw goods primed once for all readers (CK-628).

use crate::fixtures::capacity_review::capacity_review_fixture;
use crate::fixtures::{good_at, level};
use crate::forecast::joint_projection::{
    MonthOutputRows, look_month_output, raw_gross, sparse_output,
};
use crate::forecast::monthly_forecasts::{
    needed_raw_goods, prime_forecast_raw, prime_forecast_raw_cached,
};
use ck_economy::fractions::Fraction;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::internal::missing_data;
use ck_economy::{
    BuildingState, BuildingType, DataError, FarmlandQuality, JobPool, LevelRecord, PlaceState,
    ProductionRatio, Recipe, RecipeIngredient, RecipeInput, Rules, StorehouseAccounts,
    level_job_pools, working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

struct PrimingFixture {
    rules: Rules,
    place: PlaceState,
    pools: Vec<JobPool>,
    staffed: Vec<ExactRatio>,
}

impl PrimingFixture {
    fn new() -> Self {
        let (mut rules, mut place, _, _) = capacity_review_fixture();
        for good in &mut rules.goods {
            match good.id.as_str() {
                "barley" => good.tags.push("ck628-extra".into()),
                "peas_beans" => {
                    good.tags.push("ck628-extra".into());
                    good.supplies.insert("ck628-extra".into(), 0);
                }
                "hardwood" => good.tags.push("ck628-primary".into()),
                _ => {}
            }
        }
        for season in ["grain", "hardwood", "vegetables"] {
            rules.seasons.insert(
                season.into(),
                vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 700, 200, 100],
            );
        }
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        let producer = &mut def.methods[0];
        producer.resource = "none".into();
        producer.annual_output = BTreeMap::from([
            ("oats".into(), 6),
            ("barley".into(), 6),
            ("peas_beans".into(), 12),
            ("hardwood".into(), 6),
            ("vegetables".into(), 6),
        ]);
        producer.byproducts.clear();
        producer.weight_byproducts.clear();
        producer.made_by.clear();
        producer.recipes.clear();
        def.methods[1].recipes = vec![
            recipe(
                RecipeInput::Good("oats".into()),
                RecipeInput::Class("ck628-extra".into()),
            ),
            recipe(
                RecipeInput::Class("ck628-primary".into()),
                RecipeInput::Good("vegetables".into()),
            ),
        ];
        let building = &mut place.buildings[0];
        let mut paused = level(3, 1, None, 13);
        paused.paused = true;
        building.level_records = vec![
            level(0, 0, None, 13),
            level(1, 0, None, 13),
            level(2, 0, None, 2),
            paused,
        ]
        .into();
        building.levels = 4;
        building.units = 3 * def.methods[0].size_units + def.methods[1].size_units;
        building.method_levels = vec![3, 1];
        building.stock.fill(0);
        building.recipe_state.pantry_milli.clear();
        let pools = level_job_pools(def, &working_method_levels(building).unwrap()).unwrap();
        let staffed = pools
            .iter()
            .map(|pool| ExactRatio::from(pool.places))
            .collect();
        Self {
            rules,
            place,
            pools,
            staffed,
        }
    }

    fn def(&self) -> &BuildingType {
        definition(&self.rules, &self.place.buildings[0]).unwrap()
    }

    fn source(&self) -> BuildingState {
        self.place.buildings[0].clone()
    }

    fn dense(
        &self,
        def: &BuildingType,
        source: &mut BuildingState,
        month: u8,
    ) -> Result<(), DataError> {
        prime_forecast_raw(
            &self.rules,
            &self.place,
            def,
            source,
            month,
            &FarmlandQuality::uniform(1000),
            Some((&self.pools, &self.staffed, 1000)),
        )
    }

    fn cached<'a>(
        &self,
        def: &BuildingType,
        records: &'a [LevelRecord],
        source: &mut BuildingState,
        month: u8,
        needed: &[bool],
        rows: &mut MonthOutputRows<'a>,
    ) -> Result<(), DataError> {
        prime_forecast_raw_cached(
            &self.rules,
            &self.place,
            def,
            records,
            source,
            month,
            &FarmlandQuality::uniform(1000),
            &self.pools,
            &self.staffed,
            1000,
            &self.place.prices_milli,
            needed,
            rows,
        )
    }

    fn row(&self, record: &LevelRecord, month: u8, count: u8) -> Vec<Fraction> {
        look_month_output(
            &self.rules,
            &self.place,
            self.def(),
            record,
            &self.pools,
            &self.staffed,
            1000,
            month,
            &FarmlandQuality::uniform(1000),
            count,
        )
        .unwrap()
    }
}

fn recipe(input: RecipeInput, extra: RecipeInput) -> Recipe {
    Recipe {
        input,
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![RecipeIngredient {
            input: extra,
            quantity: ProductionRatio {
                numerator: 1,
                denominator: 1,
            },
        }],
        physical_byproducts: Vec::new(),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
        season: None,
    }
}

#[test]
fn ck628_priming_sums_repeats_before_flooring_and_shares_exact_rows() {
    let f = PrimingFixture::new();
    let original = f.source();
    let needed = needed_raw_goods(&f.rules, f.def(), &original);
    let selected = f
        .rules
        .goods
        .iter()
        .zip(&needed)
        .filter(|(_, needed)| **needed)
        .map(|(good, _)| good.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        selected,
        std::collections::BTreeSet::from(["barley", "hardwood", "oats", "vegetables"])
    );
    let oats = good_at(&f.rules, "oats");
    let peas = good_at(&f.rules, "peas_beans");
    let mature = &original.level_records[0];
    let growing = &original.level_records[2];
    assert_eq!(f.row(mature, 12, 13)[oats], Fraction::ratio(3, 5));
    assert_eq!(f.row(growing, 12, 3)[oats], Fraction::ratio(1, 10));
    assert_ne!(f.row(mature, 12, 13)[peas], Fraction::integer(0));

    let mut dense = original.clone();
    let mut cached = original.clone();
    let mut rows = MonthOutputRows::default();
    f.dense(f.def(), &mut dense, 12).unwrap();
    f.cached(
        f.def(),
        &original.level_records,
        &mut cached,
        12,
        &needed,
        &mut rows,
    )
    .unwrap();
    assert_eq!(cached, dense);
    assert_eq!(cached.stock[oats], 1); // each mature fraction alone floors to zero
    assert_eq!(cached.stock[peas], 0); // zero supply in the needed class
    let prices = &f.place.prices_milli;
    let mature_index = rows
        .get_or_compute(mature, 13, prices, || panic!("mature hit"))
        .unwrap();
    assert_eq!(mature_index, 0);
    assert_eq!(
        rows.row(mature_index).sparse(),
        sparse_output(f.row(mature, 12, 13))
    );
    let grow_index = rows
        .get_or_compute(growing, 3, prices, || panic!("priming hit"))
        .unwrap();
    assert_eq!(grow_index, 1); // the second mature record did not add a new row

    // In the third forecast step the growing level has ramp count 5, but raw
    // priming still reads its stored paydays plus one (3). The distinct row misses.
    let ramped = rows
        .get_or_compute(growing, 5, prices, || Ok(f.row(growing, 12, 5)))
        .unwrap();
    assert_eq!(ramped, 2);
    assert_ne!(rows.row(grow_index).sparse(), rows.row(ramped).sparse());
    assert_eq!(
        rows.row(ramped).sparse(),
        sparse_output(f.row(growing, 12, 5))
    );
    assert_eq!(
        rows.row(ramped).gross(),
        raw_gross(rows.row(ramped).sparse(), prices)
    );

    let mut next_month = MonthOutputRows::default();
    let mut next = original.clone();
    let mut next_dense = original.clone();
    f.cached(
        f.def(),
        &original.level_records,
        &mut next,
        11,
        &needed,
        &mut next_month,
    )
    .unwrap();
    f.dense(f.def(), &mut next_dense, 11).unwrap();
    assert_eq!(next, next_dense);
    let index = next_month
        .get_or_compute(mature, 13, prices, || panic!("new month priming hit"))
        .unwrap();
    assert_eq!(index, 0);
    assert_eq!(
        next_month.row(index).sparse(),
        sparse_output(f.row(mature, 11, 13))
    );
    assert_ne!(
        next_month.row(index).sparse(),
        rows.row(mature_index).sparse()
    );
}

#[test]
fn ck628_raw_priming_preserves_storehouse_accounts_and_partial_receipts() {
    let f = PrimingFixture::new();
    let mut source = f.source();
    let needed = needed_raw_goods(&f.rules, f.def(), &source);
    let oats = good_at(&f.rules, "oats");
    let vegetables = good_at(&f.rules, "vegetables");
    // Attach real account storage to the synthetic producing building. Its
    // producing definition still matches the method records used by supply caps.
    source.method_levels = vec![1, 1, 1];
    source.storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![vec![0; f.rules.goods.len()]],
        communal: vec![0; f.rules.goods.len()],
    });
    let mut dense = source.clone();
    let mut cached = source.clone();
    f.dense(f.def(), &mut dense, 12).unwrap();
    f.cached(
        f.def(),
        &source.level_records,
        &mut cached,
        12,
        &needed,
        &mut MonthOutputRows::default(),
    )
    .unwrap();
    assert_eq!(cached, dense);
    assert_eq!(cached.stock[oats], 1);
    assert_eq!(
        cached.storehouse_accounts.as_ref().unwrap().communal[oats],
        1
    );
    assert!(
        cached.storehouse_accounts.as_ref().unwrap().pops[0]
            .iter()
            .all(|v| *v == 0)
    );
    assert_eq!(cached.stock[vegetables], 1);

    // A later food-group receipt fails if its storage level is unavailable.
    // The earlier grain receipt must be left committed in both paths.
    assert!(oats < vegetables);
    source.method_levels = vec![1];
    let mut dense = source.clone();
    let mut cached = source.clone();
    let dense_error = f.dense(f.def(), &mut dense, 12).unwrap_err();
    let cache_error = f
        .cached(
            f.def(),
            &source.level_records,
            &mut cached,
            12,
            &needed,
            &mut MonthOutputRows::default(),
        )
        .unwrap_err();
    assert_eq!(cache_error, dense_error);
    assert_eq!(
        cache_error,
        missing_data(
            "storehouse.levels".into(),
            "storehouse kind levels are missing"
        )
    );
    assert_eq!(cached, dense);
    assert_eq!(cached.stock[oats], 1);
    assert_eq!(cached.stock[vegetables], 0);
}

#[test]
fn ck628_raw_priming_preserves_no_demand_and_paused_only_demand() {
    let f = PrimingFixture::new();
    let mut source = f.source();
    // All levels paused; the paused recipe still selects its input goods.
    for record in &mut source.level_records {
        record.paused = true;
    }
    let needed = needed_raw_goods(&f.rules, f.def(), &source);
    assert!(needed.iter().any(|needed| *needed));
    let mut dense = source.clone();
    let mut rows = MonthOutputRows::default();
    f.dense(f.def(), &mut dense, 12).unwrap();
    f.cached(
        f.def(),
        &dense.level_records,
        &mut source,
        12,
        &needed,
        &mut rows,
    )
    .unwrap();
    assert_eq!(source, dense);
    assert!(source.stock.iter().all(|v| *v == 0));
    let index = rows
        .get_or_compute(&source.level_records[0], 13, &f.place.prices_milli, || {
            Ok(vec![Fraction::integer(0); f.rules.goods.len()])
        })
        .unwrap();
    assert_eq!(index, 0);

    let mut no_demand = f.def().clone();
    for method in &mut no_demand.methods {
        method.recipes.clear();
    }
    source.level_records[0].paused = false;
    source.level_records[0].method = u32::MAX;
    source.stock.pop();
    let needed = needed_raw_goods(&f.rules, &no_demand, &source);
    assert!(needed.iter().all(|needed| !needed));
    let before = source.clone();
    f.cached(
        &no_demand,
        &before.level_records,
        &mut source,
        12,
        &needed,
        &mut MonthOutputRows::default(),
    )
    .unwrap();
    f.dense(&no_demand, &mut source, 12).unwrap();
    assert_eq!(source, before);
}

#[test]
fn ck628_unrelated_output_error_after_hit_precedes_any_receipt() {
    let f = PrimingFixture::new();
    let mut def = f.def().clone();
    def.methods[1].annual_output = BTreeMap::from([("unknown_ck628_good".into(), 1)]);
    def.methods[1].byproducts.clear();
    def.methods[1].weight_byproducts.clear();
    let mut source = f.source();
    source.level_records[3].paused = false;
    source.stock.pop(); // The first nonzero receipt will also fail.
    let before = source.clone();
    let needed = needed_raw_goods(&f.rules, &def, &source);
    let mut rows = MonthOutputRows::default();
    let mut dense = source.clone();
    let cache_error = f
        .cached(
            &def,
            &before.level_records,
            &mut source,
            12,
            &needed,
            &mut rows,
        )
        .unwrap_err();
    assert_eq!(cache_error, f.dense(&def, &mut dense, 12).unwrap_err());
    assert_eq!(
        cache_error,
        missing_data("look.upkeep".into(), "unknown output")
    );
    assert_eq!(source, before);
    assert_eq!(dense, before);
    assert_eq!(
        rows.get_or_compute(
            &source.level_records[0],
            13,
            &f.place.prices_milli,
            || panic!("earlier hit")
        )
        .unwrap(),
        0
    );

    // Leave demand on the paused recipe but remove its unrelated active output.
    source.level_records[3].paused = true;
    let mut dense = source.clone();
    let error = f
        .cached(
            &def,
            &dense.level_records,
            &mut source,
            12,
            &needed,
            &mut MonthOutputRows::default(),
        )
        .unwrap_err();
    assert_eq!(error, f.dense(&def, &mut dense, 12).unwrap_err());
    assert_eq!(
        error,
        missing_data(
            "building.stock".into(),
            "stock dimensions do not match goods"
        )
    );
    assert_eq!(source, dense);
}
