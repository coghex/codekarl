//! CK-775: what keeping levels are counted to make, and when they are chosen.

use super::*;
use crate::tests::opening_hands_tests::hands;
use crate::{
    FarmlandQuality, Ground, LandCounts, Placing, Site,
    land_claims::LandBudget,
    make_pop,
    opening_hands::{Crew, FreeHands, Levels, crew},
    opening_level_selection::opening_level,
    start_levels::{Burnt, Candidate, FOOD, FUEL, Keeps, StartDemand},
};

mod herds;

const FISHING: &str = "sea_fishing";
const SALT: &str = "salt_boiling";
const CURING: &str = "fish_curing";
const KEEPERS: [&str; 4] = [CURING, "butter_making", "cheese_making", "meat_salting"];
const START: Date = date(768, 10, 9);
const AUGUST: usize = 7;
/// What one salt level burns with its containers' wood, and those containers.
const BURNT: Burnt = Burnt {
    fuel: 388_620 + 3_060,
    containers: 3_060,
};

const fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

fn rules() -> Rules {
    crate::fixtures::shipped_rules()
}

fn good(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

fn kind<'a>(rules: &'a Rules, id: &str) -> &'a BuildingType {
    rules.buildings.iter().find(|kind| kind.id == id).unwrap()
}

fn index(building: &BuildingType, id: &str) -> usize {
    let mut methods = building.methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

/// The same rules where the work of a farm is for peasants alone, so that no labourer may draw there.
fn farms_of_peasants(mut rules: Rules) -> Rules {
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    for job in farm
        .unwrap()
        .methods
        .iter_mut()
        .flat_map(|method| &mut method.jobs)
    {
        job.pop_types.truncate(1);
    }
    rules
}

/// The homes of the place order so much of a good for the year, and no other place asks for it.
fn homes_order(demand: &mut StartDemand, good: usize, units: u128) {
    (demand.order[good], demand.homes_order[good]) = (units, units);
}

/// All that a year gives of these goods comes in one month.
fn all_in(rules: &mut Rules, month: usize, goods: &[&str]) {
    for id in goods {
        let shares: [u16; 12] = std::array::from_fn(|of| u16::from(of == month) * 1000);
        rules.seasons.insert((*id).to_owned(), Vec::from(shares));
    }
}

/// A place of these people with wood to spare and, `short` of the year's need, calories enough.
fn place(rules: &Rules, people: &[(&str, u64)], start: Date, short: u128) -> StartDemand {
    let mut demand = without_wood(rules, people, start, short);
    demand.provide(rules, &vec![(good(rules, "hardwood"), 1_000_000)]);
    demand
}

fn without_wood(rules: &Rules, people: &[(&str, u64)], start: Date, short: u128) -> StartDemand {
    let pops = people
        .iter()
        .map(|(kind, people)| make_pop(rules, kind, "ulaid", "christianity", *people).unwrap());
    let pops = pops.collect::<Vec<_>>();
    let mut demand = StartDemand::new(rules, &pops).unwrap();
    (demand.need[FUEL], demand.target_need[FUEL]) = (1000, 1000);
    // Counted whole, as what no level gives: it fills no room.
    demand.nourishment.as_mut().unwrap().food.kcal = demand.need[FOOD] - short;
    demand.recount(rules);
    demand.allow_salt_pans();
    demand.allow_keeping(rules, &pops, start).unwrap();
    demand
}

/// Levels placed together, each with all its people, and what the first of them catches.
fn together(
    rules: &Rules,
    building: &BuildingType,
    methods: &[&str],
    catch: &[(&str, u128)],
) -> Candidate {
    let salt = || vec![(good(rules, "sea_salt"), 6120)];
    let alone = methods == [SALT];
    let catch = catch.iter().map(|(id, units)| (good(rules, id), *units));
    let supplier = methods[1..].contains(&SALT);
    Candidate {
        index: index(building, methods[0]),
        terrain: None,
        output: if alone { salt() } else { catch.collect() },
        removed: Vec::new(),
        accompanies: methods[1..].iter().map(|id| index(building, id)).collect(),
        cut: None,
        burnt: alone.then_some(BURNT),
        keeps: methods
            .iter()
            .any(|id| KEEPERS.contains(id))
            .then(|| Keeps {
                supplier: supplier.then(|| (index(building, SALT), salt(), BURNT)),
            }),
        crew: Crew {
            hands: methods
                .iter()
                .map(|id| crew(&mut None, &building.methods[index(building, id)], None))
                .collect(),
            without: Vec::new(),
        },
    }
}

/// Place these levels in the building turned to, those of each group together.
fn add(
    rules: &Rules,
    demand: &mut StartDemand,
    id: &str,
    catch: &[(&str, u128)],
    groups: &[&[&str]],
) {
    let building = kind(rules, id);
    for methods in groups {
        let catch = if methods[0] == FISHING { catch } else { &[] };
        demand.place(rules, building, &together(rules, building, methods, catch));
    }
}

/// A building, what each of its fishing levels catches, and its levels.
type Of<'a> = (&'a str, &'a [(&'a str, u128)], &'a [&'a [&'a str]]);

/// Divide a place among these buildings and place their levels.
fn stand(rules: &Rules, demand: &mut StartDemand, buildings: &[Of]) {
    demand.begin_place(rules, buildings.iter().map(|(id, ..)| kind(rules, id)));
    for (number, (id, catch, groups)) in buildings.iter().enumerate() {
        demand.turn_to(number);
        add(rules, demand, id, catch, groups);
    }
}

fn made(demand: &StartDemand) -> &Projection {
    demand.kept_food().unwrap()
}

fn cured(rules: &Rules, demand: &StartDemand) -> u128 {
    let kept = made(demand).kept.get(&good(rules, "cured_fish"));
    kept.copied().unwrap_or(0)
}

fn salt_used(rules: &Rules, demand: &StartDemand) -> u128 {
    demand.used(good(rules, "sea_salt"))
}

fn position(rules: &Rules, demand: &StartDemand, fish: &str) -> usize {
    let mut fresh = demand.nourishment.as_ref().unwrap().fresh.iter();
    fresh
        .position(|(index, _)| *index == good(rules, fish))
        .unwrap()
}

/// The fish taken in each month.
fn taken(rules: &Rules, demand: &StartDemand, fish: &str) -> [u128; 12] {
    made(demand).taken[position(rules, demand, fish)]
}

/// The fish left in each building's store in a month, in thousandths of a pound.
fn left(rules: &Rules, demand: &StartDemand, fish: &str, month: usize) -> Vec<u128> {
    let position = position(rules, demand, fish);
    let (keeping, nourishment) = (&demand.keeping, &demand.nourishment);
    let (keeping, nourishment) = (keeping.as_ref().unwrap(), nourishment.as_ref().unwrap());
    left_in_stores(keeping, rules, nourishment, demand.need[FOOD])
        .iter()
        .map(|store| store[position][month])
        .collect()
}

fn counted(rules: &Rules, demand: &StartDemand) -> u128 {
    let nourishment = demand.nourishment.as_ref().unwrap();
    nourishment.count(rules, &demand.food(nourishment)).kcal
}

/// The calories counted but those of the cured fish.
fn counted_fresh(rules: &Rules, demand: &StartDemand) -> u128 {
    let nourishment = demand.nourishment.as_ref().unwrap();
    let mut food = demand.food(nourishment).into_owned();
    food.kept[good(rules, "cured_fish")] = 0;
    nourishment.count(rules, &food).kcal
}

const ALL: &[&[&str]] = &[&[FISHING], &[SALT], &[CURING]];
const PLENTY: &[(&str, u128)] = &[("white_fish", 1_000_000)];
const LABOURERS: &[(&str, u64)] = &[("labourer", 190)];

#[test]
fn a_curer_works_from_the_day_of_the_first_salt() {
    let rules = rules();
    let mut demand = place(&rules, LABOURERS, START, 0);
    stand(&rules, &mut demand, &[("monastery", PLENTY, ALL)]);
    let year = (cured(&rules, &demand), salt_used(&rules, &demand));
    assert_eq!(year, (5366, 1341));
    // 1,000 pounds are cured in thirty days: 1,000,000 of the class at 370 a pound.
    let days = [0, 0, 0, 0, 31, 30, 31, 31, 30, 8, 0, 0];
    let fish = taken(&rules, &demand, "white_fish");
    for (month, (taken, days)) in fish.into_iter().zip(days).enumerate() {
        let used = days * 1_000_000 / (30 * 370);
        assert!(taken.abs_diff(used) <= 1, "{month}: {taken}");
    }
    // Its fuel is five thousandths of a load a pound and its containers one, counted as fuel too.
    let wood = made(&demand);
    assert_eq!((wood.fuel, wood.containers), (32_199, 5_366));

    // A year from 1 May without a leap day: every day, from salt carried through the winter.
    let mut spring = place(&rules, LABOURERS, date(767, 5, 1), 0);
    assert_eq!(spring.keeping.as_ref().unwrap().plan.parts.len(), 12);
    stand(&rules, &mut spring, &[("monastery", PLENTY, ALL)]);
    assert_eq!(cured(&rules, &spring), 365 * 1000 / 30);
}

#[test]
fn a_curer_with_half_his_people_cures_half() {
    let mut rules = rules();
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "monastery");
    for method in &mut monastery.unwrap().methods {
        if method.id == CURING {
            method.jobs[0].places = 2;
        }
    }
    let monastery = kind(&rules, "monastery");
    let cure = |labourers: u64| {
        let mut demand = place(&rules, LABOURERS, START, 0);
        stand(&rules, &mut demand, &[("monastery", PLENTY, &ALL[..2])]);
        let mut curer = together(&rules, monastery, &[CURING], &[]);
        let mut free = Some(hands(&rules, &[("labourer", labourers)]));
        curer.crew.hands = vec![crew(&mut free, &monastery.methods[curer.index], None)];
        demand.place(&rules, monastery, &curer);
        cured(&rules, &demand)
    };
    // Twenty days in the month's thirty need more salt than two curers find: 1,224 pounds a month less the table's.
    assert_eq!(cure(1), 5366);
    assert_eq!(cure(2), 10_733);
}

#[test]
fn each_store_is_charged_the_whole_share_of_all_who_may_draw_there() {
    let mut rules = rules();
    all_in(&mut rules, AUGUST, &["white_fish", "oily_fish"]);
    // The demesne's fishers are labourers, and nobles own it; the farm's are peasants.
    let people = [("noble", 20), ("labourer", 100), ("peasant", 400)];
    let mut demand = place(&rules, &people, START, 0);
    let demesne: Of = ("demesne", &[("white_fish", 8108)], &[&[FISHING]]);
    let farm: Of = ("farm", &[("white_fish", 2162)], &[&[FISHING]]);
    stand(&rules, &mut demand, &[demesne, farm]);
    let kcal = left(&rules, &demand, "white_fish", AUGUST);
    let of_demesne = 8108 * 370 - 74_400 - 223_200;
    assert!((kcal[0] * 370 / 1000).abs_diff(of_demesne) <= 1);
    assert_eq!(kcal[1], 0);

    // Two farms of twenty pounds of oily fish a day: two hundred peasants eat as much at either, a hundred half of it.
    let farm: Of = ("farm", &[("oily_fish", 20 * 31)], &[&[FISHING]]);
    for (peasants, each) in [(200, 0), (100, 10 * 31 * 1000)] {
        let mut demand = place(&rules, &[("peasant", peasants)], START, 0);
        stand(&rules, &mut demand, &[farm, farm]);
        assert_eq!(left(&rules, &demand, "oily_fish", AUGUST), [each, each]);
    }
}

#[test]
fn the_room_comes_before_the_shares() {
    let mut rules = rules();
    all_in(&mut rules, AUGUST, &["white_fish", "oily_fish"]);
    // Ten places hold forty pounds of a day's sixty-four, and 240 peasants eat twenty-four.
    let farm: Of = (
        "farm",
        &[("oily_fish", 64 * 31)],
        &[&[FISHING], &[SALT], &[SALT]],
    );
    let mut demand = place(&rules, &[("peasant", 240)], START, 0);
    stand(&rules, &mut demand, &[farm]);
    let sixteen = 16 * 31 * 1000;
    assert_eq!(left(&rules, &demand, "oily_fish", AUGUST), [sixteen]);

    // Nine places hold thirty-six pounds, and 37 peasants eat 7.2.
    let much: &[(&str, u128)] = &[("white_fish", 100_000)];
    let mut demand = place(&rules, &[("peasant", 37)], START, 0);
    stand(&rules, &mut demand, &[("farm", much, ALL)]);
    assert_eq!(left(&rules, &demand, "white_fish", AUGUST), [892_800]);
    assert_eq!(cured(&rules, &demand), 330);
    assert_eq!(taken(&rules, &demand, "white_fish")[AUGUST], 892);

    // Of both fish and with nobody of its kinds: the hands bound it.
    let both: &[(&str, u128)] = &[("white_fish", 100_000), ("oily_fish", 100_000)];
    let mut demand = place(&rules, &[("labourer", 37)], START, 0);
    stand(&rules, &mut demand, &[("farm", both, ALL)]);
    assert_eq!(cured(&rules, &demand), 31 * 1000 / 30);
}

#[test]
fn a_level_that_takes_another_kind_brings_its_share() {
    let mut rules = rules();
    all_in(&mut rules, AUGUST, &["white_fish"]);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "monastery");
    for method in &mut monastery.unwrap().methods {
        if method.id == "beekeeping" {
            for job in &mut method.jobs {
                job.pop_types = vec!["peasant".to_owned()];
            }
        }
    }
    let people = [("labourer", 37), ("peasant", 185)];
    let catch: &[(&str, u128)] = &[("white_fish", 5000)];
    let mut demand = place(&rules, &people, START, 0);
    stand(&rules, &mut demand, &[("monastery", catch, ALL)]);
    let before = left(&rules, &demand, "white_fish", AUGUST)[0];
    let was = demand.clone();
    let mut trial = demand.clone();
    add(&rules, &mut trial, "monastery", &[], &[&["beekeeping"]]);
    // 185 peasants eat 1,116 pounds in the month.
    let after = left(&rules, &trial, "white_fish", AUGUST)[0];
    assert!((before - after).abs_diff(1_116_000) <= 1);
    assert_eq!(demand, was);
}

#[test]
fn the_homes_eat_first() {
    let mut rules = rules();
    // 190 people eat 36.97 pounds of white fish a day: here 0.9 of that from October to April and twice it from May.
    let season = [51, 46, 51, 49, 113, 110, 113, 113, 110, 51, 49, 51];
    let season = season.map(|share: u32| u16::try_from(share * 1000 / 907).unwrap());
    rules.seasons.insert("white_fish".to_owned(), season.into());
    let catch: &[(&str, u128)] = &[("white_fish", 20_000)];
    let mut without = place(&rules, LABOURERS, START, 0);
    stand(&rules, &mut without, &[("monastery", catch, &ALL[..2])]);
    let mut with = place(&rules, LABOURERS, START, 0);
    stand(&rules, &mut with, &[("monastery", catch, ALL)]);
    let of_fish = cured(&rules, &with);
    assert!(of_fish > 0 && of_fish < 5366, "{of_fish}");
    assert_eq!(counted_fresh(&rules, &with), counted(&rules, &without));
    // All that is past the shares goes in the months of salt, and nothing where the homes eat it all.
    let fish = taken(&rules, &with, "white_fish");
    for (month, taken) in fish.into_iter().enumerate().take(9).skip(4) {
        let past = left(&rules, &with, "white_fish", month)[0] / 1000;
        assert!(past > 0 && past.abs_diff(taken) <= 1, "{month}");
    }
    assert_eq!(fish[3], 0);

    // So hungry that they eat it all.
    let hungry = 190 * 2400 * 300;
    let eaten = |demand: &StartDemand| {
        let nourishment = demand.nourishment.as_ref().unwrap();
        nourishment.eaten_by_the_hungry(&rules, &demand.food(nourishment), demand.need[FOOD])
    };
    let mut fed = place(&rules, LABOURERS, START, hungry);
    stand(&rules, &mut fed, &[("monastery", catch, &ALL[..2])]);
    let mut curer = place(&rules, LABOURERS, START, hungry);
    stand(&rules, &mut curer, &[("monastery", catch, ALL)]);
    assert_eq!(cured(&rules, &curer), 0);
    assert_eq!(eaten(&fed), eaten(&curer));
    let idle = &made(&curer).buildings[0].idle;
    assert_eq!(*idle, [index(kind(&rules, "monastery"), CURING)]);
}

#[test]
fn fish_that_makes_less_than_a_pound_is_used_all_the_same() {
    let mut rules = farms_of_peasants(rules());
    all_in(&mut rules, AUGUST, &["white_fish"]);
    let farm = |groups| {
        // The labourers eat fish and do not draw at this farm.
        let mut demand = place(&rules, LABOURERS, START, 0);
        let catch: &[(&str, u128)] = &[("white_fish", 2)];
        stand(&rules, &mut demand, &[("farm", catch, groups)]);
        demand
    };
    let (without, with) = (farm(&ALL[..2]), farm(ALL));
    assert_eq!(cured(&rules, &with), 0);
    assert_eq!(taken(&rules, &with, "white_fish")[AUGUST], 2);
    assert_eq!(counted(&rules, &without) - counted(&rules, &with), 2 * 370);
    let mut output = BTreeMap::from([("white_fish".to_owned(), 2)]);
    assert!(with.keep_in_output(&rules, 0, &mut output).is_empty());
    assert_eq!(output["white_fish"], 0);
}

#[test]
fn salt_that_other_places_ask_for_is_ordered_and_not_used_by_the_homes() {
    let mut rules = rules();
    all_in(&mut rules, AUGUST, &["white_fish"]);
    let salt = good(&rules, "sea_salt");
    // More fish than the salt of one level cures.
    let catch: &[(&str, u128)] = &[("white_fish", 200_000)];
    let asked_for = |asked: u128| {
        let mut demand = place(&rules, LABOURERS, START, 0);
        demand.ask_for_salt(&rules, asked).unwrap();
        stand(&rules, &mut demand, &[("monastery", catch, ALL)]);
        demand
    };
    let (none, much) = (asked_for(0), asked_for(4000));
    assert!(cured(&rules, &none) > 0);
    assert_eq!(made(&much), made(&none));
    assert_eq!(much.homes_order, none.homes_order);
    // The order holds the homes' salt, the ask and what the curer uses, each once.
    let to_make = |demand: &StartDemand| demand.target_order[salt] + demand.used(salt);
    assert_eq!(
        to_make(&none),
        none.homes_order[salt] + salt_used(&rules, &none)
    );
    assert_eq!(to_make(&much), to_make(&none) + 4000);
}

#[test]
fn only_food_that_keeps_is_kept() {
    let farm_of = |made: &str| {
        let mut rules = rules();
        for method in rules
            .buildings
            .iter_mut()
            .flat_map(|kind| &mut kind.methods)
        {
            if method.id == CURING {
                method.recipes[0].outputs_milli = [(made.to_owned(), 1000)].into();
            }
        }
        let demand = place(&rules, LABOURERS, START, 0);
        let farm = kind(&rules, "farm");
        demand
            .keepers(&rules, farm)
            .contains_key(&index(farm, CURING))
    };
    // Cured fish keeps, freshwater fish does not, and tallow is no food.
    assert!(farm_of("cured_fish"));
    assert!(!farm_of("freshwater_fish"));
    assert!(!farm_of("tallow"));
}

#[test]
fn what_the_hungry_eat_comes_off_the_stores_once() {
    let mut rules = rules();
    all_in(&mut rules, AUGUST, &["white_fish"]);
    // 185 people eat 1,116 pounds in August, or 412,920 kcal. The stores have 3,000 and 1,000 pounds beside that.
    let (share, people) = (185 * 2400 * 31 * 30 / 1000, [("labourer", 185)]);
    let stores: [Of; 2] = [
        ("monastery", &[("white_fish", 4116)], &[&[FISHING]]),
        ("monastery", &[("white_fish", 2116)], &[&[FISHING]]),
    ];
    let hungry_for = |pounds: u128| {
        let of_the_year = (pounds * 370 * 365).div_ceil(31);
        let mut demand = place(&rules, &people, START, of_the_year + share);
        stand(&rules, &mut demand, &stores);
        left(&rules, &demand, "white_fish", AUGUST)
    };
    assert_eq!(hungry_for(0), [3_000_000, 1_000_000]);
    for (left, pounds) in hungry_for(2000).into_iter().zip([1500, 500]) {
        assert!(left.abs_diff(pounds * 1000) <= 1, "{left}");
    }
    assert_eq!(hungry_for(20_000), [0, 0]);

    // The peasants have room for all the monastery's fish, and none of it: nothing comes off for the hungry. What is cured is taken out
    // of the place's rooms.
    let people = [("peasant", 185)];
    let catch: &[(&str, u128)] = &[("white_fish", 800)];
    let demand = |groups: &[&[&str]]| {
        let mut demand = place(&rules, &people, START, 185 * 2400 * 100);
        stand(
            &rules,
            &mut demand,
            &[("monastery", catch, groups), ("farm", &[], &[])],
        );
        demand
    };
    let (without, with) = (demand(&ALL[..2]), demand(ALL));
    assert_eq!(left(&rules, &with, "white_fish", AUGUST), [800_000, 0]);
    let fish = taken(&rules, &with, "white_fish")[AUGUST];
    assert_eq!((fish, cured(&rules, &with)), (800, 296));
    let fresh = counted_fresh(&rules, &with);
    assert_eq!(counted(&rules, &without) - fresh, fish * 370);
}

/// A building of a place whose levels are placed one after the other.
struct Site1<'a> {
    site: Site<'a>,
    number: usize,
    land: LandCounts,
    budget: LandBudget,
    placing: Placing,
    units: u32,
    free: Option<FreeHands>,
}

impl<'a> Site1<'a> {
    fn new(rules: &'a Rules, quality: &'a FarmlandQuality, id: &str, units: u32) -> Self {
        let site = Site {
            rules,
            building: kind(rules, id),
            quality_pm: quality,
            culture: Some("ulaid"),
            calendar: (768, 9),
        };
        let mut land = LandCounts {
            sea: 9,
            ..LandCounts::default()
        };
        let mut budget = LandBudget::new(&land);
        let mut ground = Ground {
            sea: 9,
            land: &mut land,
            budget: Some(&mut budget),
            free: None,
            hands: None,
        };
        let placing = Placing::new(&site, units, &mut ground, None).unwrap();
        Self {
            site,
            number: 0,
            land,
            budget,
            placing,
            units,
            free: None,
        }
    }

    /// The place's one building, before it has a level.
    fn only(
        rules: &'a Rules,
        quality: &'a FarmlandQuality,
        id: &str,
        units: u32,
        demand: &mut StartDemand,
    ) -> Self {
        demand.begin_place(rules, std::iter::once(kind(rules, id)));
        Self::new(rules, quality, id, units)
    }

    fn ground(&mut self) -> Ground<'_> {
        Ground {
            sea: 9,
            land: &mut self.land,
            budget: Some(&mut self.budget),
            free: None,
            hands: self.free.clone(),
        }
    }

    /// The candidates for the next level, and the one that the place would take.
    fn offers(&mut self, demand: &StartDemand) -> (Vec<Candidate>, Option<usize>) {
        let mut demand = demand.clone();
        demand.turn_to(self.number);
        let mut land = self.land.clone();
        let mut budget = LandBudget {
            terrains: self.budget.terrains.clone(),
        };
        let ground = Ground {
            sea: 9,
            land: &mut land,
            budget: Some(&mut budget),
            free: None,
            hands: self.free.clone(),
        };
        let offers = self
            .placing
            .pick(&self.site, self.units, &ground, &mut demand, None)
            .unwrap();
        (offers.candidates, offers.chosen)
    }

    fn names(&self, candidate: &Candidate) -> Vec<&'a str> {
        let methods = std::iter::once(&candidate.index).chain(&candidate.accompanies);
        methods
            .map(|method| &*self.site.building.methods[*method].id)
            .collect()
    }

    /// The candidates by their methods, each with its score.
    fn scores(&mut self, demand: &StartDemand) -> BTreeMap<Vec<&'a str>, i128> {
        let mut demand = demand.clone();
        demand.turn_to(self.number);
        let (options, _) = self.offers(&demand);
        let score = |option| demand.score(self.site.rules, self.site.building, option);
        options
            .iter()
            .map(|option| (self.names(option), score(option)))
            .collect()
    }

    /// The methods that the place would take next.
    fn next(&mut self, demand: &StartDemand) -> Option<Vec<&'a str>> {
        let (options, chosen) = self.offers(demand);
        chosen.map(|position| self.names(&options[position]))
    }

    fn take(&mut self, demand: &mut StartDemand, methods: &[&str], catch: &[(&str, u128)]) {
        let candidate = together(self.site.rules, self.site.building, methods, catch);
        demand.turn_to(self.number);
        let mut placing = self.placing.clone();
        let site = Site { ..self.site };
        let mut ground = self.ground();
        placing.take(&site, candidate, &mut ground, demand).unwrap();
        self.placing = placing;
    }
}

/// The shipped rules where a level of sea fishing catches so much white fish, and nothing else gives food.
fn fishers(white_fish: u64) -> Rules {
    let mut rules = rules();
    for building in &mut rules.buildings {
        building
            .methods
            .retain(|method| [FISHING, SALT, CURING].contains(&&*method.id));
        for method in &mut building.methods {
            if method.id == FISHING {
                method.annual_output = [("white_fish".to_owned(), white_fish)].into();
                method.score_share_pm.clear();
            }
        }
    }
    rules
}

/// The methods among the scores that have a level of curing and one that adds food.
fn curers(scores: &BTreeMap<Vec<&str>, i128>) -> usize {
    let adds = |(methods, score): &(&Vec<&str>, &i128)| methods.contains(&CURING) && **score > 0;
    scores.iter().filter(adds).count()
}

#[test]
fn curing_is_placed_with_its_salt() {
    let rules = fishers(1_000_000);
    let quality = FarmlandQuality::uniform(1000);
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
    let mut house = Site1::only(&rules, &quality, "monastery", 5, &mut demand);
    house.take(&mut demand, &[FISHING], PLENTY);
    let scores = house.scores(&demand);
    // The place has no salt, so a curer alone is not tried.
    assert!(!scores.contains_key(&vec![CURING]));
    assert!(scores[&vec![CURING, SALT]] > 0);
    let before = demand.clone();
    assert_eq!(house.next(&demand), Some(vec![CURING, SALT]));
    assert_eq!(demand, before);

    house.take(&mut demand, &[CURING, SALT], &[]);
    let salt = good(&rules, "sea_salt");
    assert_eq!(salt_used(&rules, &demand), 1341);
    assert_eq!(demand.order[salt], before.order[salt]);
    assert_eq!(demand.need[FUEL], before.need[FUEL] + BURNT.fuel);
    let wood = BURNT.fuel + 32_199;
    assert_eq!(demand.fuel_target(), before.fuel_target() + wood);
    let assignment = house.placing.finish(&house.site).unwrap();
    assert_eq!(assignment.used_units, 5);
    assert_eq!(assignment.output["sea_salt"], 6120);
    let placed = assignment
        .level_records
        .iter()
        .map(|record| &*house.site.building.methods[record.method as usize].id);
    assert_eq!(placed.collect::<Vec<_>>(), [FISHING, CURING, SALT]);

    // The tables of so many take the salt of every part.
    let mut many = place(&rules, &[("labourer", 2000)], START, 2000 * 2400 * 40);
    let mut house = Site1::only(&rules, &quality, "monastery", 8, &mut many);
    house.take(&mut many, &[FISHING], PLENTY);
    house.take(&mut many, &[FISHING], PLENTY);
    assert_eq!(curers(&house.scores(&many)), 0);
}

#[test]
fn a_curer_and_its_salt_need_their_people() {
    let rules = fishers(1_000_000);
    let quality = FarmlandQuality::uniform(1000);
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
    house.take(&mut demand, &[FISHING], PLENTY);
    let mut crews = |free: u64| {
        house.free = Some(hands(&rules, &[("labourer", free)]));
        let (options, _) = house.offers(&demand);
        let pair = options
            .iter()
            .find(|option| house.names(option) == [CURING, SALT]);
        pair.map(|pair| {
            let monastery = house.site.building;
            let methods = std::iter::once(&pair.index).chain(&pair.accompanies);
            let salt = pair.keeps.as_ref().unwrap().supplier.as_ref().unwrap();
            let filled = methods
                .zip(&pair.crew.hands)
                .map(|(method, hands)| hands.producing(&monastery.methods[*method]).0);
            (filled.collect::<Vec<_>>(), salt.1[0].1)
        })
    };
    // Curer and boilers stand or fall together, and a pan with one boiler makes half.
    assert_eq!(crews(3), Some((vec![1, 2], 6120)));
    assert_eq!(crews(2), Some((vec![1, 1], 3060)));
    assert_eq!(crews(1), None);
}

#[test]
fn the_next_curer_stands_where_the_fish_is_left() {
    // The demesne's fishers are labourers, and the farm's are peasants, who can eat all that theirs land.
    let rules = fishers(1_000_000);
    let quality = FarmlandQuality::uniform(1000);
    let people = [("noble", 20), ("labourer", 100), ("peasant", 400)];
    let mut demand = place(&rules, &people, START, 520 * 2400 * 40);
    let kinds = ["demesne", "farm"];
    demand.begin_place(&rules, kinds.into_iter().map(|id| kind(&rules, id)));
    let mut houses = kinds.map(|id| Site1::new(&rules, &quality, id, 20));
    let less: &[(&str, u128)] = &[("white_fish", 10_000)];
    for (number, (house, catch)) in houses.iter_mut().zip([PLENTY, less]).enumerate() {
        house.number = number;
        house.take(&mut demand, &[FISHING], catch);
    }
    let [demesne, farm] = &mut houses;
    assert_eq!(demesne.next(&demand), Some(vec![CURING, SALT]));
    let scores = farm.scores(&demand);
    assert_eq!(scores[&vec![CURING, SALT]], 0);
}

#[test]
fn a_nunnery_has_no_fish_to_cure() {
    let rules = rules();
    let quality = FarmlandQuality::uniform(1000);
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
    let buildings = ["farm", "nunnery"].map(|id| kind(&rules, id));
    demand.begin_place(&rules, buildings.into_iter());
    add(&rules, &mut demand, "farm", PLENTY, &[&[SALT], &[FISHING]]);
    assert!(demand.has_to_spare(&[good(&rules, "sea_salt")].into()));
    let mut house = Site1::new(&rules, &quality, "nunnery", 20);
    house.number = 1;
    demand.turn_to(1);
    assert!(!demand.keepers(&rules, house.site.building).is_empty());
    let (options, _) = house.offers(&demand);
    assert!(options.iter().all(|option| option.keeps.is_none()));
}

#[test]
fn each_fish_weighs_by_what_the_store_has_room_for() {
    let mut rules = farms_of_peasants(rules());
    all_in(&mut rules, AUGUST, &["white_fish", "oily_fish"]);
    let bees = rules
        .buildings
        .iter_mut()
        .flat_map(|kind| &mut kind.methods);
    for job in bees
        .filter(|method| method.id == "beekeeping")
        .flat_map(|method| &mut method.jobs)
    {
        job.pop_types = vec!["labourer".to_owned()];
    }
    // Nine places hold thirty-six pounds of either a day. 37 peasants eat 2,664 kcal of both.
    let both: &[(&str, u128)] = &[("white_fish", 1_000_000), ("oily_fish", 31 * 10)];
    let mut demand = place(&rules, &[("peasant", 37), ("labourer", 10)], START, 0);
    stand(&rules, &mut demand, &[("farm", both, ALL)]);
    let kcal = |id: &str| u128::from(rules.goods[good(&rules, id)].kcal);
    let check = |demand: &StartDemand, room: u128, eaten: u128| {
        let (white, oily) = (room * kcal("white_fish"), 10 * kcal("oily_fish"));
        let rests = white + oily - eaten;
        for (id, held) in [("white_fish", room), ("oily_fish", 10)] {
            let of_each = held * 31 * 1000 * rests / (white + oily);
            let store = left(&rules, demand, id, AUGUST)[0];
            assert!(store.abs_diff(of_each) <= 1, "{id}: {store}");
        }
    };
    check(&demand, 36, 2664);

    // A beekeeper gives the store room for four pounds more and lets the ten labourers draw there. Not taken, it leaves all as it was.
    let before = demand.clone();
    let mut trial = demand.clone();
    let farm = kind(&rules, "farm");
    let mut more = together(&rules, farm, &["beekeeping"], &[]);
    more.output = Vec::new();
    trial.place(&rules, farm, &more);
    check(&trial, 40, 2664 + 720);
    assert_eq!(demand, before);
}

#[test]
fn a_building_without_a_pan_cures_on_salt_to_spare() {
    let mut rules = fishers(1_000_000);
    for building in &mut rules.buildings {
        if building.id == "monastery" {
            building.methods.retain(|method| method.id != SALT);
        }
    }
    let quality = FarmlandQuality::uniform(1000);
    let next = |salt: bool, fish: bool| {
        let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
        let buildings = ["farm", "monastery"].map(|id| kind(&rules, id));
        demand.begin_place(&rules, buildings.into_iter());
        let mut house = Site1::new(&rules, &quality, "monastery", 20);
        house.number = 1;
        if salt {
            add(&rules, &mut demand, "farm", &[], &[&[SALT]]);
        }
        if fish {
            house.take(&mut demand, &[FISHING], PLENTY);
        }
        let scores = house.scores(&demand);
        assert!(scores.keys().all(|methods| !methods.contains(&SALT)));
        (curers(&scores), house.next(&demand))
    };
    assert_eq!(next(true, true), (2, Some(vec![CURING])));
    assert_eq!(next(true, false).0, 1);
    assert_eq!(next(false, true).0, 0);
    assert_eq!(next(false, false).0, 0);
}

#[test]
fn a_second_curer_needs_salt_left() {
    let rules = fishers(1_000_000);
    let quality = FarmlandQuality::uniform(1000);
    let next = |people: u64, short: u128| {
        let mut demand = place(&rules, &[("labourer", people)], START, short);
        let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
        house.take(&mut demand, &[FISHING], PLENTY);
        house.take(&mut demand, &[FISHING], PLENTY);
        house.take(&mut demand, &[CURING, SALT], &[]);
        (house.next(&demand), house.scores(&demand))
    };
    assert_eq!(next(300, 300 * 2400 * 60).0, Some(vec![CURING]));
    // The tables of 1,320 take a thousand pounds of each month's 1,224, and the first curer the rest.
    let (chosen, scores) = next(1320, 50_000_000);
    assert_eq!(scores.get(&vec![CURING]).copied().unwrap_or(0), 0);
    assert!(scores[&vec![CURING, SALT]] > 0);
    assert_eq!(chosen, Some(vec![CURING, SALT]));
}

#[test]
fn a_little_salt_is_used_to_the_last_pound() {
    let mut rules = rules();
    // The pans boil in September alone, the last month of a year from 1 October.
    all_in(&mut rules, 8, &["sea_salt"]);
    let salt = good(&rules, "sea_salt");
    let monastery = kind(&rules, "monastery");
    let cure = |levels: usize| {
        let mut demand = place(&rules, &[("labourer", 40)], date(767, 10, 1), 0);
        homes_order(&mut demand, salt, 365);
        stand(&rules, &mut demand, &[("monastery", PLENTY, &[ALL[0]])]);
        let mut pans = together(&rules, monastery, &[SALT], &[]);
        // The month's make less the table's thirty pounds is what one curer uses in it, and five pounds more.
        pans.output = vec![(salt, 285)];
        demand.place(&rules, monastery, &pans);
        let spare = made(&demand).spare[&salt];
        for _ in 0..levels {
            add(&rules, &mut demand, "monastery", &[], &[&[CURING]]);
        }
        let left = demand.has_to_spare(&[salt].into());
        (cured(&rules, &demand), spare, left)
    };
    // The homes use 30.08 pounds of 31: what is left is less than a pound, and it is something.
    let mut demand = place(&rules, &[("labourer", 40)], date(767, 10, 1), 0);
    homes_order(&mut demand, salt, 366);
    stand(&rules, &mut demand, &[("monastery", PLENTY, &[ALL[0]])]);
    let mut pans = together(&rules, monastery, &[SALT], &[]);
    for (made, spare) in [(30, false), (1, true)] {
        pans.output = vec![(salt, made)];
        demand.place(&rules, monastery, &pans);
        assert_eq!(demand.has_to_spare(&[salt].into()), spare);
    }
    assert!(made(&demand).spare[&salt] < 1000);
    add(&rules, &mut demand, "monastery", &[], &[&[CURING]]);
    assert_eq!(cured(&rules, &demand), 3);
    assert_eq!(cure(1), (1000, 255_000, true));
    assert_eq!(cure(2), (1020, 255_000, false));
}

#[test]
fn more_catch_is_credited_with_what_is_then_cured() {
    let rules = fishers(22_000);
    let catch: &[(&str, u128)] = &[("white_fish", 22_000)];
    let quality = FarmlandQuality::uniform(1000);
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 10);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
    for (methods, catch) in [(FISHING, catch), (SALT, &[]), (CURING, &[])] {
        house.take(&mut demand, &[methods], catch);
    }
    let first = cured(&rules, &demand);
    // Past the shares are 4,419 pounds of cured fish from May to September, less 352 whose fresh fish the hungry eat.
    assert_eq!(first, 4067);
    let monastery = house.site.building;
    let more = together(&rules, monastery, &[FISHING], catch);
    let nourishment = demand.nourishment.as_ref().unwrap();
    let trial = demand.food_with(&rules, nourishment, monastery, &more);
    let then = trial.kept[good(&rules, "cured_fish")];
    assert!(then > first);
    // It is credited with the fresh fish that is eaten and with what is cured more, each once.
    let raw = {
        let mut food = nourishment.food.clone();
        let method = Some(&monastery.methods[more.index]);
        nourishment.change(&rules, &mut food, method, &more.output, true);
        nourishment.count(&rules, &food).kcal - nourishment.count(&rules, &nourishment.food).kcal
    };
    let gain = nourishment.count(&rules, &trial).kcal - counted(&rules, &demand);
    assert_eq!(gain, raw + (then - first) * 1000);

    // Homes that eat no more fish gain nothing by another level alone, but by one with a curer.
    let mut full = place(&rules, &[("labourer", 10)], START, 10 * 2400 * 60);
    full.nourishment.as_mut().unwrap().stores.fill(u128::MAX);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut full);
    for _ in 0..3 {
        house.take(&mut full, &[FISHING], catch);
    }
    house.take(&mut full, &[SALT], &[]);
    let scores = house.scores(&full);
    assert_eq!(scores[&vec![FISHING]], 0);
    assert!(scores[&vec![FISHING, CURING]] > 0);
}

#[test]
fn the_order_of_the_levels_does_not_matter_and_the_wood_bounds_the_work() {
    let rules = rules();
    let catch: &[(&str, u128)] = &[("white_fish", 40_000)];
    let orders: [&[&[&str]]; 2] = [
        &[&[FISHING], &[CURING, SALT], &[FISHING], &[CURING]],
        &[&[FISHING], &[FISHING], &[CURING, SALT], &[CURING]],
    ];
    let [one, other] = orders.map(|groups| {
        let mut demand = place(&rules, LABOURERS, START, 0);
        stand(&rules, &mut demand, &[("monastery", catch, groups)]);
        demand
    });
    assert!(cured(&rules, &one) > 5366);
    assert_eq!(one, other);

    // Turf to burn, and six loads of hardwood: the salt level's containers leave 2.94.
    let bounded = |loads: u128, turf: u128, buildings: &[&[&[&str]]]| {
        let mut demand = without_wood(&rules, LABOURERS, START, 0);
        let wood = [("hardwood", loads), ("peat", turf)];
        let wood = wood.map(|(id, units)| (good(&rules, id), units));
        demand.provide(&rules, &wood.to_vec());
        let buildings = buildings
            .iter()
            .map(|groups| ("monastery", PLENTY, *groups));
        stand(&rules, &mut demand, &buildings.collect::<Vec<Of>>());
        cured(&rules, &demand)
    };
    let cure: &[&str] = &[CURING, SALT];
    let places: [&[&[&[&str]]]; 5] = [
        &[&[&[FISHING], cure]],
        &[&[&[FISHING], &[FISHING], cure]],
        &[&[&[FISHING], cure, &[FISHING]]],
        &[&[&[FISHING]], &[&[FISHING], cure]],
        &[&[&[FISHING], cure], &[&[FISHING]]],
    ];
    for buildings in places {
        assert_eq!(bounded(6, 10_000, buildings), 2940);
    }
    // 404 loads beside the homes' one: 404,000 less 1,000 and the salt level's 391,680 are 11,320 thousandths, six for each pound.
    assert_eq!(bounded(404, 0, places[0]), 11_320 / 6);
}

#[test]
fn a_second_fishing_level_keeps_its_fresh_credit_when_the_wood_is_gone() {
    let rules = fishers(26_000);
    let catch: &[(&str, u128)] = &[("white_fish", 26_000)];
    let mut demand = without_wood(&rules, LABOURERS, START, 190 * 2400 * 5);
    let wood = [("hardwood", 4), ("peat", 10_000)];
    let wood = wood.map(|(id, units)| (good(&rules, id), units));
    demand.provide(&rules, &wood.to_vec());
    let groups: &[&[&str]] = &[&[FISHING], &[CURING, SALT]];
    stand(&rules, &mut demand, &[("monastery", catch, groups)]);
    assert_eq!(cured(&rules, &demand), 940);
    let monastery = kind(&rules, "monastery");
    let more = together(&rules, monastery, &[FISHING], catch);
    assert!(demand.score(&rules, monastery, &more) > 0);
    demand.place(&rules, monastery, &more);
    assert_eq!(cured(&rules, &demand), 940);
}

#[test]
fn a_keeping_level_is_no_order_no_fallback_and_no_larger_level() {
    let rules = fishers(1_000_000);
    let quality = FarmlandQuality::uniform(1000);
    // Calories met: only the empty orders are left, and salt fills one.
    let mut met = place(&rules, LABOURERS, START, 0);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut met);
    house.take(&mut met, &[FISHING], PLENTY);
    assert_eq!(house.next(&met), Some(vec![SALT]));
    let (mut kept, _) = house.offers(&met);
    kept.retain(|option| option.keeps.is_some());
    assert_eq!(kept.len(), 2);
    let fallback = StartDemand::fallback(&rules, house.site.building, &kept);
    assert_eq!(fallback, None);

    // The salt level needs its fuel beside the place's: one thousandth short, and it is no companion.
    let offered = |lacking: u128| {
        let mut demand = without_wood(&rules, LABOURERS, START, 190 * 2400 * 40);
        demand.provide(&rules, &vec![(good(&rules, "hardwood"), 400)]);
        let need = 400_000 - BURNT.fuel + lacking;
        (demand.need[FUEL], demand.target_need[FUEL]) = (need, need);
        let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
        house.take(&mut demand, &[FISHING], PLENTY);
        house.scores(&demand).contains_key(&vec![CURING, SALT])
    };
    assert!(offered(0));
    assert!(!offered(1));

    // Trials and refused candidates leave the place as it is.
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
    house.take(&mut demand, &[FISHING], PLENTY);
    house.take(&mut demand, &[CURING, SALT], &[]);
    let before = demand.clone();
    house.scores(&demand);
    let bare = demand.without_keeping(&rules).into_owned();
    assert!(bare.keepers(&rules, house.site.building).is_empty());
    assert!(counted(&rules, &bare) < counted(&rules, &demand));
    assert_eq!(demand, before);
    // Years of raise multiply nothing that is kept.
    demand.raise(&rules);
    assert_eq!(made(&demand), made(&before));
}

#[test]
fn fish_that_is_eaten_is_not_cured_and_food_that_keeps_stays_shut() {
    // 190 people eat all of 8,000 pounds in their months.
    let mut rules = fishers(8_000);
    rules.seasons.remove("white_fish");
    let quality = FarmlandQuality::uniform(1000);
    let mut demand = place(&rules, LABOURERS, START, 190 * 2400 * 40);
    let mut house = Site1::only(&rules, &quality, "monastery", 20, &mut demand);
    house.take(&mut demand, &[FISHING], &[("white_fish", 8_000)]);
    assert_eq!(house.next(&demand), Some(vec![FISHING]));

    let mut shipped = self::rules();
    // A field that needs no ground here.
    for method in shipped
        .buildings
        .iter_mut()
        .flat_map(|kind| &mut kind.methods)
    {
        if method.id == "mixed_farming" {
            method.resource = "none".to_owned();
        }
    }
    let mut demand = place(&shipped, &[("peasant", 190)], START, 190 * 2400 * 40);
    let mut farm = Site1::only(&shipped, &quality, "farm", 20, &mut demand);
    farm.take(&mut demand, &["mixed_farming"], &[("barley", 150)]);
    let (options, _) = farm.offers(&demand);
    let names = options.iter().flat_map(|option| farm.names(option));
    let names = names.collect::<Vec<_>>();
    let shut = [
        "brewing",
        "mead_making",
        "butter_making",
        "cheese_making",
        "meat_salting",
    ];
    assert!(shut.iter().all(|shut| !names.contains(shut)), "{names:?}");
}

#[test]
fn the_herds_never_see_a_keeping_level_and_the_end_is_the_final_levels() {
    let rules = rules();
    let farm = kind(&rules, "farm");
    let catch: &[(&str, u128)] = &[("white_fish", 40_000)];
    let mut demand = place(&rules, &[("peasant", 40)], START, 0);
    stand(&rules, &mut demand, &[("farm", catch, ALL)]);
    let even = demand.shared_evenly(&rules);
    assert!(even.keepers(&rules, farm).is_empty());

    // A river fishing level is given up for the shearers: what stays is the year of the levels that stay.
    let sea = ("white_fish".to_owned(), 40_000);
    let ended = |demand: &mut StartDemand, before: &BTreeMap<String, u64>| {
        let mut levels = Levels::default();
        for (number, id) in [FISHING, SALT, CURING, "shearing"].into_iter().enumerate() {
            let record = opening_level(number, index(farm, id), None, BTreeMap::new());
            let hands = crew(&mut None, &farm.methods[index(farm, id)], None);
            levels.push(record.unwrap(), hands);
        }
        let now = BTreeMap::from([sea.clone()]);
        demand.end_building(&rules, farm, &levels, (before, &now));
    };
    let mut plain = demand.clone();
    ended(&mut plain, &BTreeMap::from([sea.clone()]));
    let river: &[(&str, u128)] = &[("freshwater_fish", 30_000)];
    let level = together(&rules, farm, &["river_fishing"], river);
    demand.place(&rules, farm, &level);
    assert!(cured(&rules, &demand) > cured(&rules, &plain));
    let river = ("freshwater_fish".to_owned(), 30_000);
    ended(&mut demand, &BTreeMap::from([sea.clone(), river]));
    assert!(cured(&rules, &demand) > 0);
    assert_eq!(made(&demand), made(&plain));
    assert_eq!(counted(&rules, &demand), counted(&rules, &plain));
    let mut output = BTreeMap::from([sea.clone()]);
    assert!(demand.keep_in_output(&rules, 0, &mut output).is_empty());
    let used = taken(&rules, &demand, "white_fish")
        .into_iter()
        .sum::<u128>();
    assert!(u128::from(40_000 - output["white_fish"]).abs_diff(used) <= 12);
    assert_eq!(u128::from(output["cured_fish"]), cured(&rules, &demand));
}

#[test]
fn the_stores_add_up_to_the_place_when_a_building_is_counted_anew() {
    const JUNE: usize = 5;
    let rules = rules();
    let farm = kind(&rules, "farm");
    let milk = |units| BTreeMap::from([("cow_milk".to_owned(), units)]);
    // Two farms, each with these milkings, and a curer in the second.
    let of = |first: &[u128], second: u128| {
        let mut demand = place(&rules, &[("peasant", 40)], START, 0);
        let catch: &[(&str, u128)] = &[("white_fish", 40_000)];
        stand(
            &rules,
            &mut demand,
            &[("farm", &[], &[]), ("farm", catch, ALL)],
        );
        for (building, milkings) in [first, &[second]].into_iter().enumerate() {
            demand.turn_to(building);
            for units in milkings {
                let level = together(&rules, farm, &["milking"], &[("cow_milk", *units)]);
                demand.place(&rules, farm, &level);
            }
        }
        demand
    };
    let months = |demand: &StartDemand| {
        let position = position(&rules, demand, "cow_milk");
        let place = demand.nourishment.as_ref().unwrap().food.fresh[position];
        let stores = &demand.keeping.as_ref().unwrap().standing;
        let stores = [stores[0].fresh[position], stores[1].fresh[position]];
        for (month, units) in place.into_iter().enumerate() {
            assert_eq!(units, stores[0][month] + stores[1][month], "{month}");
        }
        (place, stores)
    };
    let count_anew = |demand: &mut StartDemand, milkings: usize, before, now| {
        let mut levels = Levels::default();
        for number in 0..milkings {
            let method = index(farm, "milking");
            let record = opening_level(number, method, None, BTreeMap::new());
            levels.push(
                record.unwrap(),
                crew(&mut None, &farm.methods[method], None),
            );
        }
        demand.turn_to(0);
        demand.end_building(&rules, farm, &levels, (&milk(before), &milk(now)));
    };
    let mut demand = of(&[1010, 1010], 1000);
    // Each milking is cut to whole units by itself: 151 and 151, beside 150.
    let (place, stores) = months(&demand);
    assert_eq!((place[JUNE], stores[0][JUNE]), (452, 302));
    // The two together are 303, however often they are counted.
    for _ in 0..2 {
        count_anew(&mut demand, 2, 2020, 2020);
        assert_eq!(months(&demand), months(&of(&[2020], 1000)));
        assert_eq!(months(&demand).0[JUNE], 453);
    }
    // One milking loses its people, and then the other.
    count_anew(&mut demand, 1, 2020, 1010);
    assert_eq!(months(&demand), months(&of(&[1010], 1000)));
    assert_eq!(made(&demand), made(&of(&[1010], 1000)));
    count_anew(&mut demand, 0, 1010, 0);
    assert_eq!(months(&demand), months(&of(&[], 1000)));
    assert_eq!(made(&demand), made(&of(&[], 1000)));
}
