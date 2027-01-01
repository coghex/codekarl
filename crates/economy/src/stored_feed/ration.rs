//! How stored feed is divided among the animals that grazing leaves hungry, to the last whole tick of its weight (CK-887).
//!
//! Needs, limits and what has been eaten stay exact. Only the feed itself is counted in whole ticks. What a group is given never
//! exceeds what is there, and what it eats never exceeds what it lacks.

use ck_sim::exact_ratio::ExactRatio;
use serde::Deserialize;

/// The parts that a kilogram of feed is counted in. Any share of a day's feed that the seasons, the weather and the shipped weights can
/// ask for of a gram is whole in them, or is rounded up to the next by less than a grain of dust.
pub(crate) const TICKS_PER_KG: u128 = 8_190_000;

/// The same for a gram.
pub(crate) const TICKS_PER_G: u128 = TICKS_PER_KG / 1000;

/// What one good is to one species.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Worth {
    /// The useful units in a kilogram.
    pub(crate) units_per_kg: u32,
    /// The most of a full day's need that it may cover, in hundredths.
    pub(crate) most_pct: u8,
}

/// What a group of animals still lacks of a day, in useful units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lack {
    /// The full need of the whole group for the day.
    need: ExactRatio,
    /// What neither grazing nor feed has covered yet.
    left: ExactRatio,
}

impl Lack {
    /// The lack of `heads` animals that need `units` a day each, after grazing for `grazed` of their days.
    pub(crate) fn after_grazing(heads: u64, units: u32, grazed: &ExactRatio) -> Self {
        let heads = ExactRatio::from(heads);
        let units = ExactRatio::from(u64::from(units));
        let left = if *grazed >= heads {
            ExactRatio::ZERO
        } else {
            (&heads - grazed) * &units
        };
        Self {
            need: heads * units,
            left,
        }
    }

    /// The most that a limit in hundredths lets a feed cover of the day, in useful units.
    pub(crate) fn limit(&self, pct: u8) -> ExactRatio {
        &self.need * ExactRatio::from_unsigned(pct.into(), 100)
    }

    /// What has been covered by feed, in days of one head that needs `units`.
    pub(crate) fn head_days(units: u32, eaten: &ExactRatio) -> ExactRatio {
        eaten * ExactRatio::from_unsigned(1, units.into())
    }
}

/// What one group asks of one good in one round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    /// The useful units it may still take of the good.
    wants: ExactRatio,
    units_per_kg: u32,
    /// The whole ticks that hold them.
    pub(crate) ticks: u128,
}

impl Ask {
    /// The least of what the group lacks and what its `limits` leave, as a request for whole ticks. Nothing for a feed that it cannot use.
    /// None on overflow.
    pub(crate) fn of(lack: &Lack, worth: Worth, limits: &[&ExactRatio]) -> Option<Self> {
        let mut wants = lack.left.clone();
        for limit in limits {
            if **limit < wants {
                wants = (*limit).clone();
            }
        }
        if worth.units_per_kg == 0 || wants <= ExactRatio::ZERO {
            return Some(Self {
                wants: ExactRatio::ZERO,
                units_per_kg: worth.units_per_kg,
                ticks: 0,
            });
        }
        let ticks = &wants * ExactRatio::from_unsigned(TICKS_PER_KG, worth.units_per_kg.into());
        Some(Self {
            ticks: u128::try_from(ticks.ceil().to_integer()).ok()?,
            units_per_kg: worth.units_per_kg,
            wants,
        })
    }

    /// The useful units in `ticks` that were given for this request. The unused part of the last tick is lost in handling.
    pub(crate) fn eaten(&self, ticks: u128) -> ExactRatio {
        let held = ExactRatio::from_unsigned(ticks, 1)
            * ExactRatio::from_unsigned(self.units_per_kg.into(), TICKS_PER_KG);
        held.min(self.wants.clone())
    }
}

/// Take what was eaten off what a group lacks and off each of its limits.
pub(crate) fn eat(lack: &mut Lack, limits: &mut [&mut ExactRatio], eaten: &ExactRatio) {
    lack.left -= eaten;
    for limit in limits {
        **limit -= eaten;
    }
}

/// Divide `there` ticks among requests: all of each if there is enough, and otherwise by what each asked. The ticks left over by the
/// division go by the largest remainder, and to the earlier request among equals. None on overflow.
pub(crate) fn divide(there: u128, asked: &[u128]) -> Option<Vec<u128>> {
    let total = asked
        .iter()
        .try_fold(0_u128, |sum, ask| sum.checked_add(*ask))?;
    if total <= there {
        return Some(asked.to_vec());
    }
    let mut given = Vec::with_capacity(asked.len());
    let mut rest = Vec::with_capacity(asked.len());
    let mut left = there;
    for ask in asked {
        let product = there.checked_mul(*ask)?;
        given.push(product / total);
        rest.push(product % total);
        left -= product / total;
    }
    let mut order = (0..asked.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| std::cmp::Reverse(rest[index]));
    // Fewer ticks are left than there are requests with a remainder, and none of those has all that it asked for.
    for index in order {
        if left == 0 {
            break;
        }
        given[index] += 1;
        left -= 1;
    }
    Some(given)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAY: Worth = Worth {
        units_per_kg: 1000,
        most_pct: 100,
    };

    fn cattle(heads: u64, grazed: &ExactRatio) -> Lack {
        Lack::after_grazing(heads, 6250, grazed)
    }

    /// The thousandths of a full day that `heads` cattle have had, rounded down.
    fn fed_pm(heads: u64, grazed: &ExactRatio, eaten: &ExactRatio) -> u64 {
        let days = grazed + &Lack::head_days(6250, eaten);
        let pm = days * ExactRatio::from_unsigned(1000, heads.into());
        u64::try_from(pm.floor().to_integer()).unwrap()
    }

    #[test]
    fn ck887_the_last_tick_of_hay_decides_between_a_full_day_and_a_hungry_one() {
        let grazed = ExactRatio::from_unsigned(1_623_375, 100_000);
        let lack = cattle(17, &grazed);
        assert_eq!(lack.left, ExactRatio::from_unsigned(47_890_625, 10_000));
        let all = lack.limit(HAY.most_pct);
        let ask = Ask::of(&lack, HAY, &[&all]).unwrap();
        assert_eq!(ask.ticks, 39_222_422);
        // One truss is 25 kg.
        assert_eq!(25 * TICKS_PER_KG - ask.ticks, 165_527_578);
        assert_eq!(ask.eaten(ask.ticks), lack.left);
        assert_eq!(fed_pm(17, &grazed, &ask.eaten(ask.ticks)), 1000);
        let short = ask.eaten(39_222_421);
        assert_eq!(&lack.left - &short, ExactRatio::from_unsigned(1, 9360));
        assert_eq!(fed_pm(17, &grazed, &short), 999);
        // Two such groups cannot both be full with a tick less than they ask.
        assert_eq!(
            divide(78_444_843, &[ask.ticks, ask.ticks]).unwrap(),
            [39_222_422, 39_222_421]
        );
    }

    #[test]
    fn ck887_straw_and_husks_share_one_limit_and_each_keeps_its_own() {
        let (straw, husks) = (
            Worth {
                units_per_kg: 500,
                most_pct: 50,
            },
            Worth {
                units_per_kg: 400,
                most_pct: 20,
            },
        );
        let mut lack = cattle(1, &ExactRatio::ZERO);
        let mut joint = lack.limit(straw.most_pct);
        let mut own = lack.limit(husks.most_pct);
        // Of a sack of 4 kg a cow can use 1,250 units, which are 3.125 kg.
        let ask = Ask::of(&lack, husks, &[&own, &joint]).unwrap();
        assert_eq!(4 * TICKS_PER_KG - ask.ticks, 875 * TICKS_PER_G);
        let eaten = ask.eaten(ask.ticks);
        eat(&mut lack, &mut [&mut own, &mut joint], &eaten);
        assert!(own.is_zero());
        assert_eq!(joint, ExactRatio::from(1875_u64));
        let mut own = lack.limit(straw.most_pct);
        let ask = Ask::of(&lack, straw, &[&own, &joint]).unwrap();
        assert_eq!(ask.ticks, 3750 * TICKS_PER_G);
        let eaten = ask.eaten(ask.ticks);
        eat(&mut lack, &mut [&mut own, &mut joint], &eaten);
        assert_eq!(lack.left, ExactRatio::from(3125_u64));
        // A feed that is none for the species, and a limit that is used up, ask for nothing.
        let none = Worth {
            units_per_kg: 0,
            most_pct: 0,
        };
        assert_eq!(Ask::of(&lack, none, &[]).unwrap().ticks, 0);
        assert_eq!(Ask::of(&lack, straw, &[&joint]).unwrap().ticks, 0);
    }

    #[test]
    fn ck887_what_is_there_is_divided_by_what_was_asked_and_all_of_it_is_given() {
        assert_eq!(divide(10, &[3, 4]).unwrap(), [3, 4]);
        // Two hungry cows that want the same last kilogram have half each.
        assert_eq!(
            divide(TICKS_PER_KG, &[TICKS_PER_KG, TICKS_PER_KG]).unwrap(),
            [TICKS_PER_KG / 2, TICKS_PER_KG / 2]
        );
        assert_eq!(divide(5, &[2, 4, 4]).unwrap(), [1, 2, 2]);
        assert_eq!(divide(4, &[1, 3, 3]).unwrap(), [0, 2, 2]);
        assert_eq!(divide(0, &[1, 3]).unwrap(), [0, 0]);
        assert_eq!(divide(0, &[]).unwrap(), [0_u128; 0]);
    }
}
