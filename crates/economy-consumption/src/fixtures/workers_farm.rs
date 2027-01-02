//! A farm that one home owns and another works for wages (CK-796).

use crate::{PlaceState, Rules};
use ck_economy::contracts::{ContractBook, PlaceEstateLocks};
use ck_economy::fixtures::workers_farm::{FOODS, HANDS, MORE_HANDS, OATS, OWNERS, at, method};
use ck_economy::fixtures::{
    add_building, enrich, flatten_pasture, good, own, place, prepare_test_people, shipped,
    sync_levels,
};
use ck_economy::internal::consumption_tests::building_rows;
use ck_economy_production::daily_production;
use ck_economy_production::internal::consumption::workers_part::Crew;
use ck_economy_production::internal::consumption::workers_part::{PartDay, raw_growth};
use ck_economy_production::internal::consumption_tests::stock_receipts;
use ck_economy_production::internal::workers_part::begin_day;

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

    /// The store has room for this many units of a food and for the other foods besides.
    pub fn room(&mut self, id: &str, units: u64) {
        let good = self.good(id);
        let farm = &self.place.buildings[0];
        let capacity = ck_economy::receipt_capacity_ml(&self.rules, farm).unwrap();
        let volume = u64::try_from(capacity).unwrap() / (units + 1) + 1;
        self.rules.goods[good].volume_ml = volume;
        let room = stock_receipts::own_make_accepts(&self.rules, farm, &farm.stock, good, 1_000);
        assert_eq!(room.unwrap(), units);
    }

    /// The next reckoning, as the day begins.
    pub fn reckon(&mut self) {
        let prices = self.place.prices_milli.clone();
        let day = at(6, 7, 12);
        begin_day(&self.rules, &mut self.place, &self.book, &prices, day).unwrap();
    }

    pub fn drawn(&self, pop: usize) -> u64 {
        let drawn = &self.place.buildings[0].workers_part.drawn;
        drawn
            .get(&u32::try_from(pop).unwrap())
            .copied()
            .unwrap_or(0)
    }

    pub fn balance(&self, pop: usize) -> u64 {
        let crew = Crew::of(&self.place, 0, at(6, 6, 18)).unwrap();
        crew.map_or(0, |crew| crew.balances[pop])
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
            estate: &building_rows(&holds, 0, self.rules.goods.len()).unwrap(),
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

/// The spec's two receipts of one day: ten oats and ten of forty fish count 2 and 8 against a balance of 10.
pub fn two_receipts() -> Farm {
    let mut farm = Farm::new(&[("oats", 500), ("fish", 500)], &["mixed_farming"], &[]);
    farm.room("oats", 10);
    farm.owes(HANDS, 25);
    assert_eq!(farm.makes("oats", 100), 85);
    assert_eq!((farm.store("oats"), farm.part("oats")), (10, 10));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (15, 15));
    assert_eq!(farm.balance(HANDS), 10);
    assert_eq!(farm.makes("white_fish", 100), 100);
    assert_eq!((farm.part("oats"), farm.part("white_fish")), (2, 8));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (15, 15));
    farm
}
