//! The end of a served term at the game's own noon: a fief that stays, goes back or is kept (CK-708).

use super::*;
use crate::{
    contracts::{FoodReference, LimitWindow, TermCarry, TermItem},
    security::{Modifier, ModifierSource, Snapshot},
};

const CLIENT: usize = 0;
const LORD: usize = 1;
const OTHER: usize = 2;
const FARM: usize = 1;
/// One head is worth 60 price units; at the saved reference that is 1,000 kcal a person for 80 people.
const HEAD_MILLI: u64 = 60_000;
const BARLEY_MILLI: u64 = 5_000;
const WOOL_MILLI: u64 = 2_000;

/// What a term-end fixture varies.
#[derive(Clone, Copy)]
struct Case {
    kind: &'static str,
    people: u64,
    /// Cattle in the client's herd.
    herd: u64,
    /// Kilocalories a person, for 80 people, given over the term with the last render.
    given: u128,
    credit: u16,
    /// Barley left unpaid before the noon, and the barley the client holds.
    arrears: u64,
    barley: u64,
}

const FREE: Case = Case {
    kind: "free_clientship",
    people: 80,
    herd: 18,
    given: 18_000,
    credit: 400,
    arrears: 0,
    barley: 12,
};

const BASE: Case = Case {
    kind: "base_clientship",
    given: 36_000,
    ..FREE
};

struct World {
    rules: Rules,
    state: EconomyState,
    /// The contract whose last render falls due today.
    number: u64,
    cattle: usize,
}

fn today() -> Date {
    date(768, 11, 1)
}

fn protected(number: u64, protection: i32, strength: i32) -> Vec<Modifier> {
    vec![
        Modifier {
            source: ModifierSource::Protection {
                contract: number,
                kind: "free_clientship".to_owned(),
                protector: ck_sim::pop_id(2),
            },
            amount_pm: protection,
        },
        Modifier {
            source: ModifierSource::ProtectorStrength {
                contract: number,
                protector: ck_sim::pop_id(2),
                status_pm: 800,
            },
            amount_pm: strength,
        },
    ]
}

impl World {
    /// A contract of fief 18 whose last of 84 renders, 12 barley worth one head, falls due today.
    fn new(case: Case) -> Self {
        Self::with_rules(fixtures::shipped(), case)
    }

    fn with_rules(rules: Rules, case: Case) -> Self {
        let cattle = species_index(&rules, "cattle");
        let mut state =
            obligations::clientship_world(&rules, "mumu", "mumu", case.people, 0, case.credit);
        let place = &mut state.places[0];
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        for (good, price) in [
            ("cattle", HEAD_MILLI),
            ("barley", BARLEY_MILLI),
            ("wool", WOOL_MILLI),
            ("beef", 1_000),
            ("pork", 1_000),
            ("cow_milk", 1_000),
        ] {
            let index = good_index(&rules, good);
            place.prices_milli[index] = price;
            place.market.0.remove(&u32::try_from(index).unwrap());
            place.market.enter(u32::try_from(index).unwrap(), price);
        }
        place.month_food_reference = Some(FoodReference {
            price_milli: 3_000,
            kcal: 4_000,
        });
        place.buildings[FARM].herds[cattle] = case.herd;
        place.pops[CLIENT].stock[good_index(&rules, "barley")] = case.barley;
        let mut world = Self {
            rules,
            state,
            number: 0,
            cattle,
        };
        world.number = world.add_ending(CLIENT, case);
        world.sample(CLIENT, 600, protected(world.number, 150, 80));
        world
    }

    fn kind(&self, id: &str) -> &contracts::ContractKind {
        self.rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == id)
            .unwrap()
    }

    fn herd_resource(&self) -> Resource {
        Resource::Herd(u32::try_from(self.cattle).unwrap())
    }

    fn barley(&self) -> Resource {
        Resource::Good(u32::try_from(good_index(&self.rules, "barley")).unwrap())
    }

    /// Put a contract of `client` in the book that has one render left, due today.
    fn add_ending(&mut self, client: usize, case: Case) -> u64 {
        let made = date(761, 11, 1);
        let place = &self.state.places[0];
        let mut contract = clientship::build_clientship_contract(
            &self.rules,
            place,
            self.kind(case.kind),
            [place.pops[LORD].id, place.pops[client].id],
            &[crate::animal_lots::AnimalLot::counted(18)],
            made,
            true,
        )
        .unwrap();
        let rate = u128::from(contract.directions[1].rate_pm);
        contract.directions[1].term = OrderedBundle::new(vec![BundleItem {
            resource: self.barley(),
            value: TermItem {
                base_millionths: 12 * 1_000 * 1_000_000 / rate,
                arrears: case.arrears,
                carry: TermCarry::default(),
            },
        }])
        .unwrap();
        while contract.schedule.next_due_date() != Some(today()) {
            let due = contract.schedule.next_due_date().unwrap();
            assert_eq!(contract.schedule.take_due(due), Ok(Some(false)));
        }
        contract.directions[1].term_due_once = true;
        // The last render, when it is paid, is worth 1,000 kcal a person of what the case names.
        let last = if case.barley == 0 { 0 } else { 1_000 };
        contract.directions[1].given_value = (case.given - last) * 60_000_000;
        self.state.contracts.insert(contract).unwrap()
    }

    fn sample(&mut self, pop: usize, wanted: u16, modifiers: Vec<Modifier>) {
        let sample = Snapshot::from_modifiers(wanted, modifiers);
        let pop = &mut self.state.places[0].pops[pop];
        pop.consumption.security_pm = sample.security_pm;
        pop.consumption.security = Some(sample);
    }

    /// A second peasant household of 80, owning half of the farm or a farm of its own.
    fn add_household(&mut self, shares_farm: bool) {
        let place = &mut self.state.places[0];
        let mut pop = place.pops[CLIENT].clone();
        pop.id = ck_sim::pop_id(3);
        pop.stock.fill(0);
        for building in &mut place.buildings {
            building.employment.push(Employment::default());
        }
        if shares_farm {
            place.buildings[FARM].employment[OTHER] =
                place.buildings[FARM].employment[CLIENT].clone();
        } else {
            let mut farm = place.buildings[FARM].clone();
            farm.employment.swap(CLIENT, OTHER);
            farm.herds[self.cattle] = 0;
            place.buildings.push(farm);
        }
        pop.employment = place
            .buildings
            .iter()
            .map(|building| building.employment[OTHER].clone())
            .collect();
        place.pops.push(pop);
        if !shares_farm {
            place.pops[CLIENT].employment.push(Employment::default());
            place.pops[LORD].employment.push(Employment::default());
        }
        self.state.next_pop_serial = 4;
        self.state
            .contracts
            .credit
            .insert(ck_sim::pop_id(3), Credit::new(400).unwrap());
    }

    fn noon(&mut self, day: Date) {
        self.noon_near(day, &BTreeMap::new());
    }

    fn noon_near(&mut self, day: Date, nearby: &BTreeMap<String, Vec<NearbyPlace>>) {
        let now = GameTime::from_date(day).unwrap().hours();
        contracts::run_noon_stage(&self.rules, &mut self.state, day, nearby, now).unwrap();
    }

    fn id(&self, pop: usize) -> u64 {
        self.state.places[0].pops[pop].id
    }

    fn herd(&self, building: usize) -> u64 {
        self.state.places[0].buildings[building].herds[self.cattle]
    }

    /// Live cattle of the lord: his herd and what waits for room.
    fn lords_cattle(&self) -> u64 {
        self.herd(0)
            + self.state.places[0]
                .trade
                .jobs
                .iter()
                .map(|job| job.animals[self.cattle])
                .sum::<u64>()
    }

    fn credit(&self, pop: usize) -> u16 {
        self.state.contracts.credit[&self.id(pop)].value()
    }

    fn short(&self, pop: usize) -> bool {
        self.state
            .contracts
            .years
            .get(&self.id(pop))
            .is_some_and(|year| year.short)
    }

    /// The pop's one clientship as client, if any.
    fn clientship(&self, pop: usize) -> Option<&Contract> {
        let mut found = self
            .state
            .contracts
            .records
            .values()
            .filter(|record| record.kind != "loan" && record.parties[1] == self.id(pop));
        let first = found.next();
        assert!(found.next().is_none(), "one clientship for a household");
        first
    }

    fn loans(&self) -> Vec<&Contract> {
        self.state
            .contracts
            .records
            .values()
            .filter(|record| record.kind == "loan")
            .collect()
    }

    /// The old record is gone and a fresh one stands for `heads`, priced today.
    fn assert_renewed(&self, pop: usize, old: u64, heads: u64) {
        assert!(!self.state.contracts.records.contains_key(&old));
        let record = self.clientship(pop).expect("renewed");
        let kind = self.kind(&record.kind);
        assert_ne!(record.number, old);
        assert_eq!(record.parties, [self.id(LORD), self.id(pop)]);
        assert_eq!(record.start, GameTime::from_date(today()).unwrap().hours());
        assert_eq!(record.schedule.periods_paid(), 0);
        assert_eq!(record.schedule.next_due_date(), Some(date(768, 12, 1)));
        let herd = self.herd_resource();
        assert_eq!(record.directions[0].initial[&herd], heads);
        assert_eq!(record.directions[1].final_payment[&herd], heads);
        assert_eq!(record.directions[1].given_value, 0);
        assert!(!record.directions[1].term_due_once);
        assert_eq!(
            record.directions[1].term,
            build_render_bundle(&self.rules, &self.state.places[0], kind, heads, true).unwrap()
        );
    }

    /// The contract ended by the plain close or by its term, and nobody sought a lord.
    fn assert_ended(&self, pop: usize) {
        assert!(!self.state.contracts.records.contains_key(&self.number));
        assert!(self.clientship(pop).is_none());
    }

    fn assert_loan(&self, resource: Resource, units: u64) {
        let loans = self.loans();
        assert_eq!(loans.len(), 1);
        assert_eq!(loans[0].parties, [self.id(LORD), self.id(CLIENT)]);
        let principal: Vec<_> = loans[0].directions[0]
            .principal
            .iter()
            .map(|item| (item.resource, item.value.millionths))
            .collect();
        assert_eq!(principal, [(resource, u128::from(units) * 1_000_000)]);
    }
}

#[test]
fn a_free_fief_is_renewed_where_it_stands_while_the_lord_gives_another_a_new_one() {
    let mut world = World::new(FREE);
    world.add_household(false);
    world.sample(OTHER, 600, Vec::new());
    let line = {
        let demesne = &world.state.places[0].buildings[0];
        let most = crate::herd_maximums(&world.rules, demesne).unwrap()[world.cattle].unwrap();
        crate::herd_standard_level(&world.rules, most)
    };
    world.state.places[0].buildings[0].herds[world.cattle] = line + 4;
    let old = world.number;
    world.noon(today());

    world.assert_renewed(CLIENT, old, 18);
    assert_eq!(world.credit(CLIENT), 410);
    assert!(!world.short(CLIENT));
    assert!(world.loans().is_empty());
    assert_eq!(world.herd(FARM), 18);
    // The lord's four spare heads go to the other household, and to nobody else.
    assert_eq!(world.herd(0), line);
    assert_eq!(world.herd(2), 4);
    assert_eq!(
        world.clientship(OTHER).unwrap().directions[1].final_payment[&world.herd_resource()],
        4
    );
    let count = |pop: usize| {
        world
            .state
            .contracts
            .matched_count(world.id(pop), "fief", LimitWindow::Month, today())
            .unwrap()
    };
    assert_eq!((count(CLIENT), count(LORD), count(OTHER)), (0, 1, 1));
}

#[test]
fn renewal_asks_for_security_without_the_contract() {
    let elsewhere = Modifier {
        source: ModifierSource::Retinue,
        amount_pm: 350,
    };
    for (wanted, strength, other, saved, renewed) in [
        (600, 100, None, 750, true),
        // Capped at 1,000 from 1,100: without the contract 850, not 750.
        (800, 100, Some(elsewhere), 1_000, false),
        (500, 0, None, 650, false),
        (501, 0, None, 650, true),
        (600, 100, Some(violence()), 550, true),
    ] {
        let mut world = World::new(Case { herd: 21, ..FREE });
        let old = world.number;
        let mut modifiers = protected(old, 150, strength);
        modifiers.extend(other);
        world.sample(CLIENT, wanted, modifiers);
        let sample = world.state.places[0].pops[CLIENT]
            .consumption
            .security
            .clone();
        assert_eq!(sample.as_ref().unwrap().security_pm, saved);
        world.noon(today());
        assert_eq!(world.credit(CLIENT), 410);
        if renewed {
            world.assert_renewed(CLIENT, old, 18);
            assert_eq!((world.herd(FARM), world.lords_cattle()), (21, 0));
        } else {
            world.assert_ended(CLIENT);
            assert_eq!((world.herd(FARM), world.lords_cattle()), (3, 18));
        }
        assert_eq!(
            world.state.places[0].pops[CLIENT].consumption.security, sample,
            "the saved sample stays"
        );
    }

    // Another protecting contract takes the place of the one that ends: 500 + 150 is enough for 600.
    let mut world = World::new(FREE);
    let other = world
        .state
        .contracts
        .insert(Contract {
            kind: "free_clientship".to_owned(),
            parties: [world.id(LORD), world.id(CLIENT)],
            start: GameTime::from_date(date(766, 3, 1)).unwrap().hours(),
            number: 0,
            schedule: {
                let mut schedule =
                    Schedule::new(date(766, 3, 1), Period::Monthly, Some(84)).unwrap();
                while schedule.next_due_date() < Some(date(768, 12, 1)) {
                    let due = schedule.next_due_date().unwrap();
                    schedule.take_due(due).unwrap();
                }
                schedule
            },
            directions: Vec::new(),
        })
        .unwrap();
    world.noon(today());
    assert_eq!(world.clientship(CLIENT).unwrap().number, other);
    assert_eq!(world.herd(FARM), 0);

    // A lord without people, and a household without a sample: not renewed.
    let mut world = World::new(FREE);
    set_pop_people(&mut world.state.places[0].pops[LORD], 0, 0);
    world.noon(today());
    world.assert_ended(CLIENT);
    let mut world = World::new(FREE);
    world.state.places[0].pops[CLIENT].consumption.security = None;
    world.noon(today());
    world.assert_ended(CLIENT);
}

#[test]
fn renewal_asks_for_credit_after_the_old_contract_is_settled() {
    let rich = Case {
        given: 54_000,
        ..FREE
    };
    let mut world = World::new(Case {
        credit: 280,
        ..rich
    });
    let old = world.number;
    world.noon(today());
    assert_eq!(world.credit(CLIENT), 300);
    world.assert_renewed(CLIENT, old, 18);
    assert_eq!(world.herd(FARM), 18);

    let mut world = World::new(Case {
        credit: 279,
        ..rich
    });
    world.noon(today());
    assert_eq!(world.credit(CLIENT), 299);
    world.assert_ended(CLIENT);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (0, 18));
}

#[test]
fn renewal_with_heads_missing_takes_other_goods_then_books_a_loan() {
    // Ninety wool pay the three missing heads.
    let mut world = World::new(Case { herd: 15, ..FREE });
    let wool = good_index(&world.rules, "wool");
    world.state.places[0].pops[CLIENT].stock[wool] = 100;
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 15);
    assert_eq!(world.state.places[0].pops[CLIENT].stock[wool], 10);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (15, 0));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (410, false));
    assert!(world.loans().is_empty());

    // With nothing else the three heads become a loan.
    let mut world = World::new(Case { herd: 15, ..FREE });
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 15);
    world.assert_loan(world.herd_resource(), 3);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (15, 0));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (384, true));

    // The same loss leaves too little credit: the fifteen go back and the loan and the loss stand once.
    let mut world = World::new(Case {
        herd: 15,
        credit: 310,
        ..FREE
    });
    world.noon(today());
    world.assert_ended(CLIENT);
    world.assert_loan(world.herd_resource(), 3);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (0, 15));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (294, true));

    // No cattle at all: nothing to carry.
    let mut world = World::new(Case { herd: 0, ..FREE });
    world.noon(today());
    world.assert_ended(CLIENT);
    world.assert_loan(world.herd_resource(), 18);
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (300, true));
}

#[test]
fn renewal_with_barley_unpaid_never_draws_the_heads_that_stay() {
    let unpaid = Case {
        arrears: 12,
        barley: 0,
        ..FREE
    };
    let mut world = World::new(unpaid);
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 18);
    world.assert_loan(world.barley(), 24);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (18, 0));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (340, true));

    let mut world = World::new(Case {
        herd: 21,
        given: 6_000,
        ..unpaid
    });
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 18);
    assert!(world.loans().is_empty());
    assert_eq!((world.herd(FARM), world.lords_cattle()), (19, 2));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (357, true));
}

#[test]
fn a_smaller_household_carries_less_and_a_shared_herd_carries_both_fiefs() {
    let mut world = World::new(Case { people: 30, ..FREE });
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 15);
    assert_eq!((world.herd(FARM), world.lords_cattle()), (15, 3));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (420, false));

    let mut world = World::new(Case { herd: 36, ..FREE });
    world.add_household(true);
    let barley = good_index(&world.rules, "barley");
    world.state.places[0].pops[OTHER].stock[barley] = 12;
    let first = world.number;
    let second = world.add_ending(OTHER, FREE);
    world.sample(OTHER, 600, protected(second, 150, 80));
    world.noon(today());
    world.assert_renewed(CLIENT, first, 18);
    world.assert_renewed(OTHER, second, 18);
    assert_eq!((world.credit(CLIENT), world.credit(OTHER)), (410, 410));
    assert_eq!((world.herd(FARM), world.lords_cattle()), (36, 0));
}

fn violence() -> Modifier {
    Modifier {
        source: ModifierSource::Violence,
        amount_pm: -200,
    }
}

fn base_sample(world: &mut World) {
    let mut modifiers = protected(world.number, 250, 0);
    modifiers.push(violence());
    world.sample(CLIENT, 600, modifiers);
}

#[test]
fn a_base_fief_stays_with_the_farm_and_the_household_seeks_again_next_month() {
    let ended = |mut world: World| {
        base_sample(&mut world);
        world.state.places[0].buildings[0].herds[world.cattle] = 25;
        let lord = world.lords_cattle();
        world.noon(today());
        world.assert_ended(CLIENT);
        assert!(world.loans().is_empty());
        assert_eq!((world.herd(FARM), world.lords_cattle()), (18, lord));
        assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (410, false));

        // The next first, sampled without the contract, it takes what the lord can spare.
        world.sample(CLIENT, 600, vec![violence()]);
        world.noon(date(768, 12, 1));
        let fief =
            world.clientship(CLIENT).unwrap().directions[1].final_payment[&world.herd_resource()];
        assert!(fief > 0);
        assert_eq!(world.herd(FARM), 18 + fief);
        assert_eq!(world.lords_cattle(), lord - fief);
    };
    ended(World::new(BASE));

    // Loaded from a saved game before its term.
    let mut world = World::new(BASE);
    world.state.contracts =
        ContractBook::from_bytes(&world.state.contracts.to_bytes().unwrap()).unwrap();
    ended(world);

    // Made in play: the match writes the record, and its term runs to today.
    let mut world = World::new(BASE);
    let ending = world.state.contracts.records.remove(&world.number).unwrap();
    world.sample(CLIENT, 600, vec![violence()]);
    let stock = world.state.places[0].pops[CLIENT].stock.clone();
    world.state.places[0].buildings[0].herds[world.cattle] = 25;
    world.state.places[0].buildings[FARM].herds[world.cattle] = 0;
    world.noon(date(761, 11, 1));
    let made = world.clientship(CLIENT).unwrap().number;
    let record = world.state.contracts.records.get_mut(&made).unwrap();
    assert_eq!(record.kind, "base_clientship");
    record.schedule = ending.schedule;
    record.directions[1].term = ending.directions[1].term.clone();
    record.directions[1].given_value = ending.directions[1].given_value;
    record.directions[1].term_due_once = true;
    world.number = made;
    world.state.places[0].pops[CLIENT].stock = stock;
    world.state.places[0].buildings[FARM].herds[world.cattle] = 18;
    ended(world);
}

#[test]
fn a_base_fief_that_stays_may_pay_the_render_still_owed() {
    let mut world = World::new(Case {
        given: 34_000,
        arrears: 12,
        barley: 0,
        ..BASE
    });
    base_sample(&mut world);
    world.noon(today());
    world.assert_ended(CLIENT);
    assert!(world.loans().is_empty());
    assert_eq!((world.herd(FARM), world.lords_cattle()), (16, 2));
    assert_eq!((world.credit(CLIENT), world.short(CLIENT)), (360, true));
}

#[test]
fn forced_ends_and_estates_come_before_the_term_and_stay_as_they_were() {
    let nearby = BTreeMap::from([("seat", "far"), ("far", "seat")].map(|(from, to)| {
        let row = NearbyPlace {
            id: to.to_owned(),
            distance_m: 40_000,
        };
        (from.to_owned(), vec![row])
    }));
    let moved = |world: &mut World, pop: usize| {
        let locations = BTreeMap::from([
            (world.id(CLIENT), "seat".to_owned()),
            (world.id(LORD), "seat".to_owned()),
        ]);
        let id = world.id(pop);
        world
            .state
            .contracts
            .note_movement(id, ck_sim::pop_id(99), "far", &locations)
            .unwrap();
    };
    for case in [FREE, BASE] {
        let barley = good_index(&fixtures::shipped(), "barley");
        // The client's side, a year before the term and on its last due day: the whole fief goes back.
        for day in [date(767, 11, 1), today()] {
            let mut world = World::new(case);
            if day != today() {
                let made = date(760, 11, 1);
                let mut schedule = Schedule::new(made, Period::Monthly, Some(96)).unwrap();
                while schedule.next_due_date() != Some(day) {
                    let due = schedule.next_due_date().unwrap();
                    schedule.take_due(due).unwrap();
                }
                let number = world.number;
                let record = world.state.contracts.records.get_mut(&number).unwrap();
                record.start = GameTime::from_date(made).unwrap().hours();
                record.schedule = schedule;
            }
            moved(&mut world, CLIENT);
            world.noon_near(day, &nearby);
            assert!(!world.state.contracts.records.contains_key(&world.number));
            assert_eq!((world.herd(FARM), world.lords_cattle()), (0, 18));
            assert_eq!(
                world.state.places[0].pops[CLIENT].stock[barley], 12,
                "the render of the day is not asked"
            );
        }
        // The lord's side: the record goes and the farm keeps the cattle.
        let mut world = World::new(case);
        moved(&mut world, LORD);
        world.noon_near(today(), &nearby);
        world_forfeited(&world, barley);
        // A client that died out on the last due day is settled from its estate.
        let mut world = World::new(case);
        let place = world.state.places[0].clone();
        world
            .state
            .contracts
            .capture_estate(&place, CLIENT)
            .unwrap();
        set_pop_people(&mut world.state.places[0].pops[CLIENT], 0, 0);
        world.noon(today());
        assert!(world.state.contracts.records.is_empty());
        assert!(world.state.contracts.estates.is_empty());
        assert_eq!((world.herd(FARM), world.lords_cattle()), (0, 18));
    }
}

fn world_forfeited(world: &World, barley: usize) {
    assert!(!world.state.contracts.records.contains_key(&world.number));
    assert!(world.loans().is_empty());
    assert_eq!((world.herd(FARM), world.lords_cattle()), (18, 0));
    assert_eq!(world.credit(CLIENT), 400);
    assert_eq!(world.state.places[0].pops[CLIENT].stock[barley], 12);
}

#[test]
fn the_kinds_own_value_decides_and_a_fief_kind_must_say_it() {
    let turned = |kind: &str| {
        let mut rules = fixtures::shipped();
        let kind = rules
            .contract_kinds
            .iter_mut()
            .find(|item| item.id == kind)
            .unwrap();
        kind.fief_returned = kind.fief_returned.map(|returned| !returned);
        rules
    };
    let mut world = World::with_rules(
        turned("base_clientship"),
        Case {
            given: 18_000,
            ..BASE
        },
    );
    let old = world.number;
    world.noon(today());
    world.assert_renewed(CLIENT, old, 18);
    assert_eq!((world.credit(CLIENT), world.herd(FARM)), (410, 18));

    let mut world = World::with_rules(
        turned("free_clientship"),
        Case {
            given: 36_000,
            ..FREE
        },
    );
    world.noon(today());
    world.assert_ended(CLIENT);
    assert_eq!((world.credit(CLIENT), world.herd(FARM)), (410, 18));

    let rules = fixtures::shipped();
    for kind in &rules.contract_kinds {
        assert_eq!(kind.invalid(), None);
        let mut wrong = kind.clone();
        wrong.fief_returned = if kind.fief_species.is_some() {
            None
        } else {
            Some(true)
        };
        assert_eq!(
            wrong.invalid().map(|(field, _)| field),
            Some("fief_returned")
        );
    }
}
