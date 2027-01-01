//! CK-621: frozen world imports, ordered errors, and daily transaction rollback.

use super::*;
use crate::{
    place_demography, place_disease,
    population::{Population, Sex, Stage},
};

struct Fixture {
    rules: Rules,
    state: EconomyState,
    named: BTreeMap<String, Vec<Population>>,
    crowding: BTreeMap<String, Vec<u64>>,
    shelter: BTreeMap<String, u64>,
    neighbours: BTreeMap<String, Vec<crate::NearbyPlace>>,
    land: BTreeMap<String, LandCounts>,
    date: Date,
}

impl Fixture {
    fn new() -> Self {
        let (mut rules, mut state, mut land) = ck480_fixture();
        state.places.truncate(3);
        land.sea = 1;
        let influenza = rules
            .diseases
            .disease
            .iter_mut()
            .find(|row| row.id == "influenza")
            .unwrap();
        influenza.reintroduction_years = 0;
        influenza.duration_days_milli = 1000;
        influenza.r0_milli = 100_000;
        influenza.fatal_pm = [0; 4];
        let cell = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        for (index, place) in state.places.iter_mut().enumerate() {
            for pop in &mut place.pops {
                let track = pop.disease_state.diseases.get_mut("influenza").unwrap();
                for disease in &mut track.cells {
                    let total = disease.susceptible + disease.infected + disease.immune;
                    *disease = crate::disease::DiseaseCell::new(total, 0, 0);
                }
            }
            if index == 0 {
                let pop = &mut place.pops[0];
                let people = pop.cells.cell_count(Sex::Man, Stage::Adult);
                assert!(people > 20);
                pop.disease_state
                    .diseases
                    .get_mut("influenza")
                    .unwrap()
                    .cells[cell] = crate::disease::DiseaseCell::new(people - 20, 20, 0);
            }
        }
        let named = state
            .places
            .iter()
            .map(|p| (p.id.clone(), vec![Population::default(); p.pops.len()]))
            .collect();
        let crowding = state
            .places
            .iter()
            .map(|p| (p.id.clone(), vec![1000; p.pops.len()]))
            .collect();
        let shelter = state.places.iter().map(|p| (p.id.clone(), 0)).collect();
        let neighbours = state
            .places
            .iter()
            .map(|p| {
                (
                    p.id.clone(),
                    state
                        .places
                        .iter()
                        .filter(|q| q.id != p.id)
                        .map(|q| crate::NearbyPlace {
                            id: q.id.clone(),
                            distance_m: 1000,
                        })
                        .collect(),
                )
            })
            .collect();
        let lands = state
            .places
            .iter()
            .map(|p| (p.id.clone(), land.clone()))
            .collect();
        Self {
            rules,
            state,
            named,
            crowding,
            shelter,
            neighbours,
            land: lands,
            date: Date {
                year: YEAR,
                month: 11,
                day: 2,
                hour: 12,
            },
        }
    }

    fn disease_inputs(&self) -> place_disease::WorldInputs<'_> {
        place_disease::WorldInputs {
            named: &self.named,
            crowding_pm: &self.crowding,
            neighbours: &self.neighbours,
            sea_neighbours: &self.neighbours,
            land: &self.land,
            seed: 42,
            when: ck_sim::GameTime::from_date(self.date).unwrap(),
            month: self.date.month,
        }
    }

    fn demography_inputs(&self) -> place_demography::Inputs<'_> {
        place_demography::Inputs {
            quality: &NO_GROUND,
            named: &self.named,
            shelter: &self.shelter,
            neighbours: &self.neighbours,
            sea_neighbours: &self.neighbours,
            land: &self.land,
            seed: 42,
            when: ck_sim::GameTime::from_date(self.date).unwrap(),
            month: self.date.month,
            marriage_law: false,
        }
    }

    fn daily(
        &self,
        state: &mut EconomyState,
        seas: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    ) -> Result<crate::ProductionLedger, DataError> {
        let empty = BTreeMap::new();
        crate::run_joint_daily_economy(
            &self.rules,
            state,
            self.date,
            &crate::JointDailyInputs {
                named: &self.named,
                quality: &empty,
                shelter: &self.shelter,
                recruitment: &self.neighbours,
                disease_neighbours: &self.neighbours,
                disease_sea_neighbours: seas,
                land: &self.land,
                trade: &self.neighbours,
                degree_hours: &self.shelter,
                seed: 42,
                latitudes: &BTreeMap::new(),
                marriage_law: false,
                grazing: crate::grazing::GrazingAccess::all_open(),
            },
        )
    }
}

/// No place's farmland: the fixtures have no land of their own.
static NO_GROUND: BTreeMap<String, crate::FarmlandQuality> = BTreeMap::new();

fn digest(text: &str) -> u64 {
    // CK-776 lists the feeders of a planned move, of which these have none.
    ck_sim::fnv1a(text.replace(", feeders: []", "").as_bytes())
}

fn both_threads<T: Send>(mut run: impl FnMut() -> T + Send) -> [T; 2] {
    [1, 8].map(|threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(&mut run)
    })
}

#[test]
fn ck621_linked_world_and_daily_plans_match_accepted() {
    let f = Fixture::new();
    let [one, eight] = both_threads(|| {
        let mut disease = f.state.clone();
        let inputs = f.disease_inputs();
        let source = &disease.places[0].id;
        let dest = &disease.places[1].id;
        let pressure_before = place_disease::imports(
            &f.rules,
            &disease,
            dest,
            &f.neighbours[dest],
            &f.neighbours[dest],
            &f.land,
        )
        .unwrap();
        assert!(pressure_before["influenza"] > ExactRatio::ZERO);
        let source_id = source.clone();
        let dest_id = dest.clone();
        let plans = place_disease::apply_world(&f.rules, &mut disease, &inputs).unwrap();
        let pressure_after = place_disease::imports(
            &f.rules,
            &disease,
            &dest_id,
            &f.neighbours[&dest_id],
            &f.neighbours[&dest_id],
            &f.land,
        )
        .unwrap();
        assert_ne!(pressure_before["influenza"], pressure_after["influenza"]);
        assert!(plans[&dest_id].iter().any(|plan| plan.disease == "influenza" && plan.flows.infections > ExactRatio::ZERO));
        assert!(plans[&source_id].iter().any(|plan| plan.disease == "influenza" && plan.flows.recoveries > ExactRatio::ZERO));
        let mut demographic = f.state.clone();
        place_demography::apply(&f.rules, &mut demographic, &f.demography_inputs()).unwrap();
        let mut daily = f.state.clone();
        let ledger = f.daily(&mut daily, &f.neighbours).unwrap();
        assert_ne!(format!("{daily:?}"), format!("{:?}", f.state));
        [
            digest(&format!("{plans:?}")),
            digest(&format!("{disease:?}")),
            digest(&format!("{demographic:?}")),
            digest(&format!("{daily:?}")),
            digest(&format!("{ledger:?}")),
        ]
    });
    assert_eq!(one, eight);
    // Accepted disease plans, disease world, demography world, daily world and ledger.
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(
        one,
        [
            0x8f16_e629_0dee_c867,
            // CK-778 adds `local_tools` to each building's state. Nothing else moves.
            // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
            // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
            0x8cc9_d191_2902_e7cd,
            0x1334_0872_0a93_a8b7,
            // B18 adds `pantry_left` to each place of the pending supper; the ledger is unchanged.
            // CK-792 adds `keeping` there; the ledger is unchanged.
            // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
            // CK-886 adds `herd_starved` and `held_starved` to the ledgers. Nothing else moves.
            // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
            0x61d2_1d40_0463_17a4,
            // CK-882 adds `taken_apart` to the ledger, here nothing. Nothing else moves.
            0x5a19_c09b_578b_0c9d,
        ]
    );
}

#[test]
fn ck621_public_world_rolls_back_after_imports_and_retries() {
    let f = Fixture::new();
    both_threads(|| {
        let mut world = f.state.clone();
        let before = format!("{world:?}");
        let mut crowding = f.crowding.clone();
        crowding.get_mut(&world.places[2].id).unwrap().clear();
        let inputs = place_disease::WorldInputs {
            crowding_pm: &crowding,
            ..f.disease_inputs()
        };
        // Both neighbour maps are valid; the invalid crowding row is only
        // consumed after imports have been frozen for every place.
        for place in &world.places {
            place_disease::imports(
                &f.rules,
                &world,
                &place.id,
                &f.neighbours[&place.id],
                &f.neighbours[&place.id],
                &f.land,
            )
            .unwrap();
        }
        let error = place_disease::apply_world(&f.rules, &mut world, &inputs).unwrap_err();
        assert_eq!(
            error,
            missing_data(
                "disease.snapshot".into(),
                "inconsistent census, disease state, or exposure"
            )
        );
        assert_eq!(format!("{world:?}"), before);
        let mut clean = f.state.clone();
        let expected =
            place_disease::apply_world(&f.rules, &mut clean, &f.disease_inputs()).unwrap();
        let actual = place_disease::apply_world(&f.rules, &mut world, &f.disease_inputs()).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(format!("{world:?}"), format!("{clean:?}"));
    });
}

#[test]
fn ck621_demography_rolls_back_after_ageing_and_preserves_first_error() {
    let f = Fixture::new();
    both_threads(|| {
        let mut world = f.state.clone();
        let before = format!("{world:?}");
        let mut aged = world.places[0].clone();
        let named = &f.named[&aged.id];
        crate::place_ageing::advance(&f.rules, &mut aged, named).unwrap();
        assert_ne!(format!("{aged:?}"), format!("{:?}", world.places[0]));
        let mut shelter = f.shelter.clone();
        shelter.remove(&world.places[2].id);
        let invalid = place_demography::Inputs {
            shelter: &shelter,
            ..f.demography_inputs()
        };
        let missing = missing_data("demography.noon".into(), "missing place inputs");
        let ageing = missing_data(
            "ageing".into(),
            "inconsistent population, condition, or employment roster",
        );
        assert_eq!(
            place_demography::apply(&f.rules, &mut world, &invalid).unwrap_err(),
            missing
        );
        assert_eq!(format!("{world:?}"), before);
        let mut named = f.named.clone();
        named.get_mut(&world.places[0].id).unwrap().clear();
        named.remove(&world.places[2].id);
        let invalid = place_demography::Inputs {
            named: &named,
            ..f.demography_inputs()
        };
        assert_eq!(
            place_demography::apply(&f.rules, &mut world, &invalid).unwrap_err(),
            ageing
        );
        assert_eq!(format!("{world:?}"), before);
        let mut clean = f.state.clone();
        place_demography::apply(&f.rules, &mut clean, &f.demography_inputs()).unwrap();
        place_demography::apply(&f.rules, &mut world, &f.demography_inputs()).unwrap();
        assert_eq!(format!("{world:?}"), format!("{clean:?}"));
    });
}

#[test]
fn ck621_daily_late_disease_error_preserves_world_and_retries() {
    let f = Fixture::new();
    both_threads(|| {
        let mut world = f.state.clone();
        let before = format!("{world:?}");
        let mut seas = f.neighbours.clone();
        seas.remove(&world.places[2].id);
        let error = missing_data(
            "disease.snapshot".into(),
            "inconsistent census, disease state, or exposure",
        );
        let mut demo = f.state.clone();
        let invalid = place_demography::Inputs {
            sea_neighbours: &seas,
            ..f.demography_inputs()
        };
        assert_eq!(
            place_demography::apply(&f.rules, &mut demo, &invalid).unwrap_err(),
            error
        );
        // The disease-only neighbour table is untouched by earlier daily
        // phases. This reaches the nested pass after the daily work.
        assert_eq!(f.daily(&mut world, &seas).unwrap_err(), error);
        assert_eq!(format!("{world:?}"), before);
        let mut clean = f.state.clone();
        let expected = f.daily(&mut clean, &f.neighbours).unwrap();
        let actual = f.daily(&mut world, &f.neighbours).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(format!("{world:?}"), format!("{clean:?}"));
    });
}

#[path = "ck624_daily_tests.rs"]
mod ck624_daily_tests;

#[test]
fn ck873_ageing_out_of_a_job_at_noon_fills_it_from_a_lower_one() {
    // An adult year has so many that one of them ages out in a day.
    const MEN: u64 = 16_425;
    let mut f = Fixture::new();
    let farm = f.rules.buildings.iter_mut().find(|b| b.id == "farm");
    let method = &mut farm.unwrap().methods[0];
    let mut overseer = method.jobs[0].clone();
    overseer.id = "overseer".into();
    overseer.manager = true;
    overseer.places = 1;
    overseer.sex_max = None;
    overseer.sex_target = None;
    overseer.pop_types = vec!["peasant".into()];
    let labour = method.jobs[0].id.clone();
    f.rules.causes.work_risk.push(crate::deaths::WorkRisk {
        method: method.id.clone(),
        job: overseer.id.clone(),
        death_ppm_year: [0; 2],
        injury_ppm_year: [0; 2],
    });
    method.jobs.push(overseer);
    f.state.places.truncate(1);
    let place = &mut f.state.places[0];
    f.neighbours.insert(place.id.clone(), Vec::new());
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = [MEN, 1].get(index).copied().unwrap_or(0);
        pop.dependents = 0;
        pop.employment.fill(crate::Employment::default());
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    place.pops[0].kind = "peasant".into();
    place.pops[1].kind = "peasant".into();
    let building = &mut place.buildings[0];
    building.employment.fill(crate::Employment::default());
    for job in ["overseer", labour.as_str()] {
        building.wage_offers.insert(job.into(), 1_000_000);
    }
    crate::tests::prepare_test_people(place);
    let cells = place.pops.iter().map(|pop| pop.cells.clone());
    let diseases = crate::disease::seed_place(
        &f.rules.diseases.disease,
        &cells.collect::<Vec<_>>(),
        &mut ck_sim::Stream::new(0, "disease.place", ck_sim::GameTime::from_hours(0)),
        false,
    )
    .unwrap();
    for (pop, disease) in place.pops.iter_mut().zip(diseases) {
        pop.disease_state = disease;
    }
    for (pop, job) in [(0, "overseer"), (1, labour.as_str())] {
        let entry = &mut place.buildings[0].employment[pop];
        assert!(entry.add_sex_job(job, Sex::Man, 1));
        place.pops[pop].employment[0] = entry.clone();
    }
    // The turn to leave is the overseer's.
    let jobs = [crate::population::EmploymentJob {
        building: 0,
        job: "overseer".into(),
        count: 1,
    }];
    place.pops[0].employment_allocations[0]
        .take(1, &jobs)
        .unwrap();

    let mut world = f.state.clone();
    place_demography::apply(&f.rules, &mut world, &f.demography_inputs()).unwrap();
    let place = &world.places[0];
    assert_eq!(place.pops[0].cells.men.adults, MEN - 1);
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    let entry = &place.buildings[0].employment[1];
    assert_eq!(
        entry.jobs,
        BTreeMap::from([("overseer".to_owned(), 1)]),
        "the labourer took over at once"
    );
    assert_eq!(place.pops[1].employment[0], *entry);

    let restored = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    for (old, new) in place.pops.iter().zip(&restored.places[0].pops) {
        assert_eq!(old.employment, new.employment);
    }
    assert_eq!(
        restored.places[0].buildings[0].employment,
        place.buildings[0].employment
    );
}
