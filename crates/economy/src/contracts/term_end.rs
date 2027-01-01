//! A clientship whose full term is served: the fief stays under a new contract, goes back, or is the
//! client's for good (CK-708).

use super::{
    CloseoutHost, Contract, ContractBook, ContractKind, Date, Resource, WorldAssets,
    closeout::FiefClaim, settlement_book::close_order, world_assets::HeadsAside,
};
use crate::{NearbyPlace, clientship};
use std::collections::{BTreeMap, BTreeSet};

/// What the end of a term reads besides the record and the assets.
#[derive(Clone, Copy)]
pub(super) struct TermRules<'a> {
    pub(super) kinds: &'a [ContractKind],
    pub(super) nearby: &'a BTreeMap<String, Vec<NearbyPlace>>,
    pub(super) loan_rate_pm: u16,
    pub(super) loan_duration: u32,
}

/// The contract that follows a served one, and the heads that stay where they are for it.
struct Renewal {
    contract: Contract,
    aside: HeadsAside,
}

impl ContractBook {
    /// Close the records whose last period fell due today, in creation order.
    ///
    /// A kind without a fief takes the plain close. A kind that gives its fief back is renewed where it
    /// stands when both sides would make it again, and otherwise takes the plain close. A kind that does
    /// not give it back closes with the fief left out of the claim. Returns the clients whose clientship
    /// ended, who do not seek a lord at this noon. An error invalidates the book and the world.
    pub(super) fn close_served_in_transaction(
        &mut self,
        world: &mut WorldAssets<'_>,
        today: Date,
        closing: &[u64],
        rules: TermRules<'_>,
    ) -> Result<BTreeSet<u64>, &'static str> {
        let mut ended = BTreeSet::new();
        for number in close_order(closing)? {
            let record = self
                .records
                .get(&number)
                .ok_or("close-out record missing")?;
            let fief_kind = rules
                .kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .and_then(|kind| Some((kind, kind.fief_returned?)));
            let mut fief = FiefClaim::Owed;
            if let Some((kind, returned)) = fief_kind {
                if !returned {
                    fief = FiefClaim::Kept;
                } else if self.renew_in_transaction(world, today, number, kind, rules)? {
                    continue;
                }
                ended.insert(self.records[&number].parties[client_side(kind)?]);
            }
            self.close_record_in_transaction(
                world,
                today,
                number,
                fief,
                rules.loan_rate_pm,
                rules.loan_duration,
            )?;
        }
        Ok(ended)
    }

    /// Settle record `number` and write the same contract again for the heads that stay. Returns `false`,
    /// with book and world as they were, when one of the sides would not make it again.
    fn renew_in_transaction(
        &mut self,
        world: &mut WorldAssets<'_>,
        today: Date,
        number: u64,
        kind: &ContractKind,
        rules: TermRules<'_>,
    ) -> Result<bool, &'static str> {
        let Some(renewal) = self.renewal(world, today, number, kind, rules.nearby)? else {
            return Ok(false);
        };
        let client = renewal.aside.pop;
        let mut trial_world = world.clone();
        let mut trial_book = self.clone();
        trial_world.set_aside = Some(renewal.aside);
        trial_book.close_record_in_transaction(
            &mut trial_world,
            today,
            number,
            FiefClaim::Carried(renewal.aside.heads),
            rules.loan_rate_pm,
            rules.loan_duration,
        )?;
        trial_world.set_aside = None;
        let credit = trial_book
            .credit
            .get(&client)
            .ok_or("contract payer credit missing")?
            .value();
        if i64::from(credit) < kind.minimum_credit_pm {
            return Ok(false);
        }
        trial_book
            .insert(renewal.contract)
            .ok_or("clientship renewal failed")?;
        *world = trial_world;
        *self = trial_book;
        Ok(true)
    }

    /// The contract that would follow `number`, when both sides would make it again as they stand now.
    /// The client's credit is not asked here: it is tested once the old contract is settled.
    fn renewal(
        &self,
        world: &WorldAssets<'_>,
        today: Date,
        number: u64,
        kind: &ContractKind,
        nearby: &BTreeMap<String, Vec<NearbyPlace>>,
    ) -> Result<Option<Renewal>, &'static str> {
        let record = self
            .records
            .get(&number)
            .ok_or("close-out record missing")?;
        let side = client_side(kind)?;
        let (client, lord) = (record.parties[side], record.parties[1 - side]);
        if world.is_estate(client) || world.is_estate(lord) {
            return Ok(None);
        }
        let (Some((client_place, client_slot)), Some((lord_place, lord_slot))) =
            (world.location(client), world.location(lord))
        else {
            return Ok(None);
        };
        let place = &world.state.places[client_place];
        let client_pop = &place.pops[client_slot];
        let lord_place = &world.state.places[lord_place];
        if !clientship::may_be_client(client_pop)
            || !clientship::may_be_lord(&lord_place.pops[lord_slot])
            || !clientship::kind_matches_culture(world.rules(), &client_pop.culture, kind)
            || clientship::within_range(&place.id, &lord_place.id, kind.range_m, nearby).is_none()
            || !crate::security::wants_lord_without(
                world.rules(),
                &world.state,
                self,
                client_pop,
                number,
            )
            .ok_or("contract population overflow")?
        {
            return Ok(None);
        }
        let species = clientship::fief_species(world.rules(), kind)
            .ok_or("invalid clientship fief species")?;
        let resource = Resource::Herd(u32::try_from(species).map_err(|_| "invalid contract herd")?);
        let old: u64 = record
            .directions
            .iter()
            .filter(|direction| usize::from(direction.payer) == side)
            .filter_map(|direction| direction.final_payment.get(resource))
            .sum();
        let most = client_pop
            .workers
            .checked_add(client_pop.dependents)
            .and_then(|people| clientship::fief_heads(kind, people))
            .ok_or("invalid clientship fief size")?;
        let heads = old.min(most).min(world.available(client, resource)?);
        if heads == 0 {
            return Ok(None);
        }
        let fief = crate::animal_lots::first(world.lots(client, resource)?, heads.into());
        let contract = clientship::build_clientship_contract(
            world.rules(),
            place,
            kind,
            record.parties,
            &fief,
            today,
            true,
        );
        Ok(contract.map(|mut contract| {
            contract.start = world.now();
            Renewal {
                contract,
                aside: HeadsAside {
                    pop: client,
                    resource,
                    heads,
                },
            }
        }))
    }
}

fn client_side(kind: &ContractKind) -> Result<usize, &'static str> {
    1_usize
        .checked_sub(usize::from(kind.offering_side))
        .ok_or("invalid offering side")
}
