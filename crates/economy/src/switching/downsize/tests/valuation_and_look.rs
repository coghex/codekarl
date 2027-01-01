//! Tests for normal-year earnings, staffing, heat/gear, and scheduled look downsizes.

use super::*;

#[test]
fn wages_are_charged_by_paid_share_and_decide_the_sign() {
    let (rules, place, farm) = farm(0, false, 5);
    let building = &place.buildings[farm];
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let want = ample(&rules);
    let prices = prices(&rules);
    let figure = |owners: &[u64]| {
        let frame = Frame {
            rules: &rules,
            place: &place,
            prices: &prices,
            want: &want,
            month: 1,
            quality: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            owners,
            salting: None,
        };
        earnings(&frame, building, &building.herds).unwrap().figures[0]
            .earnings
            .clone()
    };
    // Hired labour is paid in full; the owners' own labour is not paid at all.
    let hired = figure(&[0, 0]);
    let own = figure(&[1000, 1000]);
    let places = def.methods[building.level_records[0].method as usize]
        .jobs
        .iter()
        .filter(|job| job.id == "peasant_labour")
        .map(|job| i64::from(job.places))
        .sum::<i64>();
    assert!(places > 0);
    assert_eq!(own - hired, BigInt::from(places * 1000 * 12));
}

#[test]
fn herd_increase_is_shared_by_grazing_room_and_the_poorer_ground_earns_less() {
    let (mut rules, mut place, farm) = farm(0, false, 5);
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "sheep")
        .unwrap();
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("sheep".into(), 1000);
    rules
        .grazing
        .entry("mountain".into())
        .or_default()
        .insert("sheep".into(), 500);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let sheep = def
        .methods
        .iter()
        .position(|item| item.id == "sheep_herding")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[sheep] = 2;
    building.units = 2;
    crate::tests::sync_levels(&rules, building);
    building.level_records[0].ground = Some("pasture".into());
    building.level_records[1].ground = Some("mountain".into());
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[species] = 60;
    let want = ample(&rules);
    let prices = prices(&rules);
    let frame = Frame {
        rules: &rules,
        place: &place,
        prices: &prices,
        want: &want,
        month: 1,
        quality: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        owners: &[1000, 1000],
        salting: None,
    };
    let building = &place.buildings[farm];
    let earned = earnings(&frame, building, &building.herds).unwrap();
    let (pasture, mountain) = (&earned.figures[0], &earned.figures[1]);
    // Two thirds and one third of the same flock, at the same running costs.
    assert!(pasture.earnings > mountain.earnings);
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    // With one unit to go the poorer ground is saved first.
    let mut small = building.clone();
    small.units = 2;
    assert_eq!(
        removal_order(def, &small, &earned.figures).first(),
        Some(&1)
    );
}

#[test]
fn an_internal_transfer_is_rounded_once_and_conserved() {
    // Two equal makers of one unit spent inside the building at 1,001: the 1,001 splits 501 and 500 on each side.
    let weights = [
        (0, R::from_integer(1.into())),
        (1, R::from_integer(1.into())),
    ];
    let parts = largest_remainder(&BigInt::from(1001), &weights, &[0, 1]);
    assert_eq!(parts, [(0, BigInt::from(501)), (1, BigInt::from(500))]);
    assert_eq!(
        parts
            .iter()
            .fold(BigInt::from(0), |sum, (_, part)| sum + part),
        BigInt::from(1001)
    );
    // Unequal weights keep the whole total, ties to the lower position.
    let parts = largest_remainder(
        &BigInt::from(10),
        &[
            (2, R::from_integer(1.into())),
            (5, R::from_integer(2.into())),
        ],
        &[0, 1, 2, 3, 4, 5],
    );
    assert_eq!(parts, [(2, BigInt::from(3)), (5, BigInt::from(7))]);
}

#[test]
fn a_developing_level_earns_its_developing_yield() {
    let mut rules = crate::fixtures::shipped();
    rules
        .seasons
        .insert("probe".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    // The harvest month is the ninth: from January a new level (0 paydays) has made 8 of 12 payday weights by then.
    assert_eq!(
        development(&rules, "probe", 0, 1),
        R::new(2.into(), 3.into())
    );
    assert_eq!(
        development(&rules, "probe", 13, 1),
        R::from_integer(1.into())
    );
    assert_eq!(
        development(&rules, "unknown", 0, 1),
        R::from_integer(1.into())
    );
    // The same crop level earns less the fewer paydays it has completed.
    let (rules, mut place, farm) = farm(0, false, 5);
    let want = ample(&rules);
    let prices = prices(&rules);
    let owners = [1000, 1000];
    let mature = {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    place.buildings[farm].level_records[0].paydays = 0;
    let young = {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    assert!(young < mature);
}

#[test]
fn tools_follow_the_places_staffed_not_the_places_offered() {
    let (rules, mut place, farm) = farm(0, false, 5);
    let want = ample(&rules);
    let prices = prices(&rules);
    let owners = [1000, 1000];
    let figure = |place: &PlaceState| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, place, &prices, &want, &quality, &owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    // Two places filled of ten offered.
    let two = figure(&place);
    for entry in &mut place.buildings[farm].employment {
        entry.jobs.clear();
    }
    let none = figure(&place);
    let (_, per_unit, _) = class_price(&rules, &prices, "tools", &BTreeMap::new())
        .unwrap()
        .unwrap();
    // Each staffed place needs 100 milli of tools a year, at the cheapest member's price per class unit.
    let expected = round_half_away(&(R::from_integer(2.into()) * ratio(100, 1000) * per_unit));
    assert_eq!(none - two, expected);
}

#[test]
fn a_cheese_level_takes_the_milk_of_its_own_farm_and_buys_its_salt() {
    let (mut rules, mut place, farm) = farm(0, false, 3);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    let cattle = method("cattle_herding");
    let milking = method("milking");
    let cheese = method("cheese_making");
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[cattle] = 1;
    building.method_levels[milking] = 1;
    building.method_levels[cheese] = 1;
    crate::tests::sync_levels(&rules, building);
    building.level_records[0].ground = Some("pasture".into());
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[species] = 25;
    let want = ample(&rules);
    let owners = [1000, 1000];
    let base = prices(&rules);
    let salt = |factor: u64| {
        let mut prices = base.clone();
        for (index, good) in rules.goods.iter().enumerate() {
            if good.category_supplied("salt", 1) > 0 {
                prices[index] *= factor;
            }
        }
        prices
    };
    let figures = |prices: &[u64]| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, prices, &want, &quality, &owners);
        let building = &place.buildings[farm];
        earnings(&frame, building, &building.herds).unwrap().figures
    };
    let cheap = figures(&salt(1));
    let dear = figures(&salt(5));
    let at = |figures: &[RecordFigure], record: u32| {
        figures
            .iter()
            .find(|item| item.number == record)
            .unwrap()
            .earnings
            .clone()
    };
    // Record 2 is the cheese level: dearer salt costs it, and nothing else on the farm.
    assert!(at(&dear, 2) < at(&cheap, 2));
    assert_eq!(at(&dear, 1), at(&cheap, 1));
    assert_eq!(at(&dear, 0), at(&cheap, 0));
}

#[test]
fn two_changes_together_would_pay_but_no_single_one_does_so_the_building_is_downsized() {
    // The review's herd (CK-541 r299): 2 herding levels, 3 unused units, 50 cows, upkeep 50,000 a year, a net increase of 400
    // per mille, a head at 100, milk 720 a cow a year and a carcass 900, with no running costs and ample wants.
    let (mut rules, mut place, farm) = farm(0, false, 5);
    crate::fixtures::without_byproducts(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 480;
    rules.herd_species[cattle].deaths_pm_year = 80;
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    for method in rules
        .buildings
        .iter_mut()
        .flat_map(|building| &mut building.methods)
    {
        method.gear_annual_milli.clear();
    }
    let mut prices = vec![0_u64; rules.goods.len()];
    for (id, price) in [("cattle", 100), ("cow_milk", 6), ("beef", 4), ("hides", 20)] {
        prices[rules.goods.iter().position(|good| good.id == id).unwrap()] = price;
    }
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    let (herding, milking, butchering) = (
        method("cattle_herding"),
        method("milking"),
        method("butchering"),
    );
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[herding] = 2;
    crate::tests::sync_levels(&rules, building);
    for record in &mut building.level_records {
        record.ground = Some("pasture".into());
    }
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 50;
    building.units = 5;
    // Herders enough that the soft maximum is the room, not the crew.
    for entry in &mut building.employment {
        entry.jobs.insert("peasant_labour".into(), 50);
    }
    let want = ample(&rules);
    let owners = [1000, 1000];
    let sum = |state: &BuildingState| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
        earnings(&frame, state, &state.herds)
            .unwrap()
            .figures
            .iter()
            .fold(BigInt::from(0), |sum, item| sum + &item.earnings)
    };
    let with = |milk: u32, butcher: u32| {
        let mut state = place.buildings[farm].clone();
        let template = state.level_records[0].clone();
        for (index, count) in [(milking, milk), (butchering, butcher)] {
            for _ in 0..count {
                let mut record = template.clone();
                record.number = u32::try_from(state.level_records.len()).unwrap();
                record.method = u32::try_from(index).unwrap();
                record.ground = None;
                state.level_records.push(record);
            }
            state.method_levels[index] += count;
        }
        state.levels = u32::try_from(state.level_records.len()).unwrap();
        state
    };
    let upkeep = BigInt::from(50_000);
    let standing = sum(&place.buildings[farm]);
    assert_eq!(standing, BigInt::from(2_000));
    assert_eq!(sum(&with(2, 0)), BigInt::from(38_000));
    assert_eq!(sum(&with(0, 1)), BigInt::from(18_000));
    // Both together would earn +4,000 over the upkeep, but they are two changes and no single candidate is.
    assert_eq!(sum(&with(2, 1)) - &upkeep, BigInt::from(4_000));
    let best = sum(&with(2, 0)) - &upkeep;
    assert_eq!(best, BigInt::from(-12_000));
    assert!(plans_downsize(&(standing - &upkeep), Some(&best)));
}

#[test]
fn fuels_share_one_heat_balance_instead_of_each_claiming_the_demand() {
    let rules = crate::fixtures::shipped();
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let (peat, brushwood) = (index("peat"), index("brushwood"));
    let mut want = ample(&rules);
    want.heat = Fraction::ratio(7, 10);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[peat] = 6_000;
    prices[brushwood] = 2_000;
    let mut quantities = vec![Fraction::integer(0); rules.goods.len()];
    quantities[peat] = Fraction::integer(1);
    quantities[brushwood] = Fraction::integer(1);
    let shared = crate::switching::value_by_good(&rules, &quantities, &want, &prices);
    let total = shared
        .iter()
        .fold(Fraction::integer(0), |sum, item| sum.add(item));
    // One unit of peat fills the 0.7 of heat; the brushwood then has none left to serve.
    assert_eq!(total, Fraction::integer(6_000));
    assert_eq!(
        total,
        crate::switching::value(&rules, &quantities, &want, &prices)
    );
    assert_eq!(shared[brushwood], Fraction::integer(0));
}

#[test]
fn crew_gear_follows_the_staffed_share_of_the_crew() {
    // A sea-fishing level offers six places; with three staffed it accrues half its gear and 300 milli of worker tools.
    let (mut rules, mut place, farm) = farm(0, false, 2);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let sea = def
        .methods
        .iter()
        .position(|item| item.id == "sea_fishing")
        .unwrap();
    let method = def.methods[sea].clone();
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[sea] = 1;
    crate::tests::sync_levels(&rules, building);
    let all = method
        .jobs
        .iter()
        .map(|job| u64::from(job.places))
        .sum::<u64>();
    assert_eq!(all, 6);
    // The fish itself is worth nothing here, so only the running costs differ with the crew.
    let mut prices = prices(&rules);
    for good in method.annual_output.keys() {
        prices[rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .unwrap()] = 0;
    }
    rules.fertility_reference_pm = 1000;
    let want = ample(&rules);
    let owners = [1000, 1000];
    let at = |staffed: u64, place: &mut PlaceState| {
        for entry in &mut place.buildings[farm].employment {
            entry.jobs.clear();
        }
        place.buildings[farm].employment[0]
            .jobs
            .insert("peasant_labour".into(), staffed);
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, place, &prices, &want, &quality, &owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    let none = at(0, &mut place);
    let half = at(3, &mut place);
    let class = |name: &str| {
        class_price(&rules, &prices, name, &BTreeMap::new())
            .unwrap()
            .unwrap()
            .1
    };
    // Gear tools 3,000 and cordage 20,000 a year at full crew, plus 100 of worker tools a staffed place.
    let tools = (R::from_integer(3000.into()) * ratio(3, 6) + R::from_integer(300.into()))
        / R::from_integer(1000.into());
    let cordage = R::from_integer(20_000.into()) * ratio(3, 6) / R::from_integer(1000.into());
    let expected = round_half_away(&(tools * class("tools") + cordage * class("cordage")));
    assert_eq!(none - half, expected);
}

#[test]
fn each_method_spends_only_its_own_work() {
    // Butter and cheese share the job, but each method's levels pool that method's 365 days a place, so both are made.
    let (mut rules, mut place, farm) = farm(0, false, 2);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    let (butter, cheese) = (method("butter_making"), method("cheese_making"));
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[butter] = 1;
    building.method_levels[cheese] = 1;
    crate::tests::sync_levels(&rules, building);
    let want = ample(&rules);
    let owners = [1000, 1000];
    let base = prices(&rules);
    let scaled = |names: &[&str], factor: u64| {
        let mut prices = base.clone();
        for name in names {
            let at = rules
                .goods
                .iter()
                .position(|good| good.id == *name)
                .unwrap();
            prices[at] *= factor;
        }
        prices
    };
    let figures = |prices: &[u64]| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, prices, &want, &quality, &owners);
        let building = &place.buildings[farm];
        earnings(&frame, building, &building.herds).unwrap().figures
    };
    let low = figures(&scaled(&["cow_cheese", "sheep_cheese"], 1));
    let high = figures(&scaled(&["cow_cheese", "sheep_cheese"], 5));
    // The cheese level (record 1) is paid for cheese it really makes: dearer cheese raises its figure, not butter's.
    assert!(high[1].earnings > low[1].earnings);
    assert_eq!(high[0].earnings, low[0].earnings);
    let low = figures(&scaled(&["butter"], 1));
    let high = figures(&scaled(&["butter"], 5));
    assert!(high[0].earnings > low[0].earnings);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness builds the herd farm, its land and the price search together."
)]
fn the_scheduled_look_downsizes_the_cattle_farm_that_only_two_changes_together_would_save() {
    // The review's herd through the look itself: the candidates it builds are judged, none pays, so the farm plans a downsize
    // that takes the unused units and then both herding levels, although milking and a butcher together would pay.
    let (mut rules, mut place, farm) = farm(0, false, 5);
    crate::fixtures::without_byproducts(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 480;
    rules.herd_species[cattle].deaths_pm_year = 80;
    rules.fertility_reference_pm = 1000;
    // The farm's kind offers herding, milking and butchering and nothing else, so the look weighs only those.
    rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods
        .retain(|item| ["cattle_herding", "milking", "butchering"].contains(&item.id.as_str()));
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    for method in rules
        .buildings
        .iter_mut()
        .flat_map(|building| &mut building.methods)
    {
        method.gear_annual_milli.clear();
    }
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = |id: &str| def.methods.iter().position(|item| item.id == id).unwrap();
    let (herding, milking, butchering) = (
        method("cattle_herding"),
        method("milking"),
        method("butchering"),
    );
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[herding] = 2;
    crate::tests::sync_levels(&rules, building);
    for record in &mut building.level_records {
        record.ground = Some("pasture".into());
    }
    building.herds = vec![0; rules.herd_species.len()];
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_product_carries = vec![0; rules.goods.len()];
    building.herds[cattle] = 50;
    building.units = 5;
    for entry in &mut building.employment {
        entry.jobs.insert("peasant_labour".into(), 50);
    }
    let land = crate::LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..Default::default()
    };
    let base = prices(&rules);
    let named = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let mut found = None;
    for k in 1..=2_000_u64 {
        let mut prices = base.clone();
        for (id, price) in [
            ("cattle", 100),
            ("cow_milk", 6),
            ("beef", 4),
            ("hides", 20),
            ("tallow", 1),
            // Bone is worth nothing here, so that a beast is worth what the others make it.
            ("bone", 0),
        ] {
            prices[named(id)] = price * k;
        }
        place.month_opening_prices_milli.clone_from(&prices);
        let mut context = crate::switching::PlaceLookContext::new(
            &rules,
            &place,
            &land,
            &BTreeMap::new(),
            12,
            Some(768),
            &prices,
            None,
        )
        .unwrap();
        context.base.goods = vec![Fraction::integer(10_u128.pow(15)); rules.goods.len()];
        let standing = Standing::new(
            &rules,
            &place,
            &context.base,
            farm,
            12,
            &context.quality,
            &prices,
        )
        .unwrap();
        if !standing.loses() {
            continue;
        }
        context.collect_after = true;
        let look = crate::switching::look_in_year_with_context(
            &rules,
            &place,
            &land,
            farm,
            12,
            Some(768),
            &prices,
            &BTreeMap::new(),
            0,
            Some(&context),
        )
        .unwrap();
        let plan = standing
            .plan(&rules, &place, farm, &context.quality, &prices, &look.after)
            .unwrap();
        // The state the two changes would leave, valued on the same snapshot.
        let mut together = place.buildings[farm].clone();
        let template = together.level_records[0].clone();
        for (index, count) in [(milking, 2_u32), (butchering, 1)] {
            for _ in 0..count {
                let mut record = template.clone();
                record.number = u32::try_from(together.level_records.len()).unwrap();
                record.method = u32::try_from(index).unwrap();
                record.ground = None;
                together.level_records.push(record);
            }
            together.method_levels[index] += count;
        }
        together.levels = u32::try_from(together.level_records.len()).unwrap();
        let frame = Frame {
            rules: &rules,
            place: &place,
            prices: &prices,
            want: &standing.want,
            month: 12,
            quality: &context.quality,
            owners: &standing.owners,
            salting: None,
        };
        let both = earnings(&frame, &together, &together.herds).unwrap().total;
        if both.is_pos() && plan.is_some() {
            found = Some((plan, look.moves.len()));
            break;
        }
    }
    let (plan, candidates) = found.expect("a price exists where only the two together pay");
    assert!(
        candidates > 0,
        "the look built candidates for the downsize to be judged against"
    );
    let plan = plan.expect("no single candidate pays, so the farm plans a downsize");
    // The 3 unused units, then both herding levels, equal per unit, highest-numbered first.
    assert_eq!(plan.downsize, Some(vec![1, 0]));
}

#[test]
fn straw_follows_the_grain_of_a_developing_level() {
    // Only straw has a price: a new level (0 paydays) makes the grain's share of a mature year, and its straw the same share.
    let (rules, mut place, farm) = farm(0, false, 5);
    let straw = rules
        .goods
        .iter()
        .position(|good| good.id == "straw")
        .unwrap();
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[straw] = 1_000_000;
    let want = ample(&rules);
    let owners = [1000, 1000];
    let figure = |place: &PlaceState| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, place, &prices, &want, &quality, &owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    let mature = figure(&place);
    assert!(
        mature.is_pos(),
        "the shipped farm makes straw from its grain"
    );
    place.buildings[farm].level_records[0].paydays = 0;
    let young = figure(&place);
    let grain = development(&rules, "grain", 0, 1);
    let expected = round_half_away(&(R::from_integer(mature) * grain));
    let gap = if young > expected {
        young - expected
    } else {
        expected - young
    };
    assert!(gap <= BigInt::from(1));
}

#[test]
fn a_huge_committed_offer_neither_wraps_nor_panics() {
    let (rules, mut place, farm) = farm(0, false, 5);
    let offer = 1_u64 << 63;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), offer);
    let want = ample(&rules);
    let prices = prices(&rules);
    let figure = |owners: &[u64]| {
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, &prices, &want, &quality, owners);
        earnings(&frame, &place.buildings[farm], &[])
            .unwrap()
            .figures[0]
            .earnings
            .clone()
    };
    let own = figure(&[1000, 1000]);
    let hired = figure(&[0, 0]);
    let def = crate::staffed_production::definition(&rules, &place.buildings[farm]).unwrap();
    let places = def.methods[place.buildings[farm].level_records[0].method as usize]
        .jobs
        .iter()
        .filter(|job| job.id == "peasant_labour")
        .map(|job| BigInt::from(job.places))
        .fold(BigInt::from(0), |sum, item| sum + item);
    assert_eq!(own - hired, places * BigInt::from(offer) * BigInt::from(12));
}

/// The year's figure of the boiler at `building`.
fn boilers_figure(rules: &Rules, building: &BuildingState, earned: &Earnings) -> RecordFigure {
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let boiler = |method: u32| kind.unwrap().methods[method as usize].id == "bone_boiling";
    let mut records = building.level_records.iter();
    let number = records.find(|record| boiler(record.method)).unwrap().number;
    let mut figures = earned.figures.iter();
    let figure = figures.find(|figure| figure.number == number).unwrap();
    RecordFigure {
        number: figure.number,
        size: figure.size,
        earnings: figure.earnings.clone(),
        made: figure.made.clone(),
        used: figure.used.clone(),
    }
}

#[test]
fn ck809_the_years_figure_of_a_boiler_burns_and_pays_for_todays_spare_fuel() {
    let (rules, place, farm) = cow_farm(&["bone_boiling"], 1);
    let good = |id: &str| crate::fixtures::good(&rules, id);
    let (mut want, prices, owners) = (ample(&rules), prices(&rules), [1000, 1000]);
    // Tallow is a fuel, so its buyers are those who want heat.
    want.heat = Fraction::integer(10_u128.pow(15));
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
    // The boiler's year with these thousandths spare, or without an answer.
    let year = |spare: &[(&str, u64)]| {
        let mut building = place.buildings[farm].clone();
        building.stock.fill(0);
        let held = |&(id, left): &(&str, u64)| {
            let key = u32::try_from(good(id)).unwrap();
            let spare = crate::fuel::after_homes::Spare {
                left,
                ..Default::default()
            };
            (key, spare)
        };
        let spare = (!spare.is_empty()).then(|| spare.iter().map(held).collect());
        building.recipe_state.spare_fuel = spare;
        let earned = earnings(&frame, &building, &building.herds).unwrap();
        boilers_figure(&rules, &building, &earned)
    };
    let of =
        |flow: &BTreeMap<usize, R>, id: &str| flow.get(&good(id)).cloned().unwrap_or_else(zero);
    let none = year(&[]);
    assert_eq!(of(&none.made, "tallow"), zero());
    for loads in [1_u64, 2] {
        let some = year(&[("hardwood", loads * 1000)]);
        let batches = ratio(loads * 1000, 272);
        assert_eq!(of(&some.made, "tallow"), batches);
        assert_eq!(of(&some.used, "hardwood"), ratio(loads, 1));
        assert_eq!(of(&some.used, "bone"), &batches * ratio(20, 1));
        // Not its own tallow, though that is a fuel too.
        assert_eq!(of(&some.used, "tallow"), zero());
        // What it earns beyond standing still: its tallow less its bone and the wood it burns.
        let price = |id: &str| R::from_integer(prices[good(id)].into());
        let gain = &batches * price("tallow")
            - &batches * ratio(20, 1) * price("bone")
            - ratio(loads, 1) * price("hardwood");
        let gap = R::from_integer(&some.earnings - &none.earnings) - gain;
        assert!(gap <= ratio(3, 1) && gap >= zero() - ratio(3, 1), "{gap}");
    }
    // The cheapest by heat goes first, and the other gives the rest.
    let both = year(&[("hardwood", 1000), ("peat", 1000)]);
    assert_eq!(of(&both.used, "peat"), ratio(1, 1));
    assert_eq!(of(&both.used, "hardwood"), ratio(1, 1));
    assert_eq!(of(&both.made, "tallow"), ratio(1700, 272));
}

#[test]
fn ck809_the_years_figure_leaves_the_boiler_no_fuel_that_other_work_uses() {
    let good = 3;
    let (_, mut place, farm) = cow_farm(&[], 1);
    let building = &mut place.buildings[farm];
    let held = crate::fuel::after_homes::Spare {
        claimed: 500,
        left: 2000,
        ..Default::default()
    };
    building.recipe_state.spare_fuel = Some(BTreeMap::from([(3, held)]));
    let left = |used: u64, made: u64| {
        let flow = |amount| [BTreeMap::from([(good, ratio(amount, 1000))])];
        let mut spare = spare_units(building);
        less_other_use(building, &flow(made), &flow(used), &mut spare);
        spare[&good].clone()
    };
    assert_eq!(left(500, 0), ratio(2, 1));
    assert_eq!(left(900, 0), ratio(1600, 1000));
    // What the building makes in the year serves its other work first, and never the boiler.
    assert_eq!(left(900, 700), ratio(2, 1));
    assert_eq!(left(0, 700), ratio(2, 1));
    assert_eq!(left(9000, 0), zero());
}

fn assert_zero_tallow_demand_debit_and_credit(prices: &[u64], want: &Wanted, owners: &[u64]) {
    let p = cow_farm(&["bone_boiling"], 1);
    let good = |id: &str| crate::fixtures::good(&p.0, id);
    let (hardwood, soap, tallow, bone) =
        (good("hardwood"), good("soap"), good("tallow"), good("bone"));
    let mut zb = p.1.buildings[p.2].clone();
    zb.stock.fill(0);
    zb.recipe_state.spare_fuel = Some(BTreeMap::from([(
        u32::try_from(hardwood).unwrap(),
        crate::fuel::after_homes::Spare {
            claimed: 0,
            left: 1000,
            ..Default::default()
        },
    )]));
    zb.recipe_state.spare_tallow = Some(crate::fuel::SpareTallow {
        good: u32::try_from(tallow).unwrap(),
        claimed: 0,
        reserve: 0,
        left: 1000,
        opened: 0,
    });
    let mut no_tallow_want = ample(&p.0);
    no_tallow_want.goods[tallow] = Fraction::integer(0);
    no_tallow_want.heat = Fraction::integer(0);
    let quality = crate::FarmlandQuality::uniform(p.0.fertility_reference_pm);
    let zf = framed(&p.0, &p.1, prices, &no_tallow_want, &quality, owners);
    let mut nb = zb.clone();
    nb.recipe_state.spare_fuel = None;
    nb.recipe_state.spare_tallow = None;
    let ne = earnings(&zf, &nb, &nb.herds).unwrap();
    let nfig = boilers_figure(&p.0, &nb, &ne);
    let ze = earnings(&zf, &zb, &zb.herds).unwrap();
    let zfig = boilers_figure(&p.0, &zb, &ze);
    assert_eq!(
        zfig.made.get(&soap).cloned().unwrap_or_else(zero),
        ratio(1, 1)
    );
    assert_eq!(
        zfig.used.get(&tallow).cloned().unwrap_or_else(zero),
        ratio(1, 1)
    );
    let made_tallow = zfig.made.get(&tallow).cloned().unwrap_or_else(zero);
    assert!(made_tallow > ratio(1, 1));
    let expected_zero_demand = BigInt::from(prices[soap])
        - BigInt::from(prices[tallow])
        - BigInt::from(prices[hardwood])
        - round_half_away(&(zfig.used[&bone].clone() * BigInt::from(prices[bone])));
    assert_eq!(&zfig.earnings - &nfig.earnings, expected_zero_demand);
    assert_eq!(&ze.total - &ne.total, expected_zero_demand);

    let wf = framed(&p.0, &p.1, prices, want, &quality, owners);
    let wfig = boilers_figure(&p.0, &zb, &earnings(&wf, &zb, &zb.herds).unwrap());
    assert_eq!(
        &wfig.earnings - &zfig.earnings,
        round_half_away(&(made_tallow * BigInt::from(prices[tallow])))
    );
}

#[test]
fn ck820_the_years_figure_values_both_boiling_recipes_after_other_work() {
    let (rules, place, farm) = cow_farm(&["fish_curing", "bone_boiling"], 1);
    let good = |id: &str| crate::fixtures::good(&rules, id);
    let (mut want, mut prices, owners) = (ample(&rules), prices(&rules), [1000, 1000]);
    want.heat = Fraction::integer(10_u128.pow(15));
    // Prices so fish_curing picks hardwood first (2 * 5000 = 10000 milli > claimed 500) or compare cleanly:
    let hardwood = good("hardwood");
    let soap = good("soap");
    let tallow = good("tallow");
    prices[soap] = 40_000;
    prices[tallow] = 30_000;
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let mut building = place.buildings[farm].clone();
    building.stock.fill(0);
    // Other work uses hardwood beyond claimed, so bone_boiling MUST run after less_other_use!
    let hw_key = u32::try_from(hardwood).unwrap();
    building.recipe_state.spare_fuel = Some(BTreeMap::from([(
        hw_key,
        crate::fuel::after_homes::Spare {
            claimed: 0,
            left: 20_000,
            ..Default::default()
        },
    )]));
    building.recipe_state.spare_tallow = Some(crate::fuel::SpareTallow {
        good: u32::try_from(tallow).unwrap(),
        claimed: 0,
        reserve: 0,
        left: 50_000,
        opened: 0,
    });
    let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
    let earned = earnings(&frame, &building, &building.herds).unwrap();
    let boiler = boilers_figure(&rules, &building, &earned);
    // With fish_curing consuming hardwood from the shared 20_000 milli, boiler settles soap (50 lb -> 1,350 hw, 5 work-days)
    // and fills remaining work-days with bone -> tallow.
    assert_eq!(
        boiler.made.get(&soap).cloned().unwrap_or_else(zero),
        ratio(50, 1)
    );
    assert!(
        boiler
            .made
            .get(&tallow)
            .cloned()
            .unwrap_or_else(zero)
            .is_pos()
    );
    // Without fish_curing's excess hardwood burn, verify standalone boiler earns strictly more/equal tallow:
    let alone_place = {
        let p = cow_farm(&["bone_boiling"], 1);
        let mut b = p.1.buildings[p.2].clone();
        b.recipe_state.spare_fuel = building.recipe_state.spare_fuel.clone();
        b.recipe_state.spare_tallow = building.recipe_state.spare_tallow;
        let f = framed(&p.0, &p.1, &prices, &want, &quality, &owners);
        let e = earnings(&f, &b, &b.herds).unwrap();
        boilers_figure(&p.0, &b, &e)
    };
    assert!(
        boiler.used.get(&hardwood).cloned().unwrap_or_else(zero)
            <= alone_place
                .used
                .get(&hardwood)
                .cloned()
                .unwrap_or_else(zero)
    );
    assert_zero_tallow_demand_debit_and_credit(&prices, &want, &owners);
}
