//! Gaelic clientship contracts: matching, fiefs, winter hospitality, harvest labour and opening replay (CK-475).

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader};
use num_bigint::BigUint;

use crate::animal_lots::AnimalLot;
use crate::{
    BuildingState, DataError, EconomyState, Employment, NearbyPlace, PlaceState, PopState, Rules,
    ScenarioEconomy, SexCounts,
    contracts::{
        BundleItem, Contract, ContractBook, ContractKind, Direction, MatchTiming, OrderedBundle,
        Period, PlaceAssetStage, PlaceEstateLocks, PrincipalPart, Resource, Schedule, TermCarry,
        TermItem, WorldAssets,
    },
    food_energy, missing_data,
    population::{Population, Sex},
};

/// One saved harvest-labour shift held by a base client pop inside a lord's crop job (CK-475 §4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabourShift {
    /// Contract creation number binding this labour shift.
    pub contract: u64,
    /// Sex of the labour workers in this shift.
    pub sex: Sex,
    /// Remaining daily production mornings to serve; released straight to free pool at zero.
    pub remaining_days: u8,
    /// Number of workers sharing `(contract, sex, remaining_days)`.
    pub count: u64,
}

impl Canonical for LabourShift {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.contract.encode(out)?;
        match self.sex {
            Sex::Man => 0_u8,
            Sex::Woman => 1_u8,
        }
        .encode(out)?;
        self.remaining_days.encode(out)?;
        self.count.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let contract = u64::decode(input)?;
        let sex = match u8::decode(input)? {
            0 => Sex::Man,
            1 => Sex::Woman,
            tag => {
                return Err(CanonicalError::BadTag {
                    ty: "labour shift sex",
                    tag,
                });
            }
        };
        let remaining_days = u8::decode(input)?;
        let count = u64::decode(input)?;
        if contract == 0 || count == 0 {
            return Err(CanonicalError::BadTag {
                ty: "labour shift",
                tag: 0,
            });
        }
        Ok(Self {
            contract,
            sex,
            remaining_days,
            count,
        })
    }
}

/// Whether `kind` is available to a seeker of `pop_culture` under CK-462's culture inheritance.
#[must_use]
pub fn kind_matches_culture(rules: &Rules, pop_culture: &str, kind: &ContractKind) -> bool {
    let Some(required) = kind.culture.as_deref() else {
        return true;
    };
    if pop_culture == required {
        return true;
    }
    rules.peoples.culture(pop_culture).is_some_and(|culture| {
        culture.id == required || culture.subgroup == required || culture.superculture == required
    })
}

/// Contract kinds a pop of `(pop_kind, pop_culture)` may structurally seek whose minimum credit is above 0 (CK-476 §1.1).
/// Ignores live credit, asset and active-limit gates.
#[must_use]
pub fn seekable_credit_kinds<'a>(
    rules: &'a Rules,
    pop_kind: &str,
    pop_culture: &str,
) -> Vec<&'a ContractKind> {
    rules
        .contract_kinds
        .iter()
        .filter(|kind| {
            kind.minimum_credit_pm > 0
                && kind.seeking_rule != "never"
                && kind_matches_culture(rules, pop_culture, kind)
                && match kind.seeking_rule.as_str() {
                    "clientship" => pop_kind == "peasant",
                    _ => false,
                }
        })
        .collect()
}

/// Fief size in whole heads for a client pop of `client_people`, rounded half up.
#[must_use]
pub fn fief_heads(kind: &ContractKind, client_people: u64) -> Option<u64> {
    let pm = u128::from(kind.fief_heads_per_person_pm?);
    if pm == 0 {
        return None;
    }
    let numerator = u128::from(client_people)
        .checked_mul(pm)?
        .checked_add(500)?;
    u64::try_from(numerator / 1000).ok()
}

/// Whether the pop is a peasant household with people.
pub(crate) fn may_be_client(pop: &PopState) -> bool {
    pop.kind == "peasant" && (pop.workers > 0 || pop.dependents > 0)
}

/// Whether the pop is a noble or clergy household with people.
pub(crate) fn may_be_lord(pop: &PopState) -> bool {
    matches!(pop.kind.as_str(), "noble" | "clergy") && (pop.workers > 0 || pop.dependents > 0)
}

/// Index of the animal a kind's fief is counted in.
pub(crate) fn fief_species(rules: &Rules, kind: &ContractKind) -> Option<usize> {
    species_index_and_good(rules, kind.fief_species.as_deref()?).map(|(species, _)| species)
}

fn species_index_and_good(rules: &Rules, species_name: &str) -> Option<(usize, usize)> {
    let species = rules
        .herd_species
        .iter()
        .position(|entry| entry.animal == species_name)?;
    let good = rules
        .goods
        .iter()
        .position(|good| good.id == species_name)?;
    Some((species, good))
}

fn moved_price_milli(place: &PlaceState, good: usize, require_market: bool) -> Option<u64> {
    let key = u32::try_from(good).ok()?;
    if require_market && !place.market.0.is_empty() {
        return place.market.price(key).filter(|&price| price > 0);
    }
    place
        .market
        .price(key)
        .filter(|&price| price > 0)
        .or_else(|| {
            place
                .prices_milli
                .get(good)
                .copied()
                .filter(|&price| price > 0)
        })
}

/// Build the fixed render bundle in declared order from the client place's moved prices (CK-475 §2).
///
/// Any render good with no positive price (or absent from `place.market` when `require_market` is
/// set and the place market is populated) has its share spread proportionally over the remaining
/// render goods. Returns `None` if the fief animal or every render good has no positive price.
#[must_use]
pub fn build_render_bundle(
    rules: &Rules,
    place: &PlaceState,
    kind: &ContractKind,
    heads: u64,
    require_market: bool,
) -> Option<OrderedBundle<TermItem>> {
    render_bundle_for(
        rules,
        place,
        kind,
        &[AnimalLot::counted(heads)],
        require_market,
    )
}

/// The same for animals by what they fetch: the renders are a share of what the fief is worth when it is given (CK-881).
fn render_bundle_for(
    rules: &Rules,
    place: &PlaceState,
    kind: &ContractKind,
    fief: &[AnimalLot],
    require_market: bool,
) -> Option<OrderedBundle<TermItem>> {
    if fief.iter().all(|lot| lot.heads == 0) || kind.render_shares.is_empty() {
        return None;
    }
    let (_, fief_good) = species_index_and_good(rules, kind.fief_species.as_deref()?)?;
    let fief_price = moved_price_milli(place, fief_good, false)?;
    let value = |lot: &AnimalLot| {
        BigUint::from(lot.heads) * crate::herd_condition::worth_at(fief_price.into(), lot.pm())
    };
    let fief_value_milli = fief.iter().map(value).sum::<BigUint>();

    let mut priced = Vec::with_capacity(kind.render_shares.len());
    let mut total_share = 0_u64;
    for entry in &kind.render_shares {
        let good = rules.goods.iter().position(|item| item.id == entry.good)?;
        if let Some(price) = moved_price_milli(place, good, require_market) {
            priced.push((u32::try_from(good).ok()?, u64::from(entry.share_pm), price));
            total_share = total_share.checked_add(u64::from(entry.share_pm))?;
        }
    }
    if priced.is_empty() || total_share == 0 {
        return None;
    }

    let mut items = Vec::with_capacity(priced.len());
    for (good, share_pm, good_price) in priced {
        let numerator = &fief_value_milli * BigUint::from(share_pm) * 1_000_000_u32;
        let denominator = BigUint::from(total_share) * BigUint::from(good_price);
        let half = &denominator / 2_u32;
        let base_millionths = u128::try_from((numerator + half) / denominator).ok()?;
        items.push(BundleItem {
            resource: Resource::Good(good),
            value: TermItem {
                base_millionths,
                arrears: 0,
                carry: TermCarry::default(),
            },
        });
    }
    OrderedBundle::new(items)
}

pub(crate) fn build_clientship_contract(
    rules: &Rules,
    client_place: &PlaceState,
    kind: &ContractKind,
    parties: [u64; 2],
    fief: &[AnimalLot],
    made: Date,
    require_market: bool,
) -> Option<Contract> {
    let (species, _) = species_index_and_good(rules, kind.fief_species.as_deref()?)?;
    let species_id = u32::try_from(species).ok()?;
    let term = render_bundle_for(rules, client_place, kind, fief, require_market)?;
    let duration = match kind.duration_periods {
        Some(periods) => Some(u32::try_from(periods).ok()?),
        None => None,
    };
    let period = match kind.period_days {
        Some(days) => Period::Days(u16::try_from(days).ok()?),
        None => Period::Monthly,
    };
    let schedule = Schedule::new(made, period, duration)?;
    let start = GameTime::from_date(Date { hour: 12, ..made }).ok()?.hours();
    let rate_pm = u16::try_from(kind.rate_pm).ok()?;
    let fief_bundle = OrderedBundle::new(vec![BundleItem {
        resource: Resource::Herd(species_id),
        value: fief.iter().map(|lot| lot.heads).sum(),
    }])?;
    Some(Contract {
        kind: kind.id.clone(),
        parties,
        start,
        number: 0,
        schedule,
        directions: vec![
            Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: fief_bundle.clone(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            },
            Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 1,
                initial: OrderedBundle::default(),
                final_payment: fief_bundle,
                term,
                principal: OrderedBundle::default(),
                rate_pm,
                term_due_once: false,
            },
        ],
    })
}

pub(crate) fn within_range(
    from_place: &str,
    to_place: &str,
    range_m: Option<u64>,
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
) -> Option<u64> {
    if from_place == to_place {
        return Some(0);
    }
    let distance = nearby
        .get(from_place)?
        .iter()
        .find(|entry| entry.id == to_place)
        .map(|entry| u64::from(entry.distance_m))?;
    range_m
        .is_none_or(|max| distance <= max)
        .then_some(distance)
}

/// Run clientship seeking and matching against the active contract stage snapshot (CK-475 §3).
///
/// A lord gives as many heads as r198's size, his spare and the client's room allow, whichever is least.
/// The households in `waiting` had a clientship end at its term today and seek again next month (CK-708).
///
/// # Errors
/// Refuses inconsistent authored kinds, limits, credit or asset operations without partial commits.
#[expect(
    clippy::too_many_lines,
    reason = "Clientship seeking orders candidates, checks live fief spare and commits atomically."
)]
pub(crate) fn match_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    nearby: &BTreeMap<String, Vec<NearbyPlace>>,
    kinds: &[ContractKind],
    waiting: &BTreeSet<u64>,
) -> Result<(), &'static str> {
    let clientship_kinds: Vec<&ContractKind> = kinds
        .iter()
        .filter(|kind| kind.seeking_rule == "clientship")
        .collect();
    if clientship_kinds.is_empty() {
        return Ok(());
    }
    if clientship_kinds
        .iter()
        .all(|kind| kind.timing == MatchTiming::Monthly && today.day != 1)
    {
        return Ok(());
    }
    let rules = world.rules();
    let mut staged = world.clone();
    let mut next = book.clone();
    let seekers: Vec<(usize, usize, u64)> = staged
        .state
        .places
        .iter()
        .enumerate()
        .flat_map(|(place_index, place)| {
            place
                .pops
                .iter()
                .enumerate()
                .filter_map(move |(pop_index, pop)| {
                    may_be_client(pop).then_some((place_index, pop_index, pop.id))
                })
        })
        .collect();

    for (seeker_place_index, seeker_pop_index, seeker_id) in seekers {
        if staged.is_estate(seeker_id) || waiting.contains(&seeker_id) {
            continue;
        }
        let Some((gap_pm, seeker_culture, seeker_people, seeker_place_id)) = ({
            let place = &staged.state.places[seeker_place_index];
            let pop = &place.pops[seeker_pop_index];
            pop.consumption.security.as_ref().and_then(|sec| {
                (sec.security_pm < sec.wanted_pm).then(|| {
                    (
                        sec.wanted_pm - sec.security_pm,
                        pop.culture.clone(),
                        pop.workers.saturating_add(pop.dependents),
                        place.id.clone(),
                    )
                })
            })
        }) else {
            continue;
        };
        if seeker_people == 0 {
            continue;
        }
        let seeker_credit = next
            .credit
            .get(&seeker_id)
            .ok_or("seeker credit missing")?
            .value();

        let mut eligible_kinds: Vec<&ContractKind> = clientship_kinds
            .iter()
            .copied()
            .filter(|kind| {
                !(kind.timing == MatchTiming::Monthly && today.day != 1)
                    && kind_matches_culture(rules, &seeker_culture, kind)
                    && i64::from(seeker_credit) >= kind.minimum_credit_pm
            })
            .collect();
        if eligible_kinds.is_empty() {
            continue;
        }
        // Gap under 15 points (150 pm) asks for free first (smaller protection); deeper gap asks for base first.
        eligible_kinds.sort_by_key(|kind| {
            let protection = kind.protection.as_ref().map_or(0, |p| p.amount_pm);
            if gap_pm < 150 {
                (protection, kind.id.as_str())
            } else {
                (u16::MAX - protection, kind.id.as_str())
            }
        });

        'kind_loop: for kind in eligible_kinds {
            let offering = usize::from(kind.offering_side);
            if offering > 1 {
                return Err("invalid offering side");
            }
            let seeking = 1 - offering;
            let seeking_side_name = kind.sides[seeking].as_str();
            let offering_side_name = kind.sides[offering].as_str();
            if let Some(&limit) = kind.active_limits.get(seeking_side_name) {
                let group = kind.active_limit_group(seeking_side_name);
                if next.active_group_count(seeker_id, group, seeking_side_name, kinds)
                    >= limit as usize
                {
                    continue;
                }
            }
            if let Some(new_limit) = kind.new_limits.get(seeking_side_name)
                && next
                    .matched_count(seeker_id, &new_limit.group, new_limit.window, today)
                    .ok_or("invalid seeker match counter")?
                    >= new_limit.count
            {
                continue;
            }
            let Some(size) = fief_heads(kind, seeker_people).filter(|&size| size > 0) else {
                continue;
            };
            let species = fief_species(rules, kind).ok_or("invalid clientship fief species")?;
            let room = staged
                .herd_room(seeker_id, species, size)
                .ok_or("client herd capacity check failed")?;
            if room == 0 {
                continue;
            }

            let mut lords = Vec::new();
            for (lord_place_index, place) in staged.state.places.iter().enumerate() {
                let Some(distance_m) =
                    within_range(&seeker_place_id, &place.id, kind.range_m, nearby)
                else {
                    continue;
                };
                for (lord_pop_index, pop) in place.pops.iter().enumerate() {
                    if pop.id == seeker_id || staged.is_estate(pop.id) || !may_be_lord(pop) {
                        continue;
                    }
                    lords.push((distance_m, lord_place_index, lord_pop_index, pop.id));
                }
            }
            lords.sort_by_key(|&(distance_m, place_index, pop_index, _)| {
                (distance_m, place_index, pop_index)
            });

            for (_, _, _, lord_id) in lords {
                if let Some(&limit) = kind.active_limits.get(offering_side_name) {
                    let group = kind.active_limit_group(offering_side_name);
                    if next.active_group_count(lord_id, group, offering_side_name, kinds)
                        >= limit as usize
                    {
                        continue;
                    }
                }
                if let Some(new_limit) = kind.new_limits.get(offering_side_name)
                    && next
                        .matched_count(lord_id, &new_limit.group, new_limit.window, today)
                        .ok_or("invalid offerer match counter")?
                        >= new_limit.count
                {
                    continue;
                }
                let caps = staged
                    .fief_caps(&next, lord_id, species)
                    .ok_or("invalid lord fief spare")?;
                let total_spare = caps
                    .iter()
                    .try_fold(0_u64, |sum, &cap| sum.checked_add(cap))
                    .ok_or("lord fief spare overflow")?;
                let heads = room.min(total_spare);
                if heads == 0 {
                    continue;
                }
                let mut parties = [seeker_id; 2];
                parties[offering] = lord_id;
                let mut trial_world = staged.clone();
                let mut trial_book = next.clone();
                let fief = trial_world.transfer_fief_herd(
                    &trial_book,
                    lord_id,
                    seeker_id,
                    species,
                    heads,
                )?;
                if crate::animal_lots::heads(&fief) != u128::from(heads) {
                    continue;
                }
                let Some(mut contract) = build_clientship_contract(
                    rules,
                    &staged.state.places[seeker_place_index],
                    kind,
                    parties,
                    &fief,
                    today,
                    true,
                ) else {
                    continue;
                };
                contract.start = staged.now();
                trial_book
                    .insert(contract)
                    .ok_or("clientship insertion failed")?;
                if let Some(limit) = kind.new_limits.get(seeking_side_name) {
                    trial_book
                        .note_match(seeker_id, limit, today)
                        .ok_or("invalid seeker match counter")?;
                }
                if let Some(limit) = kind.new_limits.get(offering_side_name) {
                    trial_book
                        .note_match(lord_id, limit, today)
                        .ok_or("invalid offerer match counter")?;
                }
                staged = trial_world;
                next = trial_book;
                break 'kind_loop;
            }
        }
    }
    *world = staged;
    *book = next;
    Ok(())
}

/// Parse an ISO `YYYY-MM-DD` date at noon for opening contracts.
pub(crate) fn parse_opening_date(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let year: u16 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let date = Date {
        year,
        month,
        day,
        hour: 12,
    };
    GameTime::from_date(date).ok()?;
    Some(date)
}

/// Replay a contract's elapsed due dates up to and including `start` without moving stock (CK-475 §5).
///
/// Whole accrued units are deemed paid, fractional carries remain exact, arrears stay zero, and
/// the next due date is the first due date strictly after `start`.
fn replay_opening_history(
    rules: &Rules,
    client_place: &PlaceState,
    contract: &mut Contract,
    start: Date,
) -> Result<(), &'static str> {
    let start_noon = GameTime::from_date(Date { hour: 12, ..start })
        .map_err(|_| "invalid opening start date")?
        .hours();
    while let Some(due_date) = contract.schedule.next_due_date() {
        let due_noon = GameTime::from_date(Date {
            hour: 12,
            ..due_date
        })
        .map_err(|_| "invalid opening due date")?
        .hours();
        if due_noon > start_noon {
            break;
        }
        let Some(last) = contract.schedule.take_due(due_date)? else {
            return Err("opening contract schedule failed to advance");
        };
        for direction in &mut contract.directions {
            for entry in direction.term.iter_mut() {
                let fresh = entry
                    .value
                    .carry
                    .accrue(entry.value.base_millionths, direction.rate_pm, last)
                    .ok_or("opening contract accrual overflow")?;
                if fresh > 0 {
                    direction.term_due_once = true;
                    let good_index = match entry.resource {
                        Resource::Good(id) => usize::try_from(id).map_err(|_| "invalid good")?,
                        Resource::Herd(id) => {
                            let species = rules
                                .herd_species
                                .get(usize::try_from(id).map_err(|_| "invalid herd")?)
                                .ok_or("invalid herd")?;
                            rules
                                .goods
                                .iter()
                                .position(|good| good.id == species.animal)
                                .ok_or("herd good missing")?
                        }
                    };
                    let price = client_place
                        .prices_milli
                        .get(good_index)
                        .copied()
                        .filter(|&p| p > 0)
                        .ok_or("opening contract unit price missing")?;
                    let value = u128::from(fresh)
                        .checked_mul(u128::from(price))
                        .and_then(|v| v.checked_mul(1_000_000))
                        .ok_or("opening contract value overflow")?;
                    direction.given_value = direction
                        .given_value
                        .checked_add(value)
                        .ok_or("opening contract value overflow")?;
                }
            }
        }
        if last {
            return Err("opening contract already expired before scenario start");
        }
    }
    Ok(())
}

/// Record the opening contracts after status and before security, replaying history without moving
/// stock (CK-475 §5): the scenario's entries first, then one clientship for every other peasant
/// household that keeps cattle beside a lord (CK-708). A fief is the cattle the household keeps.
///
/// # Errors
/// Refuses any missing place, lord, client, contract kind, good or invalid date, a client named by two
/// clientships and a named client without cattle, naming the entry.
#[expect(
    clippy::too_many_lines,
    reason = "Opening validation resolves seats, parties, terms and history replay together."
)]
pub(crate) fn record_opening_contracts(
    rules: &Rules,
    data: &ScenarioEconomy,
    state: &mut EconomyState,
    start: Date,
) -> Result<(), DataError> {
    let mut clients = BTreeMap::<u64, String>::new();
    for (index, entry) in data.opening_contracts.iter().enumerate() {
        let label = format!("opening_contracts[{index}] ({})", entry.place);
        let fail = |problem: String| missing_data(label.clone(), &problem);
        let place = state
            .places
            .iter()
            .find(|place| place.id == entry.place)
            .ok_or_else(|| fail(format!("opening place `{}` is missing", entry.place)))?;
        let kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == entry.kind)
            .ok_or_else(|| fail(format!("unknown contract kind `{}`", entry.kind)))?;
        let lord = place
            .pops
            .iter()
            .find(|pop| pop.kind == entry.lord && (pop.workers > 0 || pop.dependents > 0))
            .ok_or_else(|| {
                fail(format!(
                    "lord `{}` is missing at `{}`",
                    entry.lord, entry.place
                ))
            })?;
        // Where a place has more than one matching client pop, the largest is chosen (ties in pop order).
        let (client_slot, client) = place
            .pops
            .iter()
            .enumerate()
            .filter(|(_, pop)| pop.kind == entry.client && (pop.workers > 0 || pop.dependents > 0))
            .max_by(|(a_idx, a), (b_idx, b)| {
                let a_people = a.workers.saturating_add(a.dependents);
                let b_people = b.workers.saturating_add(b.dependents);
                a_people.cmp(&b_people).then_with(|| b_idx.cmp(a_idx))
            })
            .ok_or_else(|| {
                fail(format!(
                    "client `{}` is missing at `{}`",
                    entry.client, entry.place
                ))
            })?;
        let made = parse_opening_date(&entry.made)
            .ok_or_else(|| fail(format!("invalid made date `{}`", entry.made)))?;
        let made_hours = GameTime::from_date(made)
            .map_err(|_| fail(format!("made date `{}` outside calendar", entry.made)))?
            .hours();
        let start_hours = GameTime::from_date(Date { hour: 12, ..start })
            .map_err(|_| fail("invalid scenario start date".into()))?
            .hours();
        if made_hours > start_hours {
            return Err(fail(format!(
                "made date `{}` is after scenario start",
                entry.made
            )));
        }

        let mut contract = if kind.seeking_rule == "clientship" {
            if let Some(first) = clients.insert(client.id, label.clone()) {
                return Err(fail(format!("names the same client household as {first}")));
            }
            let ownership = PlaceAssetStage::snapshot(place)
                .ok_or_else(|| fail("invalid ownership of the client's herds".into()))?;
            let heads = opening_fiefs::kept_fief(rules, place, &ownership, client_slot, kind)
                .ok_or_else(|| fail("invalid clientship fief size".into()))?;
            if heads == 0 {
                return Err(fail(format!(
                    "client `{}` keeps no `{}` at `{}`",
                    entry.client,
                    kind.fief_species.as_deref().unwrap_or(""),
                    entry.place
                )));
            }
            build_clientship_contract(
                rules,
                place,
                kind,
                [lord.id, client.id],
                &[AnimalLot::counted(heads)],
                made,
                false,
            )
            .ok_or_else(|| fail("cannot price clientship render bundle at opening".into()))?
        } else if kind.id == "loan" {
            let good_name = entry
                .good
                .as_deref()
                .ok_or_else(|| fail("opening loan requires `good`".into()))?;
            let amount = entry
                .amount
                .filter(|&n| n > 0)
                .ok_or_else(|| fail("opening loan requires positive `amount`".into()))?;
            let good = rules
                .goods
                .iter()
                .position(|item| item.id == good_name)
                .ok_or_else(|| fail(format!("unknown loan good `{good_name}`")))?;
            let good_id = u32::try_from(good).map_err(|_| fail("good index overflow".into()))?;
            let duration = kind
                .duration_periods
                .and_then(|d| u32::try_from(d).ok())
                .ok_or_else(|| fail("loan duration missing".into()))?;
            let rate_pm =
                u16::try_from(kind.rate_pm).map_err(|_| fail("loan rate invalid".into()))?;
            let schedule = Schedule::new(made, Period::Monthly, Some(duration))
                .ok_or_else(|| fail("invalid loan schedule".into()))?;
            let millionths = u128::from(amount)
                .checked_mul(1_000_000)
                .ok_or_else(|| fail("loan principal overflow".into()))?;
            let term = OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(good_id),
                value: TermItem {
                    base_millionths: millionths,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            }])
            .ok_or_else(|| fail("invalid loan term".into()))?;
            let principal = OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(good_id),
                value: PrincipalPart {
                    millionths,
                    rounded: false,
                },
            }])
            .ok_or_else(|| fail("invalid loan principal".into()))?;
            Contract {
                kind: kind.id.clone(),
                parties: [lord.id, client.id],
                start: made_hours,
                number: 0,
                schedule,
                directions: vec![Direction {
                    given_value: 0,
                    value_ahead: 0,
                    payer: 1,
                    initial: OrderedBundle::default(),
                    final_payment: OrderedBundle::default(),
                    term,
                    principal,
                    rate_pm,
                    term_due_once: false,
                }],
            }
        } else {
            return Err(fail(format!(
                "unsupported opening contract kind `{}`",
                kind.id
            )));
        };

        replay_opening_history(rules, place, &mut contract, start)
            .map_err(|problem| fail(problem.to_owned()))?;
        state
            .contracts
            .insert(contract)
            .ok_or_else(|| fail("failed to insert opening contract".into()))?;
    }
    opening_fiefs::record_kept_fiefs(rules, state, start, &clients)
}

/// Sum labour workers of `pop` across every building and job at `place` (excluding away hands).
#[must_use]
pub(crate) fn pop_labour_counts(place: &PlaceState, pop: usize) -> SexCounts {
    let mut total = SexCounts::default();
    for building in &place.buildings {
        if let Some(entry) = building.employment.get(pop) {
            let counts = entry.total_labour_counts();
            total.men = total.men.saturating_add(counts.men);
            total.women = total.women.saturating_add(counts.women);
        }
    }
    total
}

/// Total labour workers of `pop` across every building at `place`.
#[must_use]
pub(crate) fn pop_labour_total(place: &PlaceState, pop: usize) -> u64 {
    let counts = pop_labour_counts(place, pop);
    counts.men.saturating_add(counts.women)
}

/// Validate a single `Employment` record's labour invariants.
#[must_use]
pub(crate) fn employment_labour_valid(entry: &Employment) -> bool {
    for (job, shifts) in &entry.labour {
        if shifts.is_empty() {
            return false;
        }
        let Some(split) = entry.sex_jobs.get(job) else {
            return false;
        };
        let mut men = 0_u64;
        let mut women = 0_u64;
        for shift in shifts {
            if shift.contract == 0 || shift.count == 0 {
                return false;
            }
            let target = match shift.sex {
                Sex::Man => &mut men,
                Sex::Woman => &mut women,
            };
            let Some(next) = target.checked_add(shift.count) else {
                return false;
            };
            *target = next;
        }
        if men > split.men || women > split.women {
            return false;
        }
    }
    true
}

mod hospitality;
pub(crate) mod labour;
mod opening_fiefs;
pub(crate) use hospitality::feed_hospitality_lord;
pub use hospitality::{hospitality_clients, hospitality_groups, is_hospitality_day};
pub use labour::is_harvest_labour_month;
#[cfg(test)]
pub(crate) use labour::release_finished_labour;
pub(crate) use labour::{hire_harvest_labour, release_ended_contract_labour};
