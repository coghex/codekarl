//! CK-780: what a herd gives past the shares is kept too.

use super::*;
use crate::start_levels::Food;

const BUTTER: &str = "butter_making";
const CHEESE: &str = "cheese_making";
const SALTING: &str = "meat_salting";
const MILK: &str = "cow_milk";
const EWES: &str = "sheep_milk";

/// The shipped rules where a store has room for much of each of these fresh goods.
fn roomy(goods: &[&str]) -> Rules {
    let mut rules = rules();
    for id in goods {
        let of = good(&rules, id);
        rules.goods[of].pop_limit_milli = 10_000_000;
    }
    rules
}

/// The herds of the building turned to give so much in a year, counted by the month.
fn herd(rules: &Rules, demand: &mut StartDemand, id: &str, gives: &[(&str, u128)]) {
    let building = kind(rules, id);
    let output = gives.iter().map(|(id, units)| (good(rules, id), *units));
    let milking = &building.methods[index(building, "milking")];
    demand.count_herds_by_month();
    demand.provide_herd(rules, milking, &output.collect(), &Vec::new());
}

/// A place with one farm whose herds give this, and these levels.
fn farm(
    rules: &Rules,
    people: &[(&str, u64)],
    short: u128,
    gives: &[(&str, u128)],
    groups: &[&[&str]],
) -> StartDemand {
    let mut demand = place(rules, people, START, short);
    demand.begin_place(rules, std::iter::once(kind(rules, "farm")));
    herd(rules, &mut demand, "farm", gives);
    add(rules, &mut demand, "farm", &[], groups);
    demand
}

/// Leave the place `days` of its food short of the year, beside all that is counted.
fn leave_short(rules: &Rules, demand: &mut StartDemand, days: u128) {
    let target = demand.need[FOOD] - demand.need[FOOD] * days / 365;
    let now = counted(rules, demand);
    let nourishment = demand.nourishment.as_mut().unwrap();
    nourishment.food.kcal = nourishment.food.kcal + target - now;
    demand.settle(rules);
    assert_eq!(counted(rules, demand), target);
}

fn kept(rules: &Rules, demand: &StartDemand, id: &str) -> u128 {
    let kept = made(demand).kept.get(&good(rules, id));
    kept.copied().unwrap_or(0)
}

fn besides(rules: &Rules, demand: &StartDemand, month: usize) -> u128 {
    made(demand).besides[position(rules, demand, "buttermilk")][month]
}

/// Two hundred peasants, whose dairy share is 11,680 units of cow's milk a year.
const TWO_HUNDRED: &[(&str, u64)] = &[("peasant", 200)];
const SHARE: u128 = 11_680;

#[test]
fn the_summers_milk_past_the_shares_is_made_into_cheese() {
    let rules = roomy(&[MILK]);
    let gives: &[(&str, u128)] = &[(MILK, SHARE)];
    let of = |levels: &[&[&str]]| farm(&rules, TWO_HUNDRED, 0, gives, levels);
    let without = of(&[&[SALT]]);
    let one = of(&[&[SALT], &[CHEESE]]);
    // Ten pounds a day from May to September, with a thirty-second of its weight in salt.
    assert!(kept(&rules, &one, "cow_cheese").abs_diff(1530) <= 1);
    assert!(salt_used(&rules, &one).abs_diff(48) <= 1);
    let milk = taken(&rules, &one, MILK);
    assert_eq!(milk[..4], [0; 4]);
    assert!(milk[4].abs_diff(310) <= 1 && milk[8].abs_diff(300) <= 1);
    assert_eq!(milk[9..], [0; 3]);
    let two = of(&[&[SALT], &[CHEESE], &[CHEESE]]);
    let more = kept(&rules, &two, "cow_cheese") - kept(&rules, &one, "cow_cheese");
    assert!(more.abs_diff(1067) <= 6, "{more}");
    // The milk that is left fills the homes' room as before, and the cheese comes to it.
    let cheese = kept(&rules, &one, "cow_cheese") * 1800;
    assert_eq!(counted(&rules, &one), counted(&rules, &without) + cheese);

    // Half the milk is within the shares of every month.
    let half: &[(&str, u128)] = &[(MILK, SHARE / 2)];
    let demand = farm(&rules, TWO_HUNDRED, 0, half, &[&[SALT], &[CHEESE]]);
    assert_eq!(kept(&rules, &demand, "cow_cheese"), 0);
    assert_eq!(made(&demand).buildings[0].idle.len(), 1);
}

#[test]
fn a_dairy_is_placed_with_a_pan_where_the_herd_leaves_milk() {
    let rules = roomy(&[MILK]);
    let quality = FarmlandQuality::uniform(1000);
    let offers = |milk: u128, sea: bool| {
        let mut demand = place(&rules, TWO_HUNDRED, START, 0);
        let mut house = Site1::only(&rules, &quality, "farm", 20, &mut demand);
        herd(&rules, &mut demand, "farm", &[(MILK, milk)]);
        leave_short(&rules, &mut demand, 5);
        if !sea {
            house.land.sea = 0;
        }
        let before = demand.clone();
        let scores = house.scores(&demand);
        assert_eq!(demand, before);
        scores
            .into_iter()
            .filter(|(methods, _)| {
                methods
                    .iter()
                    .any(|id| [BUTTER, CHEESE, SALTING].contains(id))
            })
            .collect::<BTreeMap<_, _>>()
    };
    let whole = offers(SHARE, true);
    // No salt stands, so each is tried with its pan alone. No meat is there to keep.
    let names = whole.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names, [vec![BUTTER, SALT], vec![CHEESE, SALT]]);
    assert!(whole.values().all(|score| *score > 0), "{whole:?}");
    let half = offers(SHARE / 2, true);
    assert!(half.values().all(|score| *score == 0), "{half:?}");
    assert!(offers(SHARE, false).is_empty());
}

#[test]
fn the_milk_is_that_of_its_store() {
    let mut rules = roomy(&[MILK]);
    all_in(&mut rules, AUGUST, &[MILK]);
    let people = [("noble", 20), ("labourer", 10), ("peasant", 400)];
    let mut demand = place(&rules, &people, START, 0);
    let kinds = ["demesne", "farm"];
    demand.begin_place(&rules, kinds.into_iter().map(|id| kind(&rules, id)));
    for (number, (id, milk)) in kinds.into_iter().zip([2000, 1900]).enumerate() {
        demand.turn_to(number);
        herd(&rules, &mut demand, id, &[(MILK, milk)]);
        // A level brings the store its workers and its room.
        add(&rules, &mut demand, id, &[], &[&[SALT], &[CHEESE]]);
    }
    // A quarter of the nobles' food and a fifth of the labourers' is dairy.
    let rests = 2000 * 3000 - 372_000 - 148_800;
    let milk = left(&rules, &demand, MILK, AUGUST);
    assert!((milk[0] * 3).abs_diff(rests) <= 3, "{milk:?}");
    assert_eq!(milk[1], 0);
    assert!(
        made(&demand).buildings[0].kept.len() == 1 && made(&demand).buildings[1].kept.is_empty()
    );

    // Two farms of twenty units a day, and 125 peasants who drink as much at either.
    let mut demand = place(&rules, &[("peasant", 125)], START, 0);
    let farm = kind(&rules, "farm");
    demand.begin_place(&rules, [farm, farm].into_iter());
    for number in 0..2 {
        demand.turn_to(number);
        herd(&rules, &mut demand, "farm", &[(MILK, 20 * 31)]);
        add(&rules, &mut demand, "farm", &[], &[&[SALT], &[CHEESE]]);
    }
    assert_eq!(left(&rules, &demand, MILK, AUGUST), [0, 0]);
    assert!(made(&demand).kept.is_empty());
}

#[test]
fn butter_and_cheese_share_one_store_and_the_buttermilk_comes_after() {
    let mut rules = roomy(&[MILK]);
    all_in(&mut rules, AUGUST, &[MILK]);
    // Seventy units a day, of which two hundred peasants drink thirty-two.
    let gives: &[(&str, u128)] = &[(MILK, 70 * 31)];
    let of = |levels: &[&[&str]], short| farm(&rules, TWO_HUNDRED, short, gives, levels);
    let taken_by = |levels: &[&[&str]]| taken(&rules, &of(levels, 0), MILK)[AUGUST];
    let (butter, cheese) = (
        taken_by(&[&[SALT], &[BUTTER]]),
        taken_by(&[&[SALT], &[CHEESE]]),
    );
    // Twelve and a half pounds of butter a day, and ten of cheese.
    assert!(
        butter.abs_diff(968) <= 1 && cheese == 310,
        "{butter} {cheese}"
    );
    let all: &[&[&str]] = &[&[SALT], &[BUTTER], &[CHEESE]];
    let both = of(all, 0);
    let rests = 38 * 31;
    assert!(taken(&rules, &both, MILK)[AUGUST].abs_diff(rests) <= 1);
    assert_eq!(left(&rules, &both, MILK, AUGUST), [rests * 1000]);
    assert_eq!(kept(&rules, &both, "butter"), 387);
    assert!(kept(&rules, &both, "cow_cheese").abs_diff(209) <= 1);
    assert_eq!(kept(&rules, &both, "buttermilk"), 0);

    // The buttermilk comes after the milk that filled the room, so that only the hungry drink of it.
    let nourishment = both.nourishment.as_ref().unwrap();
    let food = both.food(nourishment);
    assert!(besides(&rules, &both, AUGUST).abs_diff(775) <= 1);
    assert_eq!(
        made(&both)
            .besides
            .iter()
            .flatten()
            .filter(|units| **units > 0)
            .count(),
        1
    );
    let mut none = food.clone().into_owned();
    for months in &mut none.besides {
        months.fill(0);
    }
    let rounding = nourishment.count(&rules, &food).kcal - nourishment.count(&rules, &none).kcal;
    assert!(rounding <= 3000, "{rounding}");
    let need = both.need[FOOD];
    let hungry = |food: &Food| {
        let mut food = food.clone();
        food.kcal -= 200 * 2400 * 100;
        let (eaten, past) = nourishment.eaten_by_the_hungry(&rules, &food, need);
        (eaten, past.kcal)
    };
    assert!(hungry(&food).0 > hungry(&none).0);

    // It is in the building's year once, with the butter and the cheese.
    let mut output = BTreeMap::from([(MILK.to_owned(), 70 * 31), ("buttermilk".to_owned(), 5)]);
    assert!(both.keep_in_output(&rules, 0, &mut output).is_empty());
    assert!(output[MILK].abs_diff(32 * 31) <= 1);
    assert!(output["buttermilk"].abs_diff(780) <= 1);
    assert_eq!(output["butter"], 387);
}

#[test]
fn milk_counts_by_its_worth_and_buttermilk_by_its_units() {
    let mut rules = farms_of_peasants(roomy(&[MILK, EWES]));
    all_in(&mut rules, AUGUST, &[MILK, EWES]);
    let churned = |gives: &[(&str, u128)]| {
        // The labourers do not draw at this farm.
        let demand = farm(&rules, LABOURERS, 0, gives, &[&[SALT], &[BUTTER]]);
        let units = [MILK, EWES].map(|id| taken(&rules, &demand, id)[AUGUST]);
        (
            kept(&rules, &demand, "butter"),
            besides(&rules, &demand, AUGUST),
            units,
        )
    };
    assert_eq!(churned(&[(EWES, 25)]), (17, 20, [0, 25]));
    assert_eq!(churned(&[(MILK, 25)]), (10, 20, [25, 0]));
    // More than the hands can churn: 387.5 pounds take 968.75 of a worth of 2,000 and 1,700.
    let (butter, buttermilk, [cow, sheep]) = churned(&[(MILK, 2000), (EWES, 1000)]);
    assert_eq!(butter, 387);
    assert!(
        cow.abs_diff(523) <= 1 && sheep.abs_diff(261) <= 1,
        "{cow} {sheep}"
    );
    assert!(buttermilk.abs_diff(628) <= 1, "{buttermilk}");
}

#[test]
fn a_methods_recipes_share_its_work_the_best_first() {
    let mut rules = farms_of_peasants(roomy(&[MILK, EWES]));
    all_in(&mut rules, AUGUST, &[MILK, EWES]);
    // One level makes 310 pounds in the month.
    let cheeses = |sheep: u128, levels: usize| {
        let mut groups: Vec<&[&str]> = vec![&[SALT]];
        groups.extend(vec![[CHEESE].as_slice(); levels]);
        let gives = [(MILK, 310), (EWES, sheep)];
        let demand = farm(&rules, LABOURERS, 0, &gives, &groups);
        let made = ["sheep_cheese", "cow_cheese"].map(|id| kept(&rules, &demand, id));
        (made, salt_used(&rules, &demand))
    };
    assert_eq!(cheeses(310, 1), ([310, 0], 9));
    assert_eq!(cheeses(124, 1), ([124, 186], 9));
    assert_eq!(cheeses(310, 2), ([310, 310], 19));

    // The order is that of the value of a day's work, whatever the order in the rules.
    let monastery = kind(&rules, "monastery");
    let mut turned = monastery.clone();
    let cheese = index(monastery, CHEESE);
    turned.methods[cheese].recipes.reverse();
    let works = |of: &BuildingType| works_of(&rules, (cheese, &of.methods[cheese])).unwrap();
    assert_eq!(works(monastery), works(&turned));
    assert_eq!(works(monastery)[0].fresh.members[0].0, good(&rules, EWES));
}

#[test]
fn the_count_chooses_the_dairy() {
    let quality = FarmlandQuality::uniform(1000);
    let mut rules = roomy(&[MILK]);
    all_in(&mut rules, AUGUST, &[MILK]);
    // What is left past the share of thirty-two units a day, and whether the homes hold their fill of cheese.
    let chosen = |past: u128, full: bool| {
        let mut demand = place(&rules, TWO_HUNDRED, START, 0);
        let mut house = Site1::only(&rules, &quality, "farm", 20, &mut demand);
        herd(&rules, &mut demand, "farm", &[(MILK, (32 + past) * 31)]);
        if full {
            let nourishment = demand.nourishment.as_mut().unwrap();
            let cheese = good(&rules, "cow_cheese");
            nourishment.food.kept[cheese] = nourishment.stores[cheese];
        }
        leave_short(&rules, &mut demand, 5);
        let scores = house.scores(&demand);
        let of = |dairy| scores[&vec![dairy, SALT]];
        (of(CHEESE), of(BUTTER))
    };
    // A unit of milk is worth more as cheese, and where the homes can hold no more of it, as butter.
    let (cheese, butter) = chosen(10, false);
    assert!(cheese > butter && butter > 0, "{cheese} {butter}");
    let (cheese, butter) = chosen(10, true);
    assert!(cheese <= 0 && butter > 0, "{cheese} {butter}");
}

#[test]
fn meat_past_the_shares_is_salted() {
    let rules = roomy(&["beef"]);
    let quality = FarmlandQuality::uniform(1000);
    // Two hundred peasants eat 43.6 pounds of beef a day.
    let salters = |beef: u128| {
        let mut demand = place(&rules, TWO_HUNDRED, START, 0);
        let mut house = Site1::only(&rules, &quality, "farm", 20, &mut demand);
        herd(&rules, &mut demand, "farm", &[("beef", beef * 365)]);
        leave_short(&rules, &mut demand, 5);
        let score = house.scores(&demand)[&vec![SALTING, SALT]];
        house.take(&mut demand, &[SALTING, SALT], &[]);
        (score, kept(&rules, &demand, "salted_meat"))
    };
    let (score, salted) = salters(100);
    assert!(score > 0);
    // The hungry eat some of it first.
    assert!(salted > 0 && salted < 56 * 365 * 2 / 3, "{salted}");
    assert_eq!(salters(43), (0, 0));
}

#[test]
fn a_nunnery_salts_on_the_salt_of_a_farm() {
    let rules = roomy(&["beef"]);
    let quality = FarmlandQuality::uniform(1000);
    let people = [("clergy", 40), ("labourer", 20), ("peasant", 100)];
    let offers = |salt: bool, tables: u128| {
        let mut demand = place(&rules, &people, START, 0);
        homes_order(&mut demand, good(&rules, "sea_salt"), tables);
        let buildings = ["farm", "nunnery"].map(|id| kind(&rules, id));
        demand.begin_place(&rules, buildings.into_iter());
        if salt {
            add(&rules, &mut demand, "farm", &[], &[&[SALT]]);
        }
        let mut house = Site1::new(&rules, &quality, "nunnery", 20);
        house.number = 1;
        demand.turn_to(1);
        herd(&rules, &mut demand, "nunnery", &[("beef", 100 * 365)]);
        leave_short(&rules, &mut demand, 5);
        let scores = house.scores(&demand);
        let mut kept = scores.into_iter();
        kept.find(|(methods, _)| methods.contains(&SALTING))
    };
    let (methods, score) = offers(true, 0).unwrap();
    assert_eq!(methods, [SALTING]);
    assert!(score > 0);
    // Salt that the tables need is none to spare.
    assert_eq!(offers(true, 20_000), None);
    assert_eq!(offers(false, 0), None);
}

#[test]
fn a_butcher_is_counted_with_what_he_displaces_before_his_meat_is_salted() {
    let rules = roomy(&["beef", "mutton"]);
    let building = kind(&rules, "farm");
    let [beef, mutton] = ["beef", "mutton"].map(|id| good(&rules, id));
    let of = |gives: &[(&str, u128)], butcher: Option<(u128, u128)>| {
        let mut demand = farm(&rules, TWO_HUNDRED, 0, gives, &[&[SALT]]);
        let mut levels = together(&rules, building, &["butchering", SALTING], &[]);
        if let Some((more, less)) = butcher {
            levels.output = vec![(beef, more)];
            levels.removed = vec![(mutton, less)];
        }
        demand.place(&rules, building, &levels);
        demand
    };
    let trial = of(&[("mutton", 18_250)], Some((25_550, 9_125)));
    let known = of(&[("mutton", 9_125), ("beef", 25_550)], None);
    // Each month is rounded by itself.
    let salted = kept(&rules, &trial, "salted_meat");
    assert!(salted > 0 && salted.abs_diff(kept(&rules, &known, "salted_meat")) <= 24);
    let more = of(&[("mutton", 18_250)], Some((25_550, 0)));
    assert!(kept(&rules, &more, "salted_meat") > salted + 24);
}

impl<'a> Site1<'a> {
    /// Fill the building as a start does, and give the methods of its levels in their order.
    fn fill(&mut self, demand: &mut StartDemand) -> Vec<&'a str> {
        demand.turn_to(self.number);
        let (site, units) = (Site { ..self.site }, self.units);
        let mut placing = self.placing.clone();
        placing
            .fill(&site, units, &mut self.ground(), demand, None)
            .unwrap();
        self.placing = placing;
        let records = self.placing.levels().records.iter();
        records
            .map(|record| &*self.site.building.methods[record.method as usize].id)
            .collect()
    }
}

#[test]
fn the_dairy_that_adds_the_most_is_picked_and_placed() {
    let mut rules = roomy(&[MILK]);
    all_in(&mut rules, AUGUST, &[MILK]);
    // Milkers, dairies and pans alone, so that nothing else can be the next level.
    for building in &mut rules.buildings {
        let wanted = ["milking", SALT, BUTTER, CHEESE];
        building
            .methods
            .retain(|method| wanted.contains(&&*method.id));
    }
    let quality = FarmlandQuality::uniform(1000);
    let farm = kind(&rules, "farm");
    let size = |id| farm.methods[index(farm, id)].size_units;
    assert_eq!(size(CHEESE), size(BUTTER));
    // The milk of a day for two hundred people who drink thirty-two units, in a farm with room for one dairy and its pan.
    let start = |milk: u128, full: bool, sea: bool| {
        let mut demand = place(&rules, TWO_HUNDRED, START, 0);
        let units = size(CHEESE) + size(SALT);
        let mut house = Site1::only(&rules, &quality, "farm", units, &mut demand);
        herd(&rules, &mut demand, "farm", &[(MILK, milk * 31)]);
        if full {
            let nourishment = demand.nourishment.as_mut().unwrap();
            let cheese = good(&rules, "cow_cheese");
            nourishment.food.kept[cheese] = nourishment.stores[cheese];
        }
        leave_short(&rules, &mut demand, 5);
        if !sea {
            house.land.sea = 0;
        }
        let next = house.next(&demand);
        let levels = house.fill(&mut demand);
        let made = ["cow_cheese", "butter"].map(|id| kept(&rules, &demand, id));
        (next, levels, made, demand.keeps())
    };
    let (next, levels, [cheese, butter], _) = start(42, false, true);
    assert_eq!(
        (next, levels),
        (Some(vec![CHEESE, SALT]), vec![CHEESE, SALT])
    );
    assert!(cheese > 0 && butter == 0, "{cheese} {butter}");
    let (next, levels, [cheese, butter], _) = start(42, true, true);
    assert_eq!(
        (next, levels),
        (Some(vec![BUTTER, SALT]), vec![BUTTER, SALT])
    );
    assert!(cheese == 0 && butter > 0, "{cheese} {butter}");
    // Where the homes drink all the milk, or no salt can be made, neither the needs nor the fallback place a dairy.
    for (milk, sea) in [(16, true), (42, false)] {
        let (next, levels, made, keeps) = start(milk, false, sea);
        let dairy = |methods: &[&str]| methods.iter().any(|id| [BUTTER, CHEESE].contains(id));
        assert!(
            !dairy(&next.unwrap_or_default()) && !dairy(&levels),
            "{levels:?}"
        );
        assert_eq!((made, keeps), ([0, 0], false));
    }
}
