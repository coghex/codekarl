//! Prepared reach answers, compared with the old connected walk and filter.

use super::*;
use crate::game::trade_ways::{Key, TradeRoutes};
use ck_economy::Paces;

fn key(party: &Party) -> Key {
    (
        party.profile.clone(),
        party.boat_only,
        Modes::BOTH.usual_paces(),
    )
}

fn old_destinations(
    ways: &mut NetworkWays,
    home: &str,
    party: &Party,
) -> Result<Vec<String>, String> {
    let key = key(party);
    let slot = (home.to_owned(), key.clone());
    if let Some(found) = ways.reached.get(&slot) {
        return Ok(found.clone());
    }
    let graph = ways.graph(&key, party)?;
    let near = ways.neighbourhood(home).to_vec();
    let nodes: Vec<_> = near.iter().map(|(_, node)| *node).collect();
    let linked = graph.connected(ways.node(home)?, &nodes)?;
    let kept: std::collections::BTreeSet<_> = near
        .iter()
        .zip(linked)
        .filter(|(_, linked)| *linked)
        .map(|((name, _), _)| name.as_str())
        .collect();
    let found: Vec<_> = ways
        .places
        .iter()
        .filter(|(name, _)| kept.contains(name.as_str()))
        .map(|(name, _)| name.clone())
        .collect();
    ways.reached.insert(slot, found.clone());
    Ok(found)
}

fn old_candidates(
    ways: &mut NetworkWays,
    home: &str,
    party: &Party,
    fastest: Paces,
    limit: u64,
) -> Result<Option<Vec<String>>, String> {
    let allowed = (u128::from(limit) + u128::from(ways.network.rules.screen_margin_hours))
        * 3600
        * u128::from(fastest.land.max(fastest.water));
    let within = ways.network.reach.limit_m(limit);
    let mut kept = Vec::new();
    for place in old_destinations(ways, home, party)? {
        let near = ways
            .near_m
            .get(&(home.to_owned(), place.clone()))
            .is_some_and(|metres| u64::from(*metres) <= within);
        if !near {
            continue;
        }
        let out = ways.stored_seconds(home, &place, party, false)?;
        let back = ways.stored_seconds(home, &place, party, true)?;
        if let (Some(out), Some(back)) = (out, back)
            && out.saturating_add(back).saturating_mul(1000) <= allowed
        {
            kept.push(place);
        }
    }
    Ok(Some(kept))
}

type PendingRow = ((String, Key), u64, usize, Vec<u8>);
fn pending_rows(ways: &NetworkWays) -> Vec<PendingRow> {
    ways.pending
        .iter()
        .map(|(slot, answer)| (slot.clone(), answer.node, answer.len, answer.bits.clone()))
        .collect()
}

fn tally(watch: &SearchWatch) -> [u64; 7] {
    let c = counts(watch);
    [
        c.forward,
        c.reverse,
        c.settled,
        c.planners,
        c.journeys,
        c.clips,
        c.cut_calls,
    ]
}

#[test]
fn ck637_prepared_destinations_and_candidates_match_old_walk_on_both_pools() {
    let (scenario, rules, states) = fixture();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let (mut ways, watch) = ways_of(&scenario, &rules, &states);
                let (mut control, control_watch) = ways_of(&scenario, &rules, &states);
                // Use the network's reverse order rather than the neighbourhood's
                // node order, with a duplicate home mapped to a different node.
                for store in [&mut ways, &mut control] {
                    store.places.reverse();
                    let duplicate = (store.places[0].0.clone(), store.places[1].1);
                    store.places.push(duplicate);
                    let empty = store.places[2].0.clone();
                    store.near.insert(empty, Vec::new());
                }
                let home = ways.places[0].0.clone();
                let cart = party("cart");
                let cart_key = key(&cart);
                let first_node = ways.node(&home).unwrap();
                // This direction is already present. The other one still prepares
                // the pair and supplies its two-way answer.
                ways.routes_of(&home, &cart_key, &cart, false).unwrap();
                control.routes_of(&home, &cart_key, &cart, false).unwrap();
                ways.prepare().unwrap();
                control.prepare().unwrap();
                control.pending.clear();
                let route_snapshot = snapshot(&ways);
                assert_eq!(route_snapshot, snapshot(&control));
                assert_eq!(ways.pending[&(home.clone(), cart_key)].node, first_node);
                let slots: Vec<_> = ways.pending.keys().cloned().collect();
                assert!(!slots.is_empty());
                assert!(slots.iter().any(|(_, key)| key.1));
                assert!(slots.iter().any(|(_, key)| !key.1));
                let mut saw_empty = false;
                let mut saw_landing = false;
                for (home, key) in slots {
                    let slot = (home.clone(), key.clone());
                    let party = Party {
                        profile: key.0.clone(),
                        boat_only: key.1,
                    };
                    let near = ways.neighbourhood(&home);
                    let nodes: Vec<_> = near.iter().map(|(_, node)| *node).collect();
                    let node = ways.node(&home).unwrap();
                    let graph = ways.graph(&key, &party).unwrap();
                    let answer = &ways.pending[&slot];
                    assert!(answer.matches(node, nodes.len()));
                    assert_eq!(answer.bits.len(), nodes.len().div_ceil(8));
                    assert_eq!(answer.linked(), graph.connected(node, &nodes).unwrap());
                    saw_empty |= nodes.is_empty();
                    if key.1 {
                        let route_key = (home.clone(), key.clone(), false);
                        if let Some(routes) = ways.store().usual(&route_key) {
                            saw_landing |= nodes
                                .iter()
                                .filter_map(|node| routes.to(*node))
                                .any(|path| ends_with_a_landing(&graph, path));
                        }
                    }
                    let expected = old_destinations(&mut control, &home, &party).unwrap();
                    assert!(!ways.reached.contains_key(&slot));
                    assert_eq!(ways.destinations(&home, &party).unwrap(), expected);
                    assert!(!ways.pending.contains_key(&slot));
                    assert_eq!(ways.reached.get(&slot), Some(&expected));
                    assert_eq!(ways.destinations(&home, &party).unwrap(), expected);
                    let pace = Paces {
                        land: 1300,
                        water: 1000,
                    };
                    assert_eq!(
                        ways.candidates(&home, &party, pace, 1000),
                        old_candidates(&mut control, &home, &party, pace, 1000)
                    );
                }
                assert!(saw_empty);
                assert!(
                    saw_landing,
                    "the fixture includes boat-only terminal landings"
                );
                assert!(ways.pending.is_empty());
                assert_eq!(
                    ways.destinations("missing-home", &cart),
                    old_destinations(&mut control, "missing-home", &cart)
                );
                assert_eq!(snapshot(&ways), route_snapshot);
                assert_eq!(snapshot(&ways), snapshot(&control));
                assert_eq!(tally(&watch), tally(&control_watch));
            });
    }
}

#[test]
fn ck637_prepared_one_way_keeps_outbound_goals() {
    let (scenario, rules, states) = fixture();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let (mut ways, _) = ways_of(&scenario, &rules, &states);
                let (mut control, _) = ways_of(&scenario, &rules, &states);
                let cart = party("cart");
                let home = ways
                    .places
                    .iter()
                    .map(|(name, _)| name.clone())
                    .find(|home| {
                        !old_destinations(&mut control, home, &cart)
                            .unwrap()
                            .is_empty()
                    })
                    .unwrap();
                let other = old_destinations(&mut control, &home, &cart).unwrap()[0].clone();
                control.reached.clear();
                for store in [&mut ways, &mut control] {
                    let node = store.node(&home).unwrap();
                    for (party, key) in store.kinds() {
                        let graph = store.graph(&key, &party).unwrap();
                        store.graphs.insert(key, Arc::new(graph.cut_into(node)));
                    }
                    store.prepare().unwrap();
                }
                control.pending.clear();
                let slot = (home.clone(), key(&cart));
                assert!(ways.pending[&slot].linked().iter().all(|linked| !*linked));
                assert_eq!(
                    ways.destinations(&home, &cart),
                    old_destinations(&mut control, &home, &cart)
                );
                assert!(ways.reached[&slot].is_empty());
                let node = ways.node(&other).unwrap();
                let out = (home.clone(), key(&cart), false);
                let back = (home.clone(), key(&cart), true);
                assert!(ways.store().usual(&out).unwrap().to(node).is_some());
                assert!(ways.store().usual(&back).unwrap().to(node).is_none());
                assert_eq!(snapshot(&ways), snapshot(&control));
            });
    }
}

#[test]
fn ck637_pending_lifetime_across_prepare_begin_failure_and_staging() {
    let (scenario, rules, states) = fixture();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let (mut ways, watch) = ways_of(&scenario, &rules, &states);
                let (mut lazy, _) = ways_of(&scenario, &rules, &states);
                ways.prepare().unwrap();
                let slot = ways.pending.keys().next().unwrap().clone();
                let party = Party {
                    profile: slot.1.0.clone(),
                    boat_only: slot.1.1,
                };
                let found = ways.destinations(&slot.0, &party).unwrap();
                assert_eq!(found, old_destinations(&mut lazy, &slot.0, &party).unwrap());
                let held = pending_rows(&ways);
                assert!(!held.is_empty());
                let before = tally(&watch);
                ways.begin(states.clone()).unwrap();
                ways.prepare().unwrap();
                assert_eq!(pending_rows(&ways), held);
                assert_eq!(tally(&watch), before);
                let mut worn = states.clone();
                for state in worn.values_mut() {
                    state.condition = state.condition.saturating_sub(1);
                }
                assert_ne!(states, worn);
                ways.begin(worn.clone()).unwrap();
                assert!(ways.pending.is_empty());
                assert_eq!(ways.reached[&slot], found);
                assert_eq!(ways.destinations(&slot.0, &party).unwrap(), found);
                ways.prepare().unwrap();
                assert!(!ways.pending.contains_key(&slot));
                assert!(!ways.pending.is_empty());

                // A later item's failure preserves installed earlier routes, but
                // publishes none of the pending reach answers from that attempt.
                let (mut broken, _) = ways_of(&scenario, &rules, &states);
                broken.places.push(("invalid".into(), u64::MAX));
                assert_eq!(broken.prepare().unwrap_err(), "unknown starting node");
                assert!(broken.store().searches() > 0);
                assert!(broken.pending.is_empty());
                broken.places.pop();
                broken.prepare().unwrap(); // all good directions already held
                assert!(broken.pending.is_empty());
                let (mut serial, _) = ways_of(&scenario, &rules, &states);
                assert_eq!(
                    broken.destinations(&slot.0, &party),
                    old_destinations(&mut serial, &slot.0, &party)
                );
                let mut broken = broken.eager();
                broken.places.push(("invalid".into(), u64::MAX));
                assert_eq!(
                    broken.begin(worn.clone()).unwrap_err(),
                    "unknown starting node"
                );
                assert!(broken.pending.is_empty());
                assert!(broken.graphs.is_empty());
                assert_eq!(broken.store().searches(), 0);
                assert_eq!(broken.reached[&slot], found);
                broken.places.pop();
                broken.begin(worn.clone()).unwrap();
                assert!(!broken.pending.is_empty());
                assert!(!broken.pending.contains_key(&slot));

                // Staging a refused load does not replace the running ways. Only
                // install_staged makes the fresh prepared state visible.
                let routes = TradeRoutes::new(network(scenario.clone(), rules.clone(), WIDE_KM));
                routes.lock().begin(states.clone()).unwrap();
                routes.lock().destinations(&slot.0, &party).unwrap();
                let held = pending_rows(&routes.lock());
                let routes_before = snapshot(&routes.lock());
                routes.stage(worn.clone()).unwrap();
                assert_eq!(pending_rows(&routes.lock()), held);
                assert_eq!(snapshot(&routes.lock()), routes_before);
                assert_eq!(routes.lock().reached[&slot], found);
                routes.stage(states.clone()).unwrap();
                assert!(routes.install_staged());
                assert!(routes.lock().reached.is_empty());
                assert!(routes.lock().pending.contains_key(&slot));
                assert_eq!(routes.lock().destinations(&slot.0, &party).unwrap(), found);
            });
    }
}
