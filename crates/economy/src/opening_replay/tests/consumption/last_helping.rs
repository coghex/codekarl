//! What would spoil until the next morning feeds the hungry at the last helping of the day (CK-832).
use super::super::super::stage_a::carry_goods;
use super::*;
use crate::{contracts::ContractBook, spoilage::spoil_place};

const AGE: u128 = 375_000;

struct Night {
    rules: Rules,
    case: Case,
    fish: usize,
    milk: usize,
}

impl Night {
    /// Three homes of one grown man, with these calories of oats in their pantries, and a farm that is none of theirs. Three tenths of its
    /// twenty pounds of fish spoil in a night, and half of its two gallons of milk.
    fn new(oats: [u64; 3]) -> Self {
        let mut rules = shipped();
        let [fish, milk] = ["white_fish", "cow_milk"].map(|id| good(&rules, id));
        let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
        let spoil = &mut farm.unwrap().spoil_pm;
        spoil.goods.clear();
        spoil.classes.clear();
        spoil.default_pm = 1000;
        assert_eq!(
            [fish, milk].map(|g| (rules.goods[g].kcal, rules.goods[g].spoil_ppm)),
            [(370, 300_000), (3000, 500_000)]
        );
        let diet = [("fish", 750), ("dairy", 250)].map(|(id, part)| (id.to_owned(), part));
        rules
            .diet_profiles
            .insert("peasant".into(), diet.into_iter().collect());
        let mut place = fixture(&rules, 3);
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
        }
        let farm = add_building(&rules, &mut place, "farm", 1);
        let building = &mut place.buildings[farm];
        building.stock[fish] = 20;
        building.stock[milk] = 2;
        let key = u32::try_from(fish).unwrap();
        building.recipe_state.stock_spoilage.set(key, AGE);
        let mut case = Case::new(&rules, place);
        // Five pounds of the fish are older than this month.
        case.make.kept[farm][fish] = 15;
        for (home, kcal) in case.history.pops.iter_mut().zip(oats) {
            home.food[good(&rules, "oats")].kcal = kcal;
        }
        case.ledger.opened_food_kcal[good(&rules, "oats")] = oats.iter().sum::<u64>().into();
        Self {
            rules,
            case,
            fish,
            milk,
        }
    }

    fn eat(&mut self) -> &mut Self {
        self.case.meal(&self.rules);
        self
    }

    /// The next morning of the same year.
    fn morning(&mut self) {
        let Case {
            place,
            make,
            ledger,
            ..
        } = &mut self.case;
        spoil(&self.rules, place, make, ledger);
    }

    /// What the farm holds of the fish and the milk, with the age of the fish.
    fn holds(&self, place: &PlaceState) -> (u64, u64, u128) {
        let farm = &place.buildings[0];
        let key = u32::try_from(self.fish).unwrap();
        let age = farm.recipe_state.stock_spoilage.get(key);
        (farm.stock[self.fish], farm.stock[self.milk], age)
    }
}

fn spoil(rules: &Rules, place: &mut PlaceState, make: &mut MonthMake, ledger: &mut PlaceLedger) {
    let caps = caps::CapTable::default();
    losses::spoil(rules, place, make, ledger, &mut Pantries::default(), &caps).unwrap();
}

#[test]
fn the_hungry_eat_what_spoils_and_the_store_is_none_the_worse() {
    let mut fed = Night::new([2400; 3]);
    fed.eat();
    assert_eq!(fed.holds(&fed.case.place), (20, 2, AGE));
    let mut night = Night::new([600, 0, 2400]);
    night.eat();
    let (fish, milk) = (night.fish, night.milk);

    // The second home has had nothing, so it eats 1,800 of fish and 600 of milk. The first lacks 1,800, and finds 420 of fish.
    let ledger = &night.case.ledger;
    assert_eq!(ledger.food_consumed_kcal[fish], 2220);
    assert_eq!(ledger.food_consumed_kcal[milk], 600 + 1380);
    assert_eq!(ledger.food_pantry_discarded_kcal[fish], 0);
    assert_eq!(ledger.food_pantry_discarded_kcal[milk], 1020);
    assert_eq!(ledger.opened_food_kcal[milk], 3000);
    assert_eq!(
        (ledger.household_opened[fish], ledger.household_opened[milk]),
        (6, 1)
    );
    for home in &night.case.history.pops {
        assert_eq!((home.food[fish].kcal, home.food[milk].kcal), (0, 0));
        assert_eq!(home.food[good(&night.rules, "oats")].kcal, 0);
    }
    assert_eq!(night.case.make.kept[0][fish], 14, "the older fish go first");
    assert_eq!(night.holds(&night.case.place), (14, 1, AGE - 112_500));

    // The next morning is that of the same year, of the second year, or of the first day of play.
    let evening = night.case.place.clone();
    let mut second_year = fixture(&night.rules, 3);
    add_building(&night.rules, &mut second_year, "farm", 1);
    carry_goods(&night.rules, &evening, &mut second_year);
    let mut play = evening;
    fed.morning();
    night.morning();
    let mut make = MonthMake::new(&night.rules, &second_year).unwrap();
    let mut ledger = PlaceLedger::new(&night.rules, &second_year).unwrap();
    spoil(&night.rules, &mut second_year, &mut make, &mut ledger);
    let lost = spoil_place(&night.rules, &mut play, &mut ContractBook::default()).unwrap();
    for lost in [
        &night.case.ledger.physical_loss,
        &ledger.physical_loss,
        &lost.measured,
    ] {
        assert_eq!((lost[fish], lost[milk]), (0, 0));
    }
    let left = fed.holds(&fed.case.place);
    assert_eq!(left, (14, 1, AGE));
    for place in [&night.case.place, &second_year, &play] {
        assert_eq!(night.holds(place), left);
        assert!(place.buildings[0].recipe_state.eaten_early.is_empty());
    }
    fed.case.finish(&fed.rules);
    night.case.finish(&night.rules);
}
