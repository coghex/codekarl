use super::*;

const BUSHEL: u64 = 40_600;

/// What the real stores leave lacking by day: each noon takes its losses of the whole units and of the open food, and each supper opens what it
/// needs and eats it. The units that leave before go at `steps` times.
fn by_days(lot: &Lot, stay: u64, steps: u64, lacks: &[Lack], days: u64) -> Vec<u128> {
    let mut need = vec![0_u128; usize::try_from(days).unwrap()];
    for lack in lacks {
        for day in 0..lack.days {
            let at = usize::try_from(lack.from + day).unwrap();
            need[at] += lack.by(day + 1).unwrap() - lack.by(day).unwrap();
        }
    }
    let (mut units, mut age) = (lot.units, lot.wear.lost);
    let (leave, beside) = (units - stay, lot.wear.beside);
    for step in 0..steps {
        let gone = leave * (step + 1) / steps - leave * step / steps;
        age -= spoilage::moved_remainder(units + beside, age, gone).unwrap();
        units -= gone;
    }
    let (mut open, mut open_age) = (0_u64, 0_u128);
    for (day, need) in need.iter_mut().enumerate() {
        let day = u64::try_from(day).unwrap();
        if day < lot.from {
            continue;
        }
        if day > lot.from || lot.early {
            for (stock, beside, age, rate) in [
                (&mut units, beside, &mut age, lot.wear.rate),
                (&mut open, 0, &mut open_age, lot.open_rate),
            ] {
                let (gone, left) = spoilage::daily_loss(*stock + beside, *age, rate).unwrap();
                // What lies beside stays, as if all that is lost were the home's.
                *stock = stock.saturating_sub(gone);
                *age = left;
            }
        }
        let wanted = need.saturating_sub(open.into());
        let opened = wanted.div_ceil(lot.value.into()).min(units.into());
        let opened = u64::try_from(opened).unwrap();
        (age, open_age) = spoilage::transfer_remainders(
            (units + beside, age),
            (open, open_age),
            opened,
            lot.value,
        )
        .unwrap();
        units -= opened;
        open += opened * lot.value;
        let eaten = u64::try_from((*need).min(open.into())).unwrap();
        open_age -= spoilage::moved_remainder(open, open_age, eaten).unwrap();
        open -= eaten;
        *need -= u128::from(eaten);
    }
    need
}

fn lack(from: u64, days: u64, kcal: u128) -> Lack {
    Lack {
        from,
        days,
        kcal,
        pays: false,
    }
}

fn lot(units: u64, rate: u32, lost: u128) -> Lot {
    lot_beside(0, units, rate, lost)
}

/// The same beside so many units of others.
fn lot_beside(beside: u64, units: u64, rate: u32, lost: u128) -> Lot {
    let wear = Wear { lost, rate, beside };
    Lot::sure(units, BUSHEL, wear, rate)
}

/// The need of each day of thirty.
fn daily(kcal: u128) -> Vec<Lack> {
    vec![lack(0, 30, 30 * kcal)]
}

#[test]
fn ck894_a_lot_feeds_as_its_stock_does_day_by_day() {
    let wants = [
        daily(BUSHEL.into()),
        daily(12_345),
        vec![
            lack(2, 1, 9_999),
            lack(5, 20, 1_500_001),
            lack(40, 7, 700_000),
        ],
    ];
    let mut seen = 0;
    for lacks in &wants {
        for units in [0, 1, 7, 30, 55] {
            for rate in [0, 141, 20_000, 100_000, 1_000_000] {
                for lost in [0, 900_000] {
                    for (from, early) in [(0, false), (0, true), (6, false)] {
                        let lot = Lot {
                            from,
                            early,
                            ..lot(units, rate, if units == 0 { 0 } else { lost })
                        };
                        let fed = feed(&lot, lacks).unwrap();
                        let days = by_days(&lot, units, 1, lacks, 50);
                        let all: u128 = days.iter().sum();
                        assert_eq!(sum(&fed.lacks).unwrap(), all, "{lot:?} {lacks:?}");
                        // The first day that lacks anything is the same too.
                        let first = days.iter().position(|&kcal| kcal > 0);
                        let found = fed.lacks.first();
                        let found = found.map(|lack| {
                            let day = (1..=lack.days).find(|&day| lack.by(day).unwrap() > 0);
                            usize::try_from(lack.from + day.unwrap() - 1).unwrap()
                        });
                        assert_eq!(found, first, "{lot:?} {lacks:?}");
                        seen += 1;
                    }
                }
            }
        }
    }
    assert_eq!(seen, 450);
}

#[test]
fn ck894_what_a_lot_keeps_feeds_as_well_as_all_of_it_however_the_rest_leaves() {
    let mut more = 0;
    for lacks in [daily(BUSHEL.into()), vec![lack(1, 1, BUSHEL.into())]] {
        for rate in [0, 1, 141, 20_000, 100_000, 600_000, 900_000] {
            for lost in [0, 500_000, 799_999, 999_999] {
                for units in [1, 2, 10, 35, 400] {
                    let lot = lot(units, rate, lost);
                    let (kept, fed) = keep(&lot, &lacks).unwrap();
                    let given = |stay, steps| {
                        let days = by_days(&lot, stay, steps, &lacks, 31);
                        days.iter().sum::<u128>()
                    };
                    let all = given(units, 1);
                    assert!(sum(&fed.lacks).unwrap() >= all, "{lot:?}");
                    for steps in [1, 3, (units - kept).max(1)] {
                        assert_eq!(given(kept, steps), all, "{kept} of {lot:?}, {steps}");
                    }
                    let fewest = (0..=units).find(|&few| given(few, 1) == all).unwrap();
                    assert!(kept >= fewest, "{lot:?}");
                    if lost == 0 {
                        assert_eq!(kept, fewest, "{lot:?}");
                    }
                    more = more.max(kept - fewest);
                }
            }
        }
    }
    assert!(more <= 1, "{more}");
}

#[test]
fn ck894_the_age_left_behind_and_the_last_unit_count() {
    let tomorrow = vec![lack(1, 1, BUSHEL.into())];
    // Two together lose one. If one leaves, the other is left with the odd millionth and is lost.
    assert_eq!(keep(&lot(2, 600_000, 799_999), &tomorrow).unwrap().0, 2);
    // A little loss does not take the only one.
    assert_eq!(keep(&lot(1, 1, 0), &tomorrow).unwrap().0, 1);
    // One alone outlives a noon that takes nine of ten.
    assert_eq!(keep(&lot(10, 900_000, 0), &tomorrow).unwrap().0, 1);
    // Old losses count without any new ones, and what is lost before its day is not kept.
    assert_eq!(keep(&lot(2, 0, 1_500_000), &tomorrow).unwrap().0, 1);
    assert_eq!(keep(&lot(1, 0, 1_500_000), &tomorrow).unwrap().0, 0);
    // Where nobody knows whose unit goes first, all are kept as long as they may do.
    let shared = Lot {
        first: true,
        ..lot(1, 1, 0)
    };
    assert_eq!(keep(&shared, &tomorrow).unwrap().0, 1);
    assert_eq!(keep(&Lot { units: 5, ..shared }, &tomorrow).unwrap().0, 2);
}

#[test]
fn ck894_the_lot_that_rots_feeds_today_and_the_sound_one_the_other_days() {
    // A bushel a day for thirty days, one that loses a tenth a day and twenty-nine that lose nothing.
    let lots = [lot(29, 0, 0), lot(1, 100_000, 0)];
    let kept = hold(&lots, daily(BUSHEL.into())).unwrap();
    assert_eq!((kept.units, kept.lacks), (vec![29, 1], vec![]));
    // What it has lost already may take the last unit before its day.
    let old = [lot(1, 100_000, 950_000), lot(29, 0, 0)];
    let kept = hold(&old, vec![lack(1, 30, 30 * u128::from(BUSHEL))]).unwrap();
    assert_eq!(kept.units, [0, 29]);
    assert_eq!(kept.lacks, [lack(30, 1, BUSHEL.into())]);
}

#[test]
fn ck894_grain_that_is_held_for_others_loses_with_the_rest() {
    for lacks in [
        daily(BUSHEL.into()),
        vec![lack(20, 1, 4 * u128::from(BUSHEL))],
    ] {
        for rate in [0, 200, 20_000, 250_000] {
            for lost in [0, 999_999] {
                for beside in [1, 14, 90] {
                    for units in [1, 2, 10, 35, 400] {
                        let lot = lot_beside(beside, units, rate, lost);
                        let given = |stay, steps| {
                            let days = by_days(&lot, stay, steps, &lacks, 31);
                            days.iter().sum::<u128>()
                        };
                        let all = given(units, 1);
                        assert_eq!(sum(&feed(&lot, &lacks).unwrap().lacks).unwrap(), all);
                        // What it keeps is sure to do as well as all of it.
                        let (kept, fed) = keep(&lot, &lacks).unwrap();
                        assert!(kept == units || sum(&fed.lacks).unwrap() <= all, "{lot:?}");
                        for steps in [1, 3] {
                            let real = given(kept, steps);
                            assert!(real <= sum(&fed.lacks).unwrap(), "{kept} of {lot:?}");
                        }
                        // What a claim sets aside goes on losing beside it.
                        let rest =
                            ck_economy::internal::consumption_tests::lot_without(&lot, units / 2)
                                .unwrap();
                        assert_eq!(rest.wear.beside, beside + units / 2);
                        assert_eq!(rest.wear.lost, lost);
                    }
                }
            }
        }
    }
}

#[test]
fn ck894_a_share_counts_on_no_more_than_any_division_leaves_it() {
    // Three owners with 14, 14 and 72 hundredths have 2, 2 and 12 of sixteen. After a noon that takes a quarter they have 2, 2 and 8.
    let weights = [14_u64, 14, 72];
    for stock in [16_u64, 50, 101] {
        for rate in [200, 20_000, 250_000] {
            let at_worst = |stock: u64, weight: u64| stock * weight / 100;
            for weight in weights {
                let units = (stock * weight).div_ceil(100);
                let mine = lot_beside(stock - units, units, rate, 0);
                let mine = Lot {
                    first: true,
                    ..mine
                };
                let (mut left, mut age) = (stock, 0);
                for day in 1..30 {
                    let (gone, rest) = spoilage::daily_loss(left, age, rate).unwrap();
                    (left, age) = (left - gone, rest);
                    let wanted = u128::from(units * BUSHEL);
                    let lacks = feed(&mine, &[lack(day, 1, wanted)]).unwrap().lacks;
                    let counted = wanted - sum(&lacks).unwrap();
                    let real = at_worst(left, weight) * BUSHEL;
                    assert!(counted <= u128::from(real), "{stock} {rate} {weight} {day}");
                }
            }
        }
    }
}
