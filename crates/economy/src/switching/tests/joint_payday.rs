//! Joint daily and monthly transition parity.

use super::*;

#[path = "demography_transactions.rs"]
mod demography_transactions;

fn ck480_fixture() -> (Rules, EconomyState, LandCounts) {
    let (mut rules, mut state, land) = hungry_march();
    let farm = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for method in &farm.methods {
        for job in &method.jobs {
            if !rules
                .causes
                .work_risk
                .iter()
                .any(|r| r.method == method.id && r.job == job.id)
            {
                rules.causes.work_risk.push(crate::deaths::WorkRisk {
                    method: method.id.clone(),
                    job: job.id.clone(),
                    death_ppm_year: [0; 2],
                    injury_ppm_year: [0; 2],
                });
            }
        }
    }
    let mut template = state.places[0].clone();
    template.month_opening_prices_milli = vec![1; rules.goods.len()];
    template.prices_milli = vec![1; rules.goods.len()];
    template.price_drift_carries = vec![0; rules.goods.len()];
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for method in &definition.methods {
        for job in &method.jobs {
            template.buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    for pop in &mut template.pops {
        pop.employment.truncate(template.buildings.len());
    }
    crate::tests::prepare_test_people(&mut template);
    for pop in &mut template.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    let mut places = Vec::new();
    for index in 0..8_u64 {
        let mut place = template.clone();
        place.id = format!("fixture-{index}");
        for (slot, pop) in place.pops.iter_mut().enumerate() {
            pop.id = index * 100 + slot as u64 + 1;
        }
        let cells = place
            .pops
            .iter()
            .map(|pop| pop.cells.clone())
            .collect::<Vec<_>>();
        let diseases = crate::disease::seed_place(
            &rules.diseases.disease,
            &cells,
            &mut ck_sim::Stream::new(0, "disease.place", ck_sim::GameTime::from_hours(0)),
            false,
        )
        .unwrap();
        for (pop, disease) in place.pops.iter_mut().zip(diseases) {
            pop.disease_state = disease;
        }
        places.push(place);
    }
    let building = &mut places[0].buildings[0];
    let source = &building.level_records[0];
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: vec![crate::PlannedSource {
            number: source.number,
            method: source.method,
            ground: source.ground.clone(),
        }],
        target: 2,
        grounds: vec![Some("forest".into())],
        feeders: Vec::new(),
        downsize: None,
    });
    state.places = places;
    (rules, state, land)
}

fn ck480_two_days(
    rules: &Rules,
    initial: &EconomyState,
    land: &LandCounts,
) -> (Vec<(u64, u64)>, bool) {
    let mut state = initial.clone();
    let shelter: BTreeMap<_, _> = state.places.iter().map(|p| (p.id.clone(), 0)).collect();
    let neighbours: BTreeMap<_, Vec<crate::NearbyPlace>> = state
        .places
        .iter()
        .map(|p| (p.id.clone(), Vec::new()))
        .collect();
    let lands: BTreeMap<_, _> = state
        .places
        .iter()
        .map(|p| (p.id.clone(), land.clone()))
        .collect();
    let empty = BTreeMap::new();
    let date = Date {
        year: YEAR,
        month: 11,
        day: 1,
        hour: 12,
    };
    let mut dates = Vec::new();
    let mut first_moved = false;
    let hash = |text: &str| {
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    for day in 1..=2 {
        let date = Date { day, ..date };
        let named: BTreeMap<_, _> = state
            .places
            .iter()
            .map(|p| {
                (
                    p.id.clone(),
                    vec![crate::population::Population::default(); p.pops.len()],
                )
            })
            .collect();
        let ledger = crate::run_joint_daily_economy(
            rules,
            &mut state,
            date,
            &crate::JointDailyInputs {
                named: &named,
                quality: &empty,
                shelter: &shelter,
                recruitment: &neighbours,
                disease_neighbours: &neighbours,
                disease_sea_neighbours: &neighbours,
                land: &lands,
                trade: &neighbours,
                degree_hours: &shelter,
                seed: 0,
                latitudes: &BTreeMap::new(),
                marriage_law: false,
                grazing: crate::grazing::GrazingAccess::all_open(),
            },
        )
        .unwrap();
        first_moved |= state.places[0].buildings[0]
            .level_records
            .iter()
            .any(|r| r.last_switch == Some((YEAR, 11)));
        dates.push((hash(&format!("{state:?}")), hash(&format!("{ledger:?}"))));
        let noon = ck_sim::GameTime::from_date(date).unwrap().hours();
        for hour in 0..24 {
            let when = ck_sim::GameTime::from_hours(noon + hour);
            let date = when.date().unwrap();
            if date.hour == 18 {
                crate::run_supper(rules, &mut state, date, &BTreeMap::new()).unwrap();
            }
            crate::run_trade_hour(rules, &mut state, date).unwrap();
            let named: BTreeMap<_, _> = state
                .places
                .iter()
                .map(|p| {
                    (
                        p.id.clone(),
                        vec![crate::population::Population::default(); p.pops.len()],
                    )
                })
                .collect();
            let temperature: BTreeMap<_, _> =
                state.places.iter().map(|p| (p.id.clone(), 140)).collect();
            crate::place_hour::apply(
                rules,
                &mut state,
                &crate::place_hour::Inputs {
                    quality: &BTreeMap::new(),
                    named: &named,
                    temperature: &temperature,
                    seed: 0,
                    when,
                },
            )
            .unwrap();
        }
    }
    (dates, first_moved)
}

#[test]
fn ck480_eight_place_payday_reference() {
    let (rules, initial, land) = ck480_fixture();
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let (dates, first_moved) = pool.install(|| ck480_two_days(&rules, &initial, &land));
        assert!(first_moved, "the pre-staged switch is applied on payday");
        // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
        // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
        // CK-886 adds `herd_starved` and `held_starved` to the ledgers. Nothing else moves.
        // CK-882 adds `taken_apart` to the ledgers, here nothing. Nothing else moves.
        assert_eq!(
            dates,
            vec![
                // CK-499 draws tools before production: the unstocked forest
                // produces half as much hardwood and supplies less heat.
                // CK-518 r27 §4.2 adds two goods to saved state and ledgers.
                // CK-538: the food system in whole numbers on one body a pop.
                // CK-640 adds `current_made` to each building's state; the ledgers are unchanged.
                // CK-680 adds `digging` to each building and `dug_ground` to each place; the ledgers are unchanged.
                // B18 adds `pantry_left` to each place of the pending supper; the ledgers are unchanged.
                // CK-724 adds a good, tallow, to every list kept by good.
                // CK-802 adds two more, bone and sheepskins.
                // CK-812 adds three, flax, woollen cloth and leather.
                // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
                // CK-792 adds `keeping` to each place of the pending supper; the ledgers are unchanged.
                // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
                // CK-778 adds `local_tools` to each building's state. Nothing else moves.
                // CK-820 adds a good, soap.
                // CK-877 adds three, oatmeal, barley flour and husks.
                // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
                // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
                (3_469_876_866_820_908_946, 10_183_420_444_431_839_295),
                // Noon-market price step on days 2..31 moves day-2 state prices while keeping day-1 and all ledgers identical.
                (6_900_155_960_320_264_097, 17_284_206_654_099_564_186),
            ]
        );
    }
}
