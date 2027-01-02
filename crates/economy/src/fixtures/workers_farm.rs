//! A farm that one home owns and another works for wages (CK-796).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use ck_sim::Date;

use crate::{
    PlaceState, Rules,
    contracts::{ContractBook, PlaceEstateLocks},
    daily_production,
    fixtures::{
        add_building, enrich, flatten_pasture, good, own, place, prepare_test_people, shipped,
        sync_levels,
    },
    workers_part::{PartDay, raw_growth},
};

/// Everyone eats oats.
pub const OATS: &[(&str, u16)] = &[("oats", 1000)];
pub const OWNERS: usize = 0;
pub const HANDS: usize = 1;
pub const MORE_HANDS: usize = 2;

const FOODS: [&str; 6] = [
    "oats",
    "cow_milk",
    "white_fish",
    "butter",
    "buttermilk",
    "ale",
];

pub fn at(month: u8, day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour,
    }
}

pub fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

/// A farm that a home of ten peasants owns, and where a home of ten labourers works for wages. 400 thousandths of its food are the
/// labourers'. Every good costs 1, every nutrient is in the oats, and the homes have room for any amount of these foods.
pub struct Farm {
    pub rules: Rules,
    pub place: PlaceState,
    pub book: ContractBook,
}

impl Farm {
    pub fn new(diet: &[(&str, u16)], levels: &[&str], stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        flatten_pasture(&mut rules);
        enrich(&mut rules, "oats");
        for kind in ["peasant", "labourer"] {
            let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
            rules.diet_profiles.insert(kind.into(), diet.collect());
        }
        for id in FOODS {
            let good = good(&rules, id);
            rules.goods[good].volume_ml = 1;
            rules.goods[good].pop_limit_milli = 1_000_000_000;
        }
        for kind in &mut rules.buildings {
            kind.labour_share_pm = 400;
        }
        let mut place = place(&rules, 3);
        for (pop, kind) in place
            .pops
            .iter_mut()
            .zip(["peasant", "labourer", "labourer"])
        {
            pop.kind = kind.into();
            (pop.workers, pop.dependents) = (10, 0);
        }
        (
            place.pops[MORE_HANDS].workers,
            place.pops[MORE_HANDS].dependents,
        ) = (0, 0);
        let farm = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, farm, OWNERS, 1);
        let building = &mut place.buildings[farm];
        // Without an heir all who work at a farm own it.
        building.heir = Some(0);
        building.method_levels.fill(0);
        for id in levels {
            building.method_levels[method(&rules, id)] = 1;
        }
        sync_levels(&rules, building);
        for &(id, units) in stock {
            building.stock[good(&rules, id)] = units;
        }
        prepare_test_people(&mut place);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = ck_sim::pop_id(index as u64 + 1);
        }
        place.prices_milli.fill(1);
        Self {
            rules,
            place,
            book: ContractBook::default(),
        }
    }

    pub fn good(&self, id: &str) -> usize {
        good(&self.rules, id)
    }

    pub fn key(&self, id: &str) -> u32 {
        u32::try_from(self.good(id)).unwrap()
    }

    /// The farm owes a home this much for the month so far.
    pub fn owes(&mut self, pop: usize, claim: u64) {
        let slot = u32::try_from(pop).unwrap();
        self.place.buildings[0].wage_current.insert(slot, claim);
    }

    /// Runs `with` on the farm's receipts of one hour.
    pub(crate) fn day<T>(&mut self, with: impl FnOnce(&PartDay<'_>, &mut PlaceState) -> T) -> T {
        let holds = PlaceEstateLocks::before_parts(&self.place, &self.book).unwrap();
        let day = PartDay {
            rules: &self.rules,
            prices: &self.place.prices_milli.clone(),
            date: at(6, 6, 12),
            estate: &holds.building_rows(0, self.rules.goods.len()).unwrap(),
        };
        with(&day, &mut self.place)
    }

    /// The farm makes a food of nothing with a part. Returns the units that its owners' side sent on its way, those it kept among them.
    pub fn makes(&mut self, id: &str, units: u64) -> u64 {
        let good = self.good(id);
        let mut ledger = crate::PlaceProductionLedger::new(
            &self.place.id,
            self.rules.goods.len(),
            self.rules.herd_species.len(),
        );
        self.day(|day, place| {
            let mut output = vec![0; day.rules.goods.len()];
            output[good] = units;
            let growth = raw_growth(day.rules, &place.buildings[0], &output).unwrap();
            let mut routed = 0;
            day.receive(place, 0, &output, &growth, |place, output| {
                routed = output[good];
                crate::route_daily_raw(day.rules, place, 0, output, day.date, &mut ledger)
            })
            .unwrap();
            routed
        })
    }

    pub fn store(&self, id: &str) -> u64 {
        self.place.buildings[0].stock[self.good(id)]
    }

    pub fn part(&self, id: &str) -> u64 {
        self.place.buildings[0].workers_part.counts(self.key(id))
    }

    pub fn home(&self, pop: usize, id: &str) -> u64 {
        self.place.pops[pop].stock[self.good(id)]
    }

    /// An owner or the market takes units of a food past all holds. None if they are not there.
    pub fn sells(&mut self, id: &str, units: u64) -> Option<()> {
        let (good, key) = (self.good(id), self.key(id));
        let locks = PlaceEstateLocks::snapshot(&self.place, &self.book).unwrap();
        let held = locks.building_good_split(0, key).unwrap();
        let ordinary = daily_production::DrawSource::Ordinary;
        let farm = &mut self.place.buildings[0];
        daily_production::debit_building(farm, good, units, held, ordinary)
    }
}

/// A farm whose hands are owed forty. It has made a hundred units of a food: forty are the hands', and sixty are the owners'.
pub fn made(id: &str) -> Farm {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 40);
    farm.makes(id, 100);
    assert_eq!((farm.store(id), farm.part(id)), (100, 40));
    farm
}
