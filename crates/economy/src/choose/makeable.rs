//! What a vehicle a trader lacks can be made of at its place in this hour, and from whom (CK-731).

use super::{
    BTreeMap, CachedPlace, DataError, EconomyState, LookTaste, Looker, PlaceState, Rules,
    look_taste, missing_data, price, swap, trade,
};

/// One good or kind of animal in a vehicle: how much of it, and how much of that is the trader's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The good's or the species' index.
    pub(crate) index: usize,
    pub(crate) units: u64,
    pub(crate) own: u64,
}

/// What one vehicle is to be made of. Its order asks for exactly this.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VehicleParts {
    pub(crate) goods: Vec<Part>,
    pub(crate) animals: Vec<Part>,
}

/// What the look reads of a place's supply that is the same for every trader there.
pub(super) struct PlaceSupply {
    /// What the waiting jobs of all its households still lack, by good and by species.
    lacked: (Vec<u64>, Vec<u64>),
    /// The heads each building's herds have for others, by building and species.
    heads: Vec<Vec<u64>>,
    /// Frozen locked supply view when estate locks are non-empty; `None` means read `place` directly.
    locked_view: Option<PlaceState>,
    /// Precomputed building market sells of all but food for `makeable_at`.
    sells: Vec<Vec<u128>>,
    /// Precomputed contract ownership shares per building (`OwnershipRead::Contract`), matching `trade::take` (`resolve_owner_shares`).
    resolved_ownership: Vec<Vec<u64>>,
    /// Precomputed existing ownership shares per building (`OwnershipRead::Existing`), matching `owner_shares_readonly` head exclusion.
    existing_ownership: Vec<Vec<u64>>,
    /// Unlocked herds per building (from `locked_view` or `place`).
    unlocked_herds: Vec<Vec<u64>>,
    /// Heads already in harness per `(species, pop)`.
    harnessed: Vec<Vec<u64>>,
    /// Maximum goods and animals any vehicle build could request.
    most_needed: (Vec<u64>, Vec<u64>),
}

impl PlaceSupply {
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        let (goods, animals) = trade::lacks(rules, place);
        let total = |rows: Vec<Vec<u64>>, width| {
            rows.iter().fold(vec![0_u64; width], |mut sum, row| {
                for (sum, units) in sum.iter_mut().zip(row) {
                    *sum = sum.saturating_add(*units);
                }
                sum
            })
        };
        let locked_view = if locks.is_empty() {
            None
        } else {
            Some(
                locks
                    .supply_view(place, rules)
                    .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?,
            )
        };
        let supply_ref = locked_view.as_ref().unwrap_or(place);
        let sells = crate::building_market_sells(rules, supply_ref, &place.prices_milli)?;
        let mut contract_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        crate::ownership_shares::owner_shares_readonly_all_into(
            place,
            crate::ownership_shares::OwnershipRead::Contract,
            &mut contract_memo,
        )?;
        let resolved_ownership = contract_memo.into_shares();
        let existing_ownership = crate::ownership_shares::owner_shares_readonly_all(place)?
            .into_iter()
            .map(|(shares, _)| shares)
            .collect();
        let unlocked_herds = supply_ref
            .buildings
            .iter()
            .map(|building| building.herds.clone())
            .collect();
        let harnessed = (0..rules.herd_species.len())
            .map(|species| trade::in_harness(place, species))
            .collect();
        Ok(Self {
            lacked: (
                total(goods, rules.goods.len()),
                total(animals, rules.herd_species.len()),
            ),
            heads: heads_for_others_with_supply(rules, place, supply_ref, locks)?,
            locked_view,
            sells,
            resolved_ownership,
            existing_ownership,
            unlocked_herds,
            harnessed,
            most_needed: most_needed(rules)?,
        })
    }
}

/// The heads of each herd above the number it normally keeps and above its owners' standing reserve, by building and species, as the
/// market offers them.
pub(super) fn heads_for_others(
    rules: &Rules,
    place: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<Vec<u64>>, DataError> {
    let supply = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?,
        )
    };
    heads_for_others_with_supply(rules, place, supply.as_ref().unwrap_or(place), locks)
}

fn heads_for_others_with_supply(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<Vec<u64>>, DataError> {
    let fail = |problem: &'static str| missing_data("trade.look".into(), problem);
    let status = crate::status::herd_plan_with_locks(rules, place, locks, true)
        .ok_or_else(|| fail("invalid status herd plan"))?;
    place
        .buildings
        .iter()
        .enumerate()
        .map(|(index, building)| {
            let view = &supply.buildings[index];
            crate::herd_levels(rules, view)?
                .into_iter()
                .enumerate()
                .map(|(species, (above, _))| {
                    let resource = crate::contracts::Resource::Herd(
                        u32::try_from(species).map_err(|_| fail("herd index overflow"))?,
                    );
                    let unlocked = locks
                        .building_available(
                            index,
                            resource,
                            building.herds.get(species).copied().unwrap_or(0),
                        )
                        .ok_or_else(|| fail("invalid estate herd lock"))?;
                    Ok(above.min(unlocked.saturating_sub(status.reserve[index][species])))
                })
                .collect()
        })
        .collect()
}

/// What a trader can have of a good or a species in this hour: its own, as an order of its would take it, and the others'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Supply {
    pub(super) own: u128,
    pub(super) others: u128,
}

impl Supply {
    /// Takes the units for a part, the trader's own first; nothing if there are too few.
    fn draw(&mut self, index: usize, units: u64) -> Option<Part> {
        let own = self.own.min(u128::from(units));
        let bought = u128::from(units) - own;
        self.others = self.others.checked_sub(bought)?;
        self.own -= own;
        Some(Part {
            index,
            units,
            own: u64::try_from(own).ok()?,
        })
    }
}

/// What a trader can make a vehicle of in this hour, and what it has to pay with.
pub(super) struct Makeable {
    pub(super) goods: Vec<Supply>,
    pub(super) animals: Vec<Supply>,
    /// What the trader could offer, by good.
    pub(super) spare: Vec<u128>,
}

impl Makeable {
    /// The parts of these vehicles, made together from what there is, or nothing if they cannot all be made or the trader cannot pay
    /// for what is not its own. What is named comes first, over all the vehicles; then each category is filled with the one good that
    /// costs least of those there is enough of, equal costs in the goods' order.
    pub(super) fn parts(
        &self,
        rules: &Rules,
        place: &PlaceState,
        kinds: &[usize],
    ) -> Result<Option<Vec<VehicleParts>>, DataError> {
        let (mut goods, mut animals) = (self.goods.clone(), self.animals.clone());
        let mut vehicles = vec![VehicleParts::default(); kinds.len()];
        for (vehicle, kind) in vehicles.iter_mut().zip(kinds) {
            let kind = &rules.vehicles[*kind];
            for input in kind.inputs.iter().filter(|input| input.category.is_none()) {
                let id = input.good.as_deref().ok_or_else(|| {
                    missing_data(format!("vehicles.{}", kind.id), "an input names nothing")
                })?;
                let good = trade::good_index(rules, id)?;
                let Some(part) = goods[good].draw(good, input.amount) else {
                    return Ok(None);
                };
                vehicle.goods.push(part);
            }
            for animal in &kind.animals {
                let species = species_index(rules, &animal.species)?;
                let Some(part) = animals[species].draw(species, animal.count) else {
                    return Ok(None);
                };
                vehicle.animals.push(part);
            }
        }
        for (vehicle, kind) in vehicles.iter_mut().zip(kinds) {
            for input in &rules.vehicles[*kind].inputs {
                let Some(category) = &input.category else {
                    continue;
                };
                let cheapest = rules
                    .goods
                    .iter()
                    .enumerate()
                    .filter_map(|(good, item)| {
                        let units = item.units_for_category(category, input.amount)?;
                        let supply = goods[good];
                        (supply.own.saturating_add(supply.others) >= units)
                            .then(|| (units.saturating_mul(price(place, good)), good, units))
                    })
                    .min();
                let part = cheapest.and_then(|(_, good, units)| {
                    goods[good].draw(good, u64::try_from(units).ok()?)
                });
                let Some(part) = part else {
                    return Ok(None);
                };
                vehicle.goods.push(part);
            }
        }
        Ok(self.pays(rules, place, &vehicles)?.then_some(vehicles))
    }

    /// Whether what the trader has left to offer, once its own parts are set aside, is worth what has to be bought.
    fn pays(
        &self,
        rules: &Rules,
        place: &PlaceState,
        vehicles: &[VehicleParts],
    ) -> Result<bool, DataError> {
        let mut left = self.spare.clone();
        let mut bought = 0_u128;
        let mut set_aside = |good: usize, part: &Part| {
            left[good] = left[good].saturating_sub(u128::from(part.own));
            let units = u128::from(part.units - part.own);
            bought = bought.saturating_add(units.saturating_mul(price(place, good)));
        };
        for vehicle in vehicles {
            for part in &vehicle.goods {
                set_aside(part.index, part);
            }
            for part in &vehicle.animals {
                let id = &rules.herd_species[part.index].animal;
                set_aside(trade::good_index(rules, id)?, part);
            }
        }
        let offered = left.iter().enumerate().fold(0_u128, |sum, (good, units)| {
            sum.saturating_add(units.saturating_mul(price(place, good)))
        });
        Ok(offered >= bought)
    }
}

fn species_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == id)
        .ok_or_else(|| missing_data(format!("animals.{id}"), "species is missing"))
}

impl Looker<'_> {
    /// What the trader can make a vehicle of in this hour. Its own part is found by a trial draw of what an order would take, on a copy
    /// of its place.
    pub(super) fn makeable_at(
        &mut self,
        home: usize,
        pop: usize,
        view: &swap::TraderView,
    ) -> Result<Makeable, DataError> {
        let (rules, state): (&Rules, &EconomyState) = (self.rules, self.state);
        let place = &state.places[home];
        let latitude = self.cache.latitudes[home];
        let entry: &CachedPlace = self.cache.place_entry(rules, state, home)?;
        let supply = entry.supply(rules, place)?;
        let supply_view = supply.locked_view.as_ref().unwrap_or(place);
        let day = if trade::wants_food(rules, &supply.most_needed.0) {
            look_taste(rules, state, place, latitude)?
        } else {
            None
        };
        let taste = day.as_ref().map(LookTaste::snapshot);
        let (own_goods, own_animals) = trade::preview_take_for_vehicle(
            rules,
            place,
            supply_view,
            &place.prices_milli,
            pop,
            &supply.most_needed.0,
            &supply.most_needed.1,
            &entry.locks,
            &supply.sells,
            &supply.resolved_ownership,
            &supply.unlocked_herds,
            &supply.harnessed,
            entry.snapshot.food(),
            taste.as_ref(),
        )?;
        let mut heads = vec![0_u128; rules.herd_species.len()];
        for (building, row) in supply.heads.iter().enumerate() {
            let shares = &supply.existing_ownership[building];
            if shares.get(pop).is_some_and(|share| *share > 0) {
                continue;
            }
            for (sum, heads) in heads.iter_mut().zip(row) {
                *sum = sum.saturating_add(u128::from(*heads));
            }
        }
        let without = |offered: u128, lacked: &u64| offered.saturating_sub(u128::from(*lacked));
        Ok(Makeable {
            goods: entry
                .snapshot
                .place_totals()
                .1
                .iter()
                .zip(&view.spare)
                .zip(own_goods.iter().zip(&supply.lacked.0))
                .map(|((offered, spare), (own, lacked))| Supply {
                    own: u128::from(*own),
                    others: without(offered.saturating_sub(*spare), lacked),
                })
                .collect(),
            animals: heads
                .into_iter()
                .zip(own_animals.iter().zip(&supply.lacked.1))
                .map(|(heads, (own, lacked))| Supply {
                    own: u128::from(*own),
                    others: without(heads, lacked),
                })
                .collect(),
            spare: view.spare.clone(),
        })
    }
}

/// The most of each good and species that all kinds of vehicle together could ask for.
fn most_needed(rules: &Rules) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let mut goods = vec![0_u64; rules.goods.len()];
    let mut animals = BTreeMap::<usize, u64>::new();
    for kind in &rules.vehicles {
        for input in &kind.inputs {
            for (good, most) in rules.goods.iter().zip(&mut goods) {
                let units = match (&input.category, &input.good) {
                    (Some(category), _) => good.units_for_category(category, input.amount),
                    (None, id) => {
                        (id.as_ref() == Some(&good.id)).then_some(u128::from(input.amount))
                    }
                };
                *most = most.saturating_add(
                    units.map_or(0, |units| u64::try_from(units).unwrap_or(u64::MAX)),
                );
            }
        }
        for animal in &kind.animals {
            let most = animals
                .entry(species_index(rules, &animal.species)?)
                .or_default();
            *most = most.saturating_add(animal.count);
        }
    }
    let animals = (0..rules.herd_species.len())
        .map(|species| animals.get(&species).copied().unwrap_or(0))
        .collect();
    Ok((goods, animals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Parity test verifies building good draw, herd lock subtraction, and harness accounting."
    )]
    fn preview_take_for_vehicle_matches_full_take_with_locks_and_herds() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 2);
        let (needed_goods, needed_animals) = most_needed(&rules).unwrap();
        let first_needed = needed_goods
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one good");
        let second_needed = needed_goods
            .iter()
            .enumerate()
            .skip(first_needed + 1)
            .find_map(|(i, &n)| (n > 0).then_some(i))
            .unwrap_or(first_needed);
        let needed_species = needed_animals
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one animal species");

        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.pops[0].stock[first_needed] = 5;
        place.buildings[farm].stock[first_needed] = 200;
        place.buildings[farm].stock[second_needed] = 200;
        // Three physical heads with two locked leaves one unlocked head; combined with pop 0's
        // one harnessed head under equal ownership, pop 0's net share is 0 and pop 1's share is 1,
        // making both herd-lock subtraction and harness accounting independently observable.
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[needed_species] = 3;

        // Add an existing harness vehicle owned by pop 0 to exercise harness share accounting.
        let mut harness_animals = vec![0_u64; rules.herd_species.len()];
        harness_animals[needed_species] = 1;
        place.trade.vehicles.push(crate::Vehicle {
            number: 1,
            kind: 0,
            pop: 0,
            free: true,
            materials: Some(crate::VehicleMaterials {
                goods: vec![0; rules.goods.len()],
                animals: harness_animals,
            }),
        });

        // Add estate locks on pop 0's personal stock AND on the farm's herd so locked_view is exercised.
        let mut book = crate::contracts::ContractBook::default();
        let mut hold = crate::contracts::EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            ..Default::default()
        };
        hold.personal
            .insert(u32::try_from(first_needed).unwrap(), 2);
        hold.buildings.insert(
            u32::try_from(farm).unwrap(),
            BTreeMap::from([(
                crate::contracts::Resource::Herd(u32::try_from(needed_species).unwrap()),
                2,
            )]),
        );
        book.estates.insert(7, hold);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();

        let supply = PlaceSupply::new(&rules, &place, &locks).unwrap();
        let supply_view = supply.locked_view.as_ref().unwrap_or(&place);
        let prices = &place.prices_milli;
        let food = crate::food_lots::PlaceFood::now(&rules, supply_view, prices, None).unwrap();
        let mut saw_building_good_draw = false;
        let mut saw_animal_draw = false;
        for pop in 0..place.pops.len() {
            let preview = trade::preview_take_for_vehicle(
                &rules,
                &place,
                supply_view,
                &place.prices_milli,
                pop,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &supply.sells,
                &supply.resolved_ownership,
                &supply.unlocked_herds,
                &supply.harnessed,
                &food,
                None,
            )
            .unwrap();
            let full = trade::take(
                &rules,
                &mut place.clone(),
                &place.prices_milli,
                pop,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &vec![0; rules.goods.len()],
                &mut crate::spoilage::Ages::default(),
                true,
                &mut crate::food_lots::FoodStore::plain(
                    &rules,
                    &place,
                    &locks,
                    &place.prices_milli,
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(preview, (full.goods, full.animals));
            if pop == 0 {
                assert_eq!(
                    preview.1[needed_species], 0,
                    "herd lock + harness must leave pop 0 with 0 drawable heads"
                );
            } else {
                assert_eq!(
                    preview.1[needed_species], 1,
                    "herd lock + harness must leave pop 1 with 1 drawable head"
                );
                saw_animal_draw = true;
            }
            if preview.0[first_needed] > 3 || preview.0[second_needed] > 0 {
                saw_building_good_draw = true;
            }
        }
        assert!(
            saw_building_good_draw,
            "fixture must exercise nonzero building good draw"
        );
        assert!(saw_animal_draw, "fixture must exercise nonzero animal draw");
    }

    #[test]
    fn makeable_ownership_modes_preserve_ruin_contract_and_existing_head_exclusion() {
        let rules = crate::fixtures::shipped();
        let (needed_goods, needed_animals) = most_needed(&rules).unwrap();
        let good = needed_goods
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one good");
        let species = needed_animals
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one animal species");

        let mut place = crate::fixtures::place(&rules, 3);
        place.pops[0].id = 10;
        place.pops[1].id = 20;
        place.pops[2].id = 30;
        place.pops[0].workers = 5;
        place.pops[1].workers = 3;
        place.pops[2].workers = 0;
        place.pops[2].dependents = 0;
        place.pops[2].cells = crate::population::Population::default();

        // Collapsed unstaffed ruin with saved ruin_owners (pop 0 and pop 1), while live
        // opening/paused/heir claims point to pop 1 only. Under Contract mode (trade::take),
        // pop 0 owns 333 of the ruin and 625 of the dependent storehouse; under Existing mode
        // (owner_shares_readonly / head exclusion), pop 0 owns 0 of both and pop 1 owns 1000.
        let ruin = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[ruin].condition.ruins_only = true;
        place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 1), (1, 2), (2, 999)]);
        place.buildings[ruin].opening_owner = Some(1);
        place.buildings[ruin].paused_owners = BTreeMap::from([(1, 1000)]);
        place.buildings[ruin].heir = Some(1);
        place.buildings[ruin].herds = vec![0; rules.herd_species.len()];
        place.buildings[ruin].herds[species] = 20;

        let house = crate::swap_tests::storehouse(&rules, &mut place);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[good] = 200;
        place.buildings[house].stock[good] = 200;

        let locks = crate::contracts::PlaceEstateLocks::default();
        let supply = PlaceSupply::new(&rules, &place, &locks).unwrap();

        // Contract mode gives pop 0 ownership of the dependent storehouse, matching trade::take.
        assert!(supply.resolved_ownership[house][0] > 0);
        assert_eq!(supply.existing_ownership[house][0], 0);
        assert_eq!(supply.existing_ownership[ruin][0], 0);
        assert_eq!(supply.existing_ownership[ruin][1], 1000);

        let supply_view = supply.locked_view.as_ref().unwrap_or(&place);
        let prices = &place.prices_milli;
        let food = crate::food_lots::PlaceFood::now(&rules, supply_view, prices, None).unwrap();
        for pop in 0..3 {
            let preview = trade::preview_take_for_vehicle(
                &rules,
                &place,
                supply_view,
                &place.prices_milli,
                pop,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &supply.sells,
                &supply.resolved_ownership,
                &supply.unlocked_herds,
                &supply.harnessed,
                &food,
                None,
            )
            .unwrap();
            let full = trade::take(
                &rules,
                &mut place.clone(),
                &place.prices_milli,
                pop,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &vec![0; rules.goods.len()],
                &mut crate::spoilage::Ages::default(),
                true,
                &mut crate::food_lots::FoodStore::plain(
                    &rules,
                    &place,
                    &locks,
                    &place.prices_milli,
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(preview, (full.goods, full.animals), "pop {pop}");
            if pop == 0 {
                assert!(
                    preview.0[good] > 0,
                    "pop 0 must draw from the dependent storehouse under Contract ownership"
                );
            }
            // Existing-mode head exclusion must match owner_shares_readonly for every building.
            for b in 0..place.buildings.len() {
                let (expected_shares, _) = crate::owner_shares_readonly(&place, b).unwrap();
                assert_eq!(supply.existing_ownership[b], expected_shares);
            }
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The preview and the load are compared on five bad states."
    )]
    fn preview_take_for_vehicle_preserves_spoilage_debit_and_fleece_errors() {
        let rules = crate::fixtures::shipped();
        let (needed_goods, needed_animals) = most_needed(&rules).unwrap();
        let good = needed_goods
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one good");
        let species = needed_animals
            .iter()
            .position(|&n| n > 0)
            .expect("shipped vehicles require at least one animal species");
        let key = u32::try_from(good).unwrap();
        let locks = crate::contracts::PlaceEstateLocks::default();

        let compare_err = |place: &PlaceState| {
            let supply = PlaceSupply::new(&rules, place, &locks).unwrap();
            let supply_view = supply.locked_view.as_ref().unwrap_or(place);
            let prices = &place.prices_milli;
            let food = crate::food_lots::PlaceFood::now(&rules, supply_view, prices, None).unwrap();
            let preview_err = trade::preview_take_for_vehicle(
                &rules,
                place,
                supply_view,
                &place.prices_milli,
                0,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &supply.sells,
                &supply.resolved_ownership,
                &supply.unlocked_herds,
                &supply.harnessed,
                &food,
                None,
            )
            .unwrap_err();
            let full_err = trade::take(
                &rules,
                &mut place.clone(),
                &place.prices_milli,
                0,
                &supply.most_needed.0,
                &supply.most_needed.1,
                &locks,
                &vec![0; rules.goods.len()],
                &mut crate::spoilage::Ages::default(),
                true,
                &mut crate::food_lots::FoodStore::plain(&rules, place, &locks, &place.prices_milli)
                    .unwrap(),
            )
            .err()
            .expect("trade::take must fail");
            assert_eq!(preview_err.entry, full_err.entry);
            assert_eq!(preview_err.problem, full_err.problem);
            preview_err
        };

        // 1. Invalid personal spoilage remainder on zero stock (even when moved == 0).
        let mut personal_bad = crate::fixtures::place(&rules, 1);
        personal_bad.pops[0].stock[good] = 0;
        personal_bad.pops[0].consumption.stock_spoilage.set(key, 1);
        let err = compare_err(&personal_bad);
        assert_eq!(err.entry, "trade.spoilage");
        assert_eq!(err.problem, "invalid personal age");

        // 2. Invalid storehouse account spoilage remainder on zero account stock.
        let mut account_bad = crate::fixtures::place(&rules, 1);
        let house = crate::swap_tests::storehouse(&rules, &mut account_bad);
        account_bad.buildings[house]
            .recipe_state
            .account_spoilage
            .entry(0)
            .or_default()
            .set(key, 1);
        let err = compare_err(&account_bad);
        assert_eq!(err.entry, "trade.spoilage");
        assert_eq!(err.problem, "invalid account age");

        // 3. Invalid building stock spoilage remainder when drawing from building.
        let mut building_age_bad = crate::fixtures::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut building_age_bad, "farm", 1);
        crate::swap_tests::own(&mut building_age_bad, farm, 0, 1);
        building_age_bad.buildings[farm].stock[good] = 200;
        building_age_bad.buildings[farm]
            .recipe_state
            .stock_spoilage
            .set(key, u128::MAX);
        let err = compare_err(&building_age_bad);
        assert_eq!(err.entry, "trade.spoilage");
        assert_eq!(err.problem, "invalid building age");

        // 4. Invalid building monthly_make > stock when drawing from building.
        let mut debit_bad = crate::fixtures::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut debit_bad, "farm", 1);
        crate::swap_tests::own(&mut debit_bad, farm, 0, 1);
        debit_bad.buildings[farm].stock[good] = 200;
        debit_bad.buildings[farm].monthly_make.insert(key, 201);
        let err = compare_err(&debit_bad);
        assert_eq!(err.entry, "trade.take");
        assert_eq!(err.problem, "invalid building stock draw");

        // 5. Invalid fleece share exceeding per-head bound.
        let mut fleece_bad = crate::fixtures::place(&rules, 1);
        let f1 = crate::swap_tests::add_building(&rules, &mut fleece_bad, "farm", 1);
        crate::swap_tests::own(&mut fleece_bad, f1, 0, 1);
        let name = rules.herd_species[species].animal.clone();
        fleece_bad.buildings[f1].herds = vec![0; rules.herd_species.len()];
        fleece_bad.buildings[f1].herds[species] = 1;
        fleece_bad.buildings[f1]
            .recipe_state
            .fleece
            .insert(name, 12_001);
        let err = compare_err(&fleece_bad);
        assert_eq!(err.entry, "herds.fleece");
        assert_eq!(err.problem, "invalid fleece or head count");
    }
}
