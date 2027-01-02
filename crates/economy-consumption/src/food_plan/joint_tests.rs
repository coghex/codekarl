use super::*;

#[test]
fn ck895_what_an_owner_keeps_does_not_change_when_others_give() {
    let mut moved = 0;
    for shares in [
        vec![1, 1],
        vec![14, 14, 72],
        vec![5, 0, 3, 1],
        vec![999, 1],
        vec![6, 6, 2],
    ] {
        for there in 0..60_u64 {
            let lots = wide_shares(there.into(), &shares).unwrap();
            let lots: Vec<u64> = lots.iter().map(|&lot| lot.try_into().unwrap()).collect();
            for needy in 0..shares.len() {
                for need in 0..=lots[needy] {
                    let needs = [(needy, need)];
                    let needs = if need > 0 { &needs[..] } else { &[] };
                    let kept = stays(&lots, &shares, needs).unwrap();
                    assert!(kept[needy] >= need);
                    assert!(kept.iter().zip(&lots).all(|(kept, lot)| kept <= lot));
                    // One after the other gives all it may, and each finds the same as at first.
                    let mut left = lots.clone();
                    for owner in 0..shares.len() {
                        moved += left[owner] - kept[owner];
                        left[owner] = kept[owner];
                        assert_eq!(stays(&left, &shares, needs).unwrap(), kept, "{lots:?}");
                        let next = wide_shares(left.iter().sum::<u64>().into(), &shares);
                        assert!(next.unwrap()[needy] >= need.into(), "{lots:?} {need}");
                    }
                }
            }
        }
    }
    assert!(moved > 10_000, "{moved}");
}

#[test]
fn ck895_one_owner_at_most_may_give_its_last_resort_for_food() {
    let mut given = 0;
    for shares in [
        vec![1, 1],
        vec![14, 14, 72],
        vec![5, 0, 3, 1],
        vec![6, 6, 2],
    ] {
        for there in 0..40_u64 {
            let lots = wide_shares(there.into(), &shares).unwrap();
            let lots: Vec<u64> = lots.iter().map(|&lot| lot.try_into().unwrap()).collect();
            for parts in [[4, 4, 4, 4], [1, 2, 3, 4], [4, 0, 2, 1], [0, 3, 0, 0]] {
                let needs: Vec<u64> = lots
                    .iter()
                    .zip(parts)
                    .map(|(lot, part)| lot * part / 4)
                    .collect();
                let mut givers = 0;
                for pop in 0..shares.len() {
                    // A part of what it needs is promised to the mill, and that stays.
                    let promised = needs[pop] / 3;
                    let others = needs.iter().copied().enumerate();
                    let others: Vec<_> = others.filter(|row| row.0 != pop && row.1 > 0).collect();
                    let own = (needs[pop], needs[pop] - promised);
                    let (kept, may) =
                        kept_beside(&lots, &shares, others.clone(), pop, own).unwrap();
                    assert!(kept >= needs[pop] && may <= needs[pop] - promised);
                    // All the free units of all the owners are gone too.
                    let rows: Vec<_> = needs
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|row| row.1 > 0)
                        .collect();
                    let left: u64 = stays(&lots, &shares, &rows).unwrap().iter().sum();
                    for gone in 0..=may {
                        let next = wide_shares((left - gone).into(), &shares).unwrap();
                        assert!(
                            others
                                .iter()
                                .all(|&(other, need)| next[other] >= need.into())
                        );
                        assert!(next[pop] >= promised.into());
                    }
                    givers += usize::from(may > 0);
                    given += may;
                }
                assert!(givers <= 1, "{lots:?} {needs:?}");
            }
        }
    }
    assert!(given > 200, "{given}");
}
