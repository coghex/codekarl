//! Tools from the ground in play: the June clip, work without iron and walls that are mended without it (CK-778).

use super::*;
use ck_sim::Date;

/// A farm with crops that yield nothing in June, and shearers with work enough for the flock's whole fleece.
fn sheep_farm(iron: u64) -> (Rules, crate::EconomyState) {
    let (mut rules, mut state) = live_day_fixture();
    (rules.body.factor_min_pm, rules.body.factor_max_pm) = (1000, 1000);
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| {
        let mut methods = definition.methods.iter();
        methods.position(|method| method.id == id).unwrap()
    };
    let sheep = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "sheep")
        .unwrap();
    let place = &mut state.places[0];
    // They have food, so nobody butchers the flock in need.
    for id in ["oats", "barley", "white_fish", "honey"] {
        place.pops[0].stock[crate::fixtures::good(&rules, id)] = 100_000;
    }
    place.pops[0].culture = "connachta".into();
    let farm = &mut place.buildings[0];
    let processor = definition.methods.len() - 1;
    farm.method_levels[processor] = 0;
    for id in ["sheep_herding", "shearing"] {
        farm.method_levels[method(id)] = 1;
    }
    crate::tests::sync_levels(&rules, farm);
    for heads in [
        &mut farm.herds,
        &mut farm.herd_birth_carries,
        &mut farm.herd_death_carries,
        &mut farm.herd_grazing_sums,
    ] {
        *heads = vec![0; rules.herd_species.len()];
    }
    let products = rules.herd_species.iter();
    farm.herd_product_carries = vec![0; products.map(|item| item.products.len()).sum()];
    farm.herds[sheep] = 100;
    farm.herd_grazing_sums[sheep] = 1000;
    farm.recipe_state.fleece.insert("sheep".into(), 1_200_000);
    farm.stock[crate::fixtures::good(&rules, "iron_tools")] = iron;
    for id in ["stone", "hardwood", "brushwood"] {
        farm.stock[crate::fixtures::good(&rules, id)] = 0;
    }
    crate::tests::prepare_test_people(place);
    (rules, state)
}

/// June's days after the first, and the payday that ends it. Gives the wool and the iron that was opened.
fn june(iron: u64, land: &crate::LandCounts) -> (u64, u64) {
    let (rules, mut state) = sheep_farm(iron);
    let good = |id| crate::fixtures::good(&rules, id);
    let (mut wool, mut opened) = (0, 0);
    for (month, day) in (2..=30).map(|day| (6, day)).chain([(7, 1)]) {
        let date = Date {
            year: 768,
            month,
            day,
            hour: 12,
        };
        let ledger = crate::fixtures::run_day_on(&rules, &mut state, date, land).unwrap();
        wool += ledger.produced[good("wool")];
        let raw = ledger.places[0].daily.as_ref().unwrap();
        let raw = raw
            .segments
            .iter()
            .find(|part| part.phase == crate::daily_ledger::Phase::Raw)
            .unwrap();
        for id in ["stone", "hardwood", "brushwood"] {
            assert_eq!(raw.left["inputs opened"][good(id)], 0);
        }
        if month == 6 {
            opened += raw.left["inputs opened"][good("iron_tools")];
        }
    }
    (wool, opened)
}

#[test]
fn a_farm_with_iron_gets_its_whole_clip_though_june_yields_nothing_else() {
    let good = crate::fixtures::stony_wood();
    let bare = crate::LandCounts::default();
    let (full, opened) = june(5, &bare);
    assert!(full > 0 && opened > 0);
    assert_eq!(june(5, &good), (full, opened));
    // Without iron the ground's tools leave three quarters of the clip, and none leave half.
    let (some, _) = june(0, &good);
    let (least, _) = june(0, &bare);
    assert!((some * 4).abs_diff(full * 3) <= 4, "{some} of {full}");
    assert!((least * 2).abs_diff(full) <= 2, "{least} of {full}");
}
