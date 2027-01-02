use super::*;
use crate::spoilage::{daily_loss, moved_remainder, transfer_remainders};

/// Units that lie in one place, or the kcal of a pantry, with their losses begun. So many of them are held for others.
#[derive(Clone, Copy, Debug, Default)]
struct Store {
    units: u64,
    held: u64,
    age: u128,
    rate: u32,
}

impl Store {
    fn free(&self) -> u64 {
        self.units - self.held
    }

    /// What is held stays as it is while there is enough of it.
    fn noon(&mut self) {
        let (lost, age) = daily_loss(self.units, self.age, self.rate).unwrap();
        self.units -= lost;
        self.age = age;
        self.held = self.held.min(self.units);
    }

    fn give(&mut self, units: u64) {
        self.age -= moved_remainder(self.units, self.age, units).unwrap();
        self.units -= units;
    }

    fn part(&self, unit: u64, early: bool, closed: bool) -> Part {
        Part {
            kcal: u128::from(self.free()) * u128::from(unit),
            begun: self.age * u128::from(unit),
            rate: self.rate,
            beside: u128::from(self.held) * u128::from(unit),
            from: 0,
            early,
            closed,
        }
    }
}

/// One good of a home in all its real places.
#[derive(Clone, Debug)]
struct Real {
    unit: u64,
    /// Its own store, an account, and its share of a building, where the work holds the rest.
    places: [Store; 3],
    /// Units of the building that were eaten in the evening, and their age. Its next noon still reckons with them.
    eaten: (u64, u128),
    pantry: Store,
    /// Units that come to its own store on a day, after its noon.
    comes: Vec<(u64, u64)>,
}

impl Real {
    fn food(&self, good: usize, early: bool) -> Food {
        let home = self.pantry.rate;
        let [own, account, mut building] = self.places;
        let (eaten, age) = (u128::from(self.eaten.0), self.eaten.1);
        building.age += (age + eaten * u128::from(building.rate)).saturating_sub(eaten * SCALE);
        let comes = self.comes.iter().map(|&(from, units)| Part {
            kcal: u128::from(units) * u128::from(self.unit),
            rate: home,
            from,
            ..Part::default()
        });
        let here = [
            self.pantry.part(1, early, false),
            own.part(self.unit, early, false),
            account.part(self.unit, early, true),
            building.part(self.unit, early, true),
        ];
        let parts = here.into_iter().chain(comes).collect();
        Food {
            good,
            unit: self.unit,
            rate: home,
            parts,
        }
    }

    fn noon(&mut self) {
        let [own, account, building] = &mut self.places;
        own.noon();
        account.noon();
        let (units, age) = std::mem::take(&mut self.eaten);
        let whole = building.units + units;
        let (lost, rest) = daily_loss(whole, building.age + age, building.rate).unwrap();
        let gone = lost.saturating_sub(units);
        building.age = if lost < units || gone == building.units {
            0
        } else {
            rest
        };
        building.units -= gone;
        building.held = building.held.min(building.units);
        self.pantry.noon();
    }

    fn come(&mut self, day: u64) {
        let units = self.comes.iter().filter(|row| row.0 == day);
        self.places[0].units += units.map(|row| row.1).sum::<u64>();
    }

    /// Takes free units out of its places, from the first or from the last on, and says whether all were there.
    fn give(&mut self, mut units: u64, last: bool) -> bool {
        let mut order = [0, 1, 2];
        if last {
            order.reverse();
        }
        for at in order {
            let taken = units.min(self.places[at].free());
            self.places[at].give(taken);
            units -= taken;
        }
        units == 0
    }

    /// Opens a unit from the first place that has one.
    fn open(&mut self) -> bool {
        let Some(from) = self.places.iter_mut().find(|store| store.free() > 0) else {
            return false;
        };
        let pantry = (self.pantry.units, self.pantry.age);
        (from.age, self.pantry.age) =
            transfer_remainders((from.units, from.age), pantry, 1, self.unit).unwrap();
        from.units -= 1;
        self.pantry.units += self.unit;
        true
    }

    fn eat(&mut self, wanted: u64) -> u64 {
        while self.pantry.units < wanted && self.open() {}
        let given = wanted.min(self.pantry.units);
        self.pantry.give(given);
        given
    }

    /// Units that it can give away today.
    fn free(&self) -> u64 {
        self.places.iter().map(Store::free).sum()
    }

    /// All that the home has of it, in kcal.
    fn held(&self) -> u64 {
        self.free() * self.unit + self.pantry.units
    }
}

/// What the real stores leave lacking on each of so many days, and what they hold after each.
fn by_days(goods: &[Real], early: bool, lacks: &[Lack], days: u64) -> Vec<(u128, u64)> {
    let mut goods = goods.to_vec();
    (0..days)
        .map(|day| {
            if day > 0 || early {
                goods.iter_mut().for_each(Real::noon);
            }
            if day > 0 {
                for good in &mut goods {
                    good.come(day);
                }
            }
            let mut wanted = u64::try_from(on(lacks, day)).unwrap();
            for good in &mut goods {
                wanted -= good.eat(wanted);
            }
            (wanted.into(), goods.iter().map(Real::held).sum())
        })
        .collect()
}

/// What the lacks come to on a day.
fn on(lacks: &[Lack], day: u64) -> u128 {
    let here = lacks.iter().filter_map(|lack| {
        let at = day.checked_sub(lack.from).filter(|&at| at < lack.days)?;
        Some(lack.by(at + 1).unwrap() - lack.by(at).unwrap())
    });
    here.sum()
}

fn lack(from: u64, days: u64, kcal: u128) -> Lack {
    Lack {
        from,
        days,
        kcal,
        pays: false,
    }
}

/// Numbers in a fixed order that looks like chance.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }

    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[usize::try_from(self.roll(list.len() as u64)).unwrap()]
    }
}

const RATES: [u32; 7] = [0, 1, 400, 10_000, 100_000, 600_000, 1_000_000];

fn store(dice: &mut Dice, units: u64, rate: u32) -> Store {
    let held = units * dice.of(&[0, 0, 1, 9]);
    let held = if units == 0 {
        dice.of(&[0, 0, 99])
    } else {
        held
    };
    let units = units + held;
    let age = dice.of(&[0, 0, 300_000, 990_000, 999_999]);
    let more = u128::from(dice.roll(2)) * u128::from(units) * 400_000;
    let most = u128::from(units) * SCALE;
    let age = if units == 0 {
        0
    } else {
        (age + more).min(most)
    };
    Store {
        units,
        held,
        age,
        rate,
    }
}

fn real(dice: &mut Dice, rate: u32) -> Real {
    let unit = dice.of(&[1, 700, 2_400, 40_600]);
    let few = |dice: &mut Dice| dice.of(&[0, 0, 1, 2, 7, 40]);
    let [own, account, share] = [few(dice), few(dice), few(dice)];
    let [other, building] = [dice.of(&RATES), dice.of(&RATES)];
    let opened = dice.roll(3) * unit / 2;
    let comes = (0..dice.roll(4)).map(|_| (1 + dice.roll(25), 1 + dice.roll(20)));
    let comes = comes.collect();
    let places = [
        store(dice, own, rate),
        store(dice, account, other),
        store(dice, share, building),
    ];
    let pantry = store(dice, opened, rate);
    let eaten = dice.of(&[0, 0, 3]);
    Real {
        unit,
        comes,
        places,
        eaten: (eaten, u128::from(eaten) * dice.of(&[0, 999_999])),
        pantry: Store {
            units: pantry.free(),
            held: 0,
            age: pantry.age.min(u128::from(pantry.free()) * SCALE),
            rate,
        },
    }
}

/// No day may lack more in the real stores than is reckoned with, and none may hold less. Where a home has eaten more on an earlier day than
/// it was to count on, just that much may be missing later.
fn check(goods: &[Real], foods: &[Food], early: bool, lacks: &[Lack]) -> [usize; 2] {
    let given: Vec<_> = foods.iter().map(|food| (food.good, 0)).collect();
    let left = eat(foods, &given, lacks.to_vec()).unwrap();
    let days: Vec<u64> = (0..35).collect();
    let lost = lost(foods, lacks.to_vec(), &days).unwrap();
    let real = by_days(goods, early, lacks, 35);
    let (mut come, mut eaten, mut more) = (0_u128, 0_u128, 0_u128);
    let mut seen = [0, 0];
    for ((day, &(missing, held)), lost) in (0..).zip(&real).zip(lost) {
        let found = on(&left, day);
        assert!(
            missing <= found + more,
            "day {day}: {missing} {found} {more} {goods:?}"
        );
        // What is held, eaten and lost is what has come.
        let parts = foods.iter().flat_map(|food| &food.parts);
        let parts = parts.filter(|part| part.from == day);
        come += parts.map(|part| part.kcal).sum::<u128>();
        eaten += on(lacks, day) - found;
        // What the home has eaten beyond that is not there any more.
        more = more + found - missing;
        let sure = come - eaten - lost;
        assert!(
            sure <= u128::from(held) + more,
            "day {day}: {sure} {held} {more} {goods:?}"
        );
        seen[usize::from(found == 0)] += 1;
    }
    seen
}

#[test]
fn ck894_no_reader_counts_on_more_than_the_real_stores_give() {
    let mut dice = Dice(894);
    let (mut exact, mut short, mut fed, mut offers) = (0, 0, 0, 0);
    for _ in 0..6_000 {
        // The quickest food is eaten first, in the stores as in the plan.
        let mut rates = [dice.of(&RATES), dice.of(&RATES)];
        rates.sort_unstable_by(|a, b| b.cmp(a));
        let mut goods = rates.map(|rate| real(&mut dice, rate));
        let still = dice.roll(10) == 0;
        if still {
            for good in &mut goods {
                good.eaten = (0, 0);
                for store in good.places.iter_mut().chain([&mut good.pantry]) {
                    (store.age, store.rate) = (0, 0);
                }
            }
        }
        let early = dice.roll(2) == 0;
        let burn = u128::from(dice.of(&[900_u64, 2_400, 81_200]));
        let lacks = [
            lack(0, 1, burn / 2),
            lack(1, 12, burn * 12),
            lack(15, 15, burn * 9),
        ];
        let mut foods: Vec<Food> = (0..2).map(|good| goods[good].food(good, early)).collect();
        in_order(&mut foods);
        let seen = check(&goods, &foods, early, &lacks);
        (short, fed) = (short + seen[0], fed + seen[1]);
        if still {
            exact += 1;
            let left = eat(&foods, &[], lacks.to_vec()).unwrap();
            let real = by_days(&goods, early, &lacks, 35);
            assert!((0..).zip(&real).all(|(day, row)| row.0 == on(&left, day)));
        }
        // Whatever basket leaves the home fed by the plan leaves it fed in its stores, wherever the units are taken.
        let basket: Vec<(usize, u64)> = (0..2)
            .map(|good| (good, dice.roll(goods[good].free() + 2)))
            .collect();
        let all = goods.iter().zip(&basket);
        let there = all.clone().all(|(good, row)| good.free() >= row.1);
        if !there {
            // Opened food may be worth as much, but is no unit to give.
            continue;
        }
        assert!(has(&foods, &basket).unwrap());
        let left = eat(&foods, &basket, lacks.to_vec()).unwrap();
        for last in [false, true] {
            let mut paid = goods.clone();
            for (good, row) in paid.iter_mut().zip(&basket) {
                assert!(good.give(row.1, last));
            }
            let mut more = 0;
            for (day, row) in (0..).zip(by_days(&paid, early, &lacks, 35)) {
                let found = on(&left, day) + more;
                assert!(row.0 <= found, "day {day}: {basket:?} {goods:?}");
                more = found - row.0;
            }
        }
        offers += usize::from(left.is_empty() && basket.iter().any(|row| row.1 > 0));
    }
    assert!(short > 10_000 && fed > 10_000, "{short} {fed}");
    assert!(exact > 400 && offers > 200, "{exact} {offers}");
}

/// The same reckoning with each day alone.
fn one_by_one(food: &Food, taken: u128, lacks: &[Lack], days: u64) -> Vec<u128> {
    let unit = u128::from(food.unit) * SCALE;
    let today = food.parts.iter().filter(|part| part.from == 0);
    let mut gross = today.map(|part| part.kcal).sum::<u128>() - taken;
    let mut lost = 0_u128;
    // What each part has come to at the noons, whether one has passed, and the noons that count.
    let mut parts: Vec<(Part, bool, u128)> = food.parts.iter().map(|it| (*it, false, 0)).collect();
    let mut left = Vec::new();
    for day in 0..days {
        let came = |part: &Part| part.from < day || (day == 0 && part.early);
        if day > 0 || parts.iter().any(|row| row.0.early) {
            if gross == 0 {
                lost = 0;
                parts.retain(|row| !came(&row.0) || (!row.0.closed && row.0.beside > 0));
                for (part, passed, noons) in parts.iter_mut().filter(|row| came(&row.0)) {
                    let begun = if part.rate > 0 {
                        unit
                    } else {
                        part.begun.min(unit)
                    };
                    (part.begun, part.kcal, *passed, *noons) = (begun, 0, false, 0);
                }
            } else {
                let rates = parts.iter().filter(|row| came(&row.0));
                let rate = rates.map(|row| row.0.rate.max(food.rate)).max();
                lost += gross * u128::from(rate.unwrap_or(0));
                for (_, passed, noons) in parts.iter_mut().filter(|row| came(&row.0)) {
                    *passed = true;
                    *noons += 1;
                }
            }
        }
        if day > 0 {
            let comes = food.parts.iter().filter(|part| part.from == day);
            gross += comes.map(|part| part.kcal).sum::<u128>();
        }
        let beside = parts.iter().filter(|row| row.1).map(|(part, _, noons)| {
            let all = part.begun + part.beside * u128::from(part.rate) * noons;
            let over = part.begun.saturating_sub((part.kcal + part.beside) * SCALE);
            if part.closed {
                all.min(part.kcal * SCALE + over)
            } else {
                all
            }
        });
        let losses = lost + beside.sum::<u128>();
        let wanted = on(lacks, day);
        let given = wanted.min(gross.saturating_sub(losses.div_ceil(SCALE)));
        gross -= given;
        left.push(wanted - given);
    }
    left
}

#[test]
fn ck894_days_reckoned_together_are_the_same_as_each_alone() {
    let mut dice = Dice(7);
    let (mut short, mut fed) = (0, 0);
    for _ in 0..6_000 {
        let rate = dice.of(&RATES);
        let early = dice.roll(2) == 0;
        let good = real(&mut dice, rate);
        let mut foods = [good.food(0, early)];
        in_order(&mut foods);
        let burn = u128::from(dice.of(&[0_u64, 1, 37, 900, 2_400, 81_200]));
        let lacks = [
            lack(dice.roll(3), 1, burn / 2 + 1),
            lack(3, 1 + dice.roll(20), burn * 5 + 3),
            lack(25, 30, burn * 11 + 1),
        ];
        let units = dice.roll(good.free() + 1);
        let left = eat(&foods, &[(0, units)], lacks.to_vec()).unwrap();
        let taken = u128::from(units * good.unit);
        let alone = one_by_one(&foods[0], taken, &lacks, 60);
        let (mut together, mut by_day) = (0, 0);
        for (day, alone) in (0..).zip(alone) {
            (together, by_day) = (together + on(&left, day), by_day + alone);
            // The rest of a divided lack may come to a whole kcal on another of its days.
            let whole = lacks.iter().any(|lack| lack.from + lack.days == day + 1);
            assert!(
                by_day.abs_diff(together) <= u128::from(!whole),
                "day {day}: {by_day} {together} {units} {lacks:?} {good:?}"
            );
            let lacking = usize::from(alone > 0);
            (short, fed) = (short + lacking, fed + 1 - lacking);
        }
    }
    assert!(short > 10_000 && fed > 10_000, "{short} {fed}");
}

fn food(parts: Vec<Part>) -> Food {
    Food {
        good: 0,
        unit: 1_200,
        rate: 0,
        parts,
    }
}

/// So many units of 1,200 kcal that lose so many millionths a day.
fn part(units: u128, rate: u32, from: u64) -> Part {
    Part {
        kcal: units * 1_200,
        rate,
        from,
        ..Part::default()
    }
}

/// What is not fed on each of so many days by units of which each is a day's food, when some are given away first.
fn hungry_after(units: u64, parts: Vec<Part>, days: u64) -> Vec<u64> {
    let mut foods = [food(parts)];
    in_order(&mut foods);
    let lacks = vec![lack(0, days, u128::from(days) * 1_200)];
    let left = eat(&foods, &[(0, units)], lacks).unwrap();
    (0..days).filter(|&day| on(&left, day) > 0).collect()
}

fn hungry(parts: Vec<Part>) -> Vec<u64> {
    hungry_after(0, parts, 30)
}

/// What can be eaten of some food on a day when none was eaten before, in thousandths of a unit.
fn there(parts: Vec<Part>, taken: u128, day: u64) -> u128 {
    let food = food(parts);
    let mut table = Table::new(&food, taken * 1_200).unwrap();
    table.until(day).unwrap();
    table.left().unwrap() * 1_000 / 1_200
}

#[test]
fn ck894_food_counts_once_however_it_is_divided() {
    let together = hungry(vec![part(4, 600_000, 0)]);
    assert_eq!(together, hungry(vec![part(2, 600_000, 0); 2]));
    assert!(together.contains(&2), "{together:?}");
    // Three places with a unit each that is all but lost lose all of them, and not one.
    let old = Part {
        begun: 990_000 * 1_200,
        ..part(1, 10_000, 0)
    };
    assert_eq!(hungry(vec![old; 3])[0], 1);
    // Food that loses nothing is exact.
    assert_eq!(hungry(vec![part(4, 0, 0), part(3, 0, 6)])[..3], [4, 5, 9]);
}

#[test]
fn ck894_what_is_given_away_is_never_forgotten() {
    // One unit at home and 183 in a building, each a day's food: two of them cannot go if 183 days are to be fed.
    let home = part(1, 0, 0);
    let farm = Part {
        closed: true,
        ..part(183, 0, 0)
    };
    for parts in [vec![home, farm], vec![farm, home], vec![part(184, 0, 0)]] {
        assert_eq!(hungry_after(1, parts.clone(), 183), []);
        assert_eq!(hungry_after(2, parts, 183), [182]);
    }
    // The same over two rows that lie together, and however the basket is written.
    let foods = [food(vec![part(3, 0, 0), part(2, 0, 0)])];
    let lacks = vec![lack(0, 30, 30 * 1_200)];
    let first = |taken: &[(usize, u64)]| eat(&foods, taken, lacks.clone()).unwrap()[0].from;
    assert_eq!(
        [first(&[]), first(&[(0, 4)]), first(&[(0, 1), (0, 3)])],
        [5, 1, 1]
    );
    // More than is there today is refused. What comes later is not there.
    let foods = [food(vec![part(5, 0, 0), part(9, 0, 1)])];
    let ask = |taken: &[(usize, u64)]| has(&foods, taken).unwrap();
    assert!(ask(&[(0, 5)]) && ask(&[(1, 0)]));
    assert!(!ask(&[(0, 6)]) && !ask(&[(0, 3), (0, 3)]) && !ask(&[(1, 1)]));
    assert_eq!(eat(&foods, &[(0, 6)], lacks), None);
}

#[test]
fn ck894_all_that_is_lost_beside_may_fall_on_the_free_part() {
    // A hundred units of which the work still needs ninety. A tenth is lost at a noon.
    let share = Part {
        beside: 90 * 1_200,
        closed: true,
        ..part(10, 100_000, 0)
    };
    assert_eq!(hungry(vec![share])[0], 1);
    // Of food that lies elsewhere too the highest rate takes its part, and what lies beside never costs more than the ten.
    assert_eq!(there(vec![share, part(50, 0, 0)], 0, 1), 45_000);
    assert_eq!(there(vec![share, part(50, 0, 0)], 0, 2), 38_000);
}

#[test]
fn ck894_a_held_store_takes_what_comes_into_it() {
    // 99 units are held for others and none is free. The noon of tomorrow leaves .99 of a unit begun. Two that come after it are lost at the
    // next noon: 1.01 units and the .99.
    let held = Part {
        beside: 99 * 1_200,
        ..part(0, 10_000, 0)
    };
    let comes = part(2, 10_000, 1);
    assert_eq!(
        [1, 2].map(|day| there(vec![held, comes], 0, day)),
        [2_000, 0]
    );
    // Without the held food nearly all of them stay.
    assert!(there(vec![comes], 0, 2) > 1_900);
    // A store that gets food for the first time has nothing begun.
    assert_eq!(there(vec![part(100, 10_000, 3)], 0, 3), 100_000);
    assert_eq!(there(vec![part(100, 10_000, 3)], 0, 4), 99_000);
}

#[test]
fn ck894_losses_begun_long_ago_count_in_full() {
    // A hundred units with forty begun to be lost. A tenth goes at a noon, so fifty stay, whatever noon it is.
    let old = Part {
        begun: 40 * 1_200 * SCALE,
        ..part(100, 100_000, 0)
    };
    assert_eq!(
        [0, 1, 2].map(|day| there(vec![old], 0, day)),
        [100_000, 50_000, 40_000]
    );
    let early = Part { early: true, ..old };
    assert_eq!(there(vec![early], 0, 0), 50_000);
    // What is paid before the noon loses nothing at it.
    assert_eq!(there(vec![early], 20, 0), 32_000);
}

#[test]
fn ck894_a_larger_payment_may_look_better_and_each_is_tried_as_it_is() {
    // A hundred units that lose a tenth a day and four more tomorrow: 88 or 89 are paid. What is left loses again each day.
    let parts = || vec![part(100, 100_000, 0), part(4, 100_000, 1)];
    for early in [false, true] {
        let parts = || {
            parts()
                .into_iter()
                .map(|it| Part {
                    early: early && it.from == 0,
                    ..it
                })
                .collect::<Vec<_>>()
        };
        for units in 0..=100 {
            let days = hungry_after(units, parts(), 4);
            // The same in a real store.
            let mut real = Real {
                unit: 1_200,
                places: [
                    Store {
                        units: 100,
                        rate: 100_000,
                        ..Store::default()
                    },
                    Store::default(),
                    Store::default(),
                ],
                eaten: (0, 0),
                pantry: Store {
                    rate: 100_000,
                    ..Store::default()
                },
                comes: vec![(1, 4)],
            };
            assert!(real.give(units, false));
            let lacks = [lack(0, 4, 4 * 1_200)];
            let truth = by_days(&[real], early, &lacks, 4);
            for day in 0..4 {
                let missing = truth[usize::try_from(day).unwrap()].0;
                assert!(missing == 0 || days.contains(&day), "{units} on {day}");
            }
        }
    }
    // Ten units of which nobody eats for thirty days, and 25 more then: one paid at first saves more losses than it is worth.
    let parts = || vec![part(10, 100_000, 0), part(25, 100_000, 30)];
    let left = [0, 1].map(|units| there(parts(), units, 30));
    assert_eq!(left, [5_000, 7_000]);
    assert!(left.iter().all(|&left| left <= 25_000));
}

#[test]
fn ck894_a_loss_counts_from_the_first_noon_that_finds_the_food() {
    // Ten units that lose a tenth a day, and today's noon is over or still ahead: a day's loss more.
    let ten = part(10, 100_000, 0);
    let early = Part { early: true, ..ten };
    assert_eq!(
        [0, 1, 4].map(|day| there(vec![ten], 0, day)),
        [10_000, 9_000, 6_000]
    );
    assert_eq!(
        [0, 1, 4].map(|day| there(vec![early], 0, day)),
        [9_000, 8_000, 5_000]
    );
    // Losses that have begun count from the first noon on, also where nothing more is lost.
    let old = Part {
        begun: 2 * 1_200 * SCALE,
        ..part(10, 0, 0)
    };
    assert_eq!(
        [0, 1, 9].map(|day| there(vec![old], 0, day)),
        [10_000, 8_000, 8_000]
    );
}

#[test]
fn ck894_later_food_does_not_feed_an_earlier_day() {
    // Two units now and nine on the sixth day: the days between stay without, and the nine are all there then.
    let days = hungry(vec![part(2, 0, 0), part(9, 0, 6)]);
    assert_eq!(days[..5], [2, 3, 4, 5, 15]);
    // Food that is all eaten takes its losses along, so what comes later is whole.
    let days = hungry(vec![part(1, 1_000_000, 0), part(2, 0, 6)]);
    assert_eq!(days[..6], [1, 2, 3, 4, 5, 8]);
}
