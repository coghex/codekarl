//! Direct destination-price forecast for the trade look.

use crate::budget::{self, Destination, Supplies, Want};

/// Nonzero cargo order is fixed before rows are spent, and is shared by funding and payment.
fn order_filtered(cargo: &[u64], prices: &[u64], active: &[u64]) -> Vec<usize> {
    let mut goods: Vec<_> = (0..cargo.len()).filter(|&g| active[g] > 0).collect();
    goods.sort_by(|a, b| {
        (u128::from(cargo[*b]) * u128::from(prices[*b]))
            .cmp(&(u128::from(cargo[*a]) * u128::from(prices[*a])))
            .then(a.cmp(b))
    });
    goods
}

fn spend_fuel(
    rows: &mut [Want],
    destination: Destination,
    heat_per_load: u128,
    base: u64,
    limit: u128,
) -> u128 {
    let (heat, value) = rows
        .iter()
        .filter(|row| row.destination == destination)
        .fold((0_u128, 0_u128), |(h, v), row| {
            (
                h.saturating_add(row.funded),
                v.saturating_add(row.funded_value),
            )
        });
    let loads = budget::fuel_loads(heat, value, heat_per_load, base).min(limit);
    let mut heat_spent = loads * heat_per_load;
    let mut value_spent = loads * u128::from(base) * 1000;
    for row in rows.iter_mut().filter(|row| row.destination == destination) {
        let h = row.funded.min(heat_spent);
        let v = row.funded_value.min(value_spent);
        row.funded -= h;
        heat_spent -= h;
        row.funded_value -= v;
        value_spent -= v;
    }
    loads
}

#[cfg(test)]
fn allocate(
    rows: &mut [Vec<Want>],
    cargo: &[u64],
    prices: &[u64],
    fuels: &[(u128, u64)],
) -> Vec<u64> {
    allocate_with_clothing(rows, cargo, prices, fuels, &vec![0; cargo.len()])
}

#[cfg(test)]
fn allocate_with_clothing(
    rows: &mut [Vec<Want>],
    cargo: &[u64],
    prices: &[u64],
    fuels: &[(u128, u64)],
    clothing: &[u128],
) -> Vec<u64> {
    let supplies = fuels
        .iter()
        .zip(clothing)
        .map(|(&(fuel, base), &clothing)| {
            let supplies = Supplies {
                fuel,
                comfort: fuel,
                clothing,
            };
            (supplies, base)
        })
        .collect::<Vec<_>>();
    allocate_for_classes(rows, cargo, prices, &supplies)
}

pub(super) fn allocate_for_classes(
    rows: &mut [Vec<Want>],
    cargo: &[u64],
    prices: &[u64],
    supplies: &[(Supplies, u64)],
) -> Vec<u64> {
    let mut allocated = vec![0_u64; cargo.len()];
    for good in order_filtered(cargo, prices, cargo) {
        let mut left = u128::from(cargo[good]);
        let (supply, base) = supplies[good];
        for pop in rows.iter_mut() {
            if left == 0 {
                break;
            }
            if supply.fuel > 0 && base > 0 {
                left -= spend_fuel(pop, Destination::Fuel, supply.fuel, base, left);
                if left == 0 {
                    break;
                }
            }
            let mut clothing_spent = false;
            for tier in 0..6 {
                if left == 0 {
                    break;
                }
                for index in 0..pop.len() {
                    if pop[index].tier != tier {
                        continue;
                    }
                    if pop[index].destination == Destination::Clothing && !clothing_spent {
                        clothing_spent = true;
                        if supply.clothing > 0 && base > 0 {
                            left -=
                                spend_fuel(pop, Destination::Clothing, supply.clothing, base, left);
                            if left == 0 {
                                break;
                            }
                        }
                    }
                    let matching = match pop[index].destination {
                        Destination::Household(g)
                        | Destination::Mend { good: g, .. }
                        | Destination::Herd { good: g, .. }
                        | Destination::BuildingInput { good: g, .. }
                        | Destination::Job { good: g, .. } => g == good,
                        Destination::Fuel | Destination::ComfortFuel | Destination::Clothing => {
                            false
                        }
                    };
                    if matching {
                        let take = pop[index].funded.min(left);
                        pop[index].funded -= take;
                        left -= take;
                        if left == 0 {
                            break;
                        }
                    }
                }
            }
            if left > 0 && supply.comfort > 0 && base > 0 {
                left -= spend_fuel(pop, Destination::ComfortFuel, supply.comfort, base, left);
            }
        }
        allocated[good] = cargo[good] - u64::try_from(left).expect("remaining cargo fits u64");
    }
    allocated
}

pub(super) fn payment(allocated: &[u64], cargo: &[u64], prices: &[u64], worth: u128) -> Vec<u64> {
    let mut left = worth;
    let mut given = vec![0_u64; cargo.len()];
    if left == 0 {
        return given;
    }
    for good in order_filtered(cargo, prices, allocated) {
        if left == 0 {
            break;
        }
        let price = u128::from(prices[good]);
        if price == 0 {
            continue;
        }
        let take = left.div_ceil(price).min(u128::from(allocated[good]));
        given[good] = u64::try_from(take).expect("allocated cargo fits u64");
        left = left.saturating_sub(take * price);
    }
    given
}

pub(super) fn purchases(
    wanted: &[u64],
    available: &[u128],
    spoken: &[u64],
    weights: &[(usize, u128)],
    allocated: &[u64],
    prices: &[u64],
) -> Vec<u64> {
    let limits: Vec<_> = wanted
        .iter()
        .enumerate()
        .map(|(good, want)| {
            let remaining = available[good].saturating_sub(u128::from(spoken[good]));
            (*want).min(u64::try_from(remaining).unwrap_or(u64::MAX))
        })
        .collect();
    let worth = |amounts: &[u64]| {
        amounts
            .iter()
            .zip(prices)
            .fold(0_u128, |sum, (units, price)| {
                sum.saturating_add(u128::from(*units) * u128::from(*price))
            })
    };
    let buying = worth(allocated);
    if worth(&limits) <= buying {
        limits
    } else {
        let payable_goods: Vec<_> = weights
            .iter()
            .copied()
            .filter(|(good, _)| prices[*good] > 0)
            .collect();
        let mut result = super::divide_worth(
            i128::try_from(buying).unwrap_or(i128::MAX),
            &payable_goods,
            &limits,
            |good| u128::from(prices[good]),
        );
        for (good, price) in prices.iter().enumerate() {
            if *price == 0 {
                result[good] = limits[good];
            }
        }
        result
    }
}

/// Purchases are aboard first; unsold cargo fills the rest by destination value per bulk.
pub(super) fn pack(
    received: &[u64],
    cargo: &[u64],
    given: &[u64],
    prices: &[u64],
    bulk: &[u64],
    bound: impl Fn(usize, &[u64]) -> u64,
    fits: impl Fn(&[u64]) -> bool,
) -> Vec<u64> {
    let mut loaded = received.to_vec();
    let mut goods: Vec<_> = (0..cargo.len()).filter(|&g| cargo[g] > given[g]).collect();
    if goods.is_empty() {
        return loaded;
    }
    goods.sort_by(|a, b| {
        (u128::from(prices[*b]) * u128::from(bulk[*a].max(1)))
            .cmp(&(u128::from(prices[*a]) * u128::from(bulk[*b].max(1))))
            .then(a.cmp(b))
    });
    for good in goods {
        let unsold = cargo[good].saturating_sub(given[good]);
        if unsold == 0 {
            continue;
        }
        let max = unsold
            .min(crate::expedition::MOST_UNITS.saturating_sub(loaded[good]))
            .min(bound(good, &loaded));
        if max == 0 {
            continue;
        }
        let held = loaded[good];
        for take in (1..=max).rev() {
            loaded[good] = held + take;
            if fits(&loaded) {
                break;
            }
            loaded[good] = held;
        }
    }
    loaded
}

#[cfg(test)]
/// Purchases are aboard first; unsold cargo fills the rest by destination value per bulk.
pub(super) fn pack_reference(
    received: &[u64],
    cargo: &[u64],
    given: &[u64],
    prices: &[u64],
    bulk: &[u64],
    bounds: &[u64],
    fits: impl Fn(&[u64]) -> bool,
) -> Vec<u64> {
    let mut loaded = received.to_vec();
    let mut goods: Vec<_> = (0..cargo.len()).filter(|&g| cargo[g] > given[g]).collect();
    if goods.is_empty() {
        return loaded;
    }
    goods.sort_by(|a, b| {
        (u128::from(prices[*b]) * u128::from(bulk[*a].max(1)))
            .cmp(&(u128::from(prices[*a]) * u128::from(bulk[*b].max(1))))
            .then(a.cmp(b))
    });
    for good in goods {
        let unsold = cargo[good].saturating_sub(given[good]);
        let max = unsold.min(
            bounds[good]
                .min(crate::expedition::MOST_UNITS)
                .saturating_sub(loaded[good]),
        );
        for take in (0..=max).rev() {
            let mut trial = loaded.clone();
            trial[good] += take;
            if fits(&trial) {
                loaded = trial;
                break;
            }
        }
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::{Destination, Want};

    fn named(tier: usize, good: usize, funded: u128) -> Want {
        Want {
            tier,
            units: funded,
            value: funded,
            funded,
            funded_value: funded,
            destination: Destination::Household(good),
        }
    }
    fn fuel(tier: usize, heat: u128, value: u128) -> Want {
        Want {
            tier,
            units: heat,
            value,
            funded: heat,
            funded_value: value,
            destination: Destination::Fuel,
        }
    }

    #[test]
    fn destination_price_forecasts_payment_and_rounds_up() {
        let cargo = [40, 0];
        let prices = [20, 30];
        let mut rows = vec![vec![named(1, 0, 50)]];
        let allocation = allocate(&mut rows, &cargo, &prices, &[(0, 0), (0, 0)]);
        assert_eq!(allocation, [40, 0]);
        assert_eq!(payment(&allocation, &cargo, &prices, 600), [30, 0]);
        assert_eq!(payment(&allocation, &cargo, &prices, 210), [11, 0]);
        assert_eq!(
            purchases(&[0, 20], &[0, 30], &[0, 0], &[(1, 1)], &allocation, &prices),
            [0, 20]
        );
        assert_eq!(
            purchases(
                &[0, 25],
                &[0, 30],
                &[0, 12],
                &[(1, 1)],
                &allocation,
                &prices
            ),
            [0, 18]
        );
    }

    #[test]
    fn purchases_fit_first_then_unsold_cargo_and_the_rest_is_given_up() {
        let received = [0, 8];
        let cargo = [8, 0];
        let prices = [20, 5];
        let given = payment(&cargo, &cargo, &prices, 40);
        assert_eq!(given, [2, 0]);
        let loaded = pack(
            &received,
            &cargo,
            &given,
            &prices,
            &[1, 1],
            |good, load| [10_u64, 10][good].saturating_sub(load[good]),
            |load| load.iter().sum::<u64>() <= 10,
        );
        assert_eq!(loaded, [2, 8]);
        assert_eq!(cargo[0] - (loaded[0] - received[0]), 6);
    }

    #[test]
    fn insufficient_payment_is_shared_by_deficits_without_exceeding_worth() {
        let got = purchases(
            &[0, 20, 20],
            &[0, 30, 30],
            &[0, 0, 0],
            &[(1, 2), (2, 1)],
            &[9, 0, 0],
            &[10, 10, 10],
        );
        assert_eq!(got, [0, 6, 3]);
        assert_eq!(
            purchases(
                &[0, 20, 20],
                &[0, 30, 30],
                &[0, 0, 0],
                &[(1, 2), (2, 1)],
                &[1, 0, 0],
                &[10, 10, 0]
            ),
            [0, 1, 20]
        );
    }

    #[test]
    fn clothing_is_spent_at_its_first_row_within_the_tier() {
        let clothing = Want {
            tier: 0,
            units: 1000,
            value: 10000,
            funded: 1000,
            funded_value: 10000,
            destination: Destination::Clothing,
        };
        let mut rows = vec![vec![named(0, 0, 1), clothing]];
        assert_eq!(
            allocate_with_clothing(&mut rows, &[1], &[20], &[(0, 10)], &[1000]),
            [1]
        );
        assert_eq!(rows[0][0].funded, 0);
        assert_eq!(rows[0][1].funded, 1000);
    }

    #[test]
    fn clothing_orders_are_funded_per_pop_and_spent_once_across_goods() {
        let clothing = |tier, units, value| Want {
            tier,
            units,
            value,
            funded: units,
            funded_value: value,
            destination: Destination::Clothing,
        };
        let mut rows = vec![
            vec![clothing(0, 600, 6000), clothing(1, 400, 4000)],
            vec![clothing(0, 600, 10000)],
        ];
        let paid = allocate_with_clothing(
            &mut rows,
            &[1, 1],
            &[20, 20],
            &[(0, 10), (0, 10)],
            &[1000, 1000],
        );
        assert_eq!(paid, [1, 0]);
        assert_eq!(rows[0][0].funded + rows[0][1].funded, 0);
        assert_eq!(rows[1][0].funded, 600);
    }

    #[test]
    fn fuel_loads_share_one_order_and_obey_its_value() {
        let mut rows = vec![vec![fuel(0, 1050, 9000)]];
        // Hardwood: 1000 heat at base 10; peat: 700 at base 6.
        let meta = [(1000, 10), (700, 6)];
        assert_eq!(allocate(&mut rows, &[1, 1], &[20, 20], &meta), [0, 1]);
        assert_eq!((rows[0][0].funded, rows[0][0].funded_value), (350, 3000));
    }

    #[test]
    fn fuel_cannot_pool_two_pops_and_named_rows_follow_tier() {
        let mut rows = vec![vec![fuel(0, 600, 10000)], vec![fuel(0, 600, 10000)]];
        assert_eq!(allocate(&mut rows, &[1], &[20], &[(1000, 10)]), [0]);
        let mut one_order = vec![vec![fuel(0, 600, 6000), fuel(1, 400, 4000)]];
        assert_eq!(allocate(&mut one_order, &[1], &[20], &[(1000, 10)]), [1]);
        let mut ordered = vec![vec![named(0, 0, 1), fuel(1, 1000, 10_000)]];
        assert_eq!(allocate(&mut ordered, &[1], &[20], &[(1000, 10)]), [1]);
        assert_eq!((ordered[0][0].funded, ordered[0][1].funded), (1, 0));
        let comfort = Want {
            destination: Destination::ComfortFuel,
            ..fuel(4, 1000, 10_000)
        };
        let mut ordered = vec![vec![comfort, named(5, 0, 1)]];
        assert_eq!(allocate(&mut ordered, &[1], &[20], &[(1000, 10)]), [1]);
        assert_eq!((ordered[0][0].funded, ordered[0][1].funded), (1000, 0));
        let job = Want {
            tier: 4,
            destination: Destination::Job {
                job: 0,
                good: 0,
                species: None,
            },
            ..named(4, 0, 1)
        };
        let mut rows = vec![vec![job, fuel(0, 1000, 10000)]];
        assert_eq!(allocate(&mut rows, &[2], &[20], &[(1000, 10)]), [2]);
        assert_eq!(rows[0][1].funded, 0);
        assert_eq!(rows[0][0].funded, 0);
    }

    #[test]
    fn larger_cargo_worth_gets_the_shared_order_first_and_ties_use_good_order() {
        let mut rows = vec![vec![fuel(0, 1000, 10000)]];
        assert_eq!(
            allocate(&mut rows, &[1, 1], &[20, 30], &[(1000, 10), (1000, 10)]),
            [0, 1]
        );
        let mut rows = vec![vec![fuel(0, 1000, 10000)]];
        assert_eq!(
            allocate(&mut rows, &[1, 1], &[20, 20], &[(1000, 10), (1000, 10)]),
            [1, 0]
        );
        let mut rows = vec![vec![fuel(0, 1000, 10_000)]];
        let allocated = allocate(
            &mut rows,
            &[1, 1, 0],
            &[20, 20, 1],
            &[(1000, 10), (1000, 10), (0, 0)],
        );
        assert_eq!(
            purchases(
                &[0, 0, 40],
                &[0, 0, 40],
                &[0, 0, 0],
                &[(2, 1)],
                &allocated,
                &[20, 20, 1]
            ),
            [0, 0, 20]
        );
    }

    #[test]
    fn named_fuel_job_can_pay_without_heat_and_payment_keeps_the_allocation_order() {
        let job = Want {
            tier: 4,
            destination: Destination::Job {
                job: 0,
                good: 0,
                species: None,
            },
            ..named(4, 0, 1)
        };
        let mut rows = vec![vec![job]];
        assert_eq!(allocate(&mut rows, &[1], &[20], &[(1000, 10)]), [1]);
        let mut rows = vec![vec![fuel(0, 1000, 4_000)], vec![fuel(0, 700, 6_000)]];
        let cargo = [1, 1];
        let prices = [40, 100];
        let allocated = allocate(&mut rows, &cargo, &prices, &[(1000, 4), (700, 6)]);
        assert_eq!(allocated, [1, 1]);
        assert_eq!(payment(&allocated, &cargo, &prices, 20), [0, 1]);
        assert_eq!((rows[0][0].funded, rows[1][0].funded), (0, 0));
    }

    #[test]
    fn unwanted_cargo_cannot_buy_and_returns_if_it_fits() {
        let cargo = [4, 0];
        let prices = [20, 5];
        let mut rows = vec![vec![named(1, 1, 10)]];
        let allocated = allocate(&mut rows, &cargo, &prices, &[(0, 0), (0, 0)]);
        assert_eq!(allocated, [0, 0]);
        let received = purchases(&[0, 8], &[0, 30], &[0, 0], &[(1, 1)], &allocated, &prices);
        assert_eq!(received, [0, 0]);
        let given = payment(&allocated, &cargo, &prices, 0);
        assert_eq!(
            pack(
                &received,
                &cargo,
                &given,
                &prices,
                &[1, 1],
                |good, load| [10_u64, 10][good].saturating_sub(load[good]),
                |_| true
            ),
            cargo
        );
    }
}
