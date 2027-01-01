//! Canonical encoding and decoding of trade state.

use super::expedition::{Expedition, Plan};
use super::{Hands, Job, JobKind, Look, PlaceTrade, TradeCounters, Trip, Vehicle};
use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use std::collections::BTreeMap;

/// The goods of each build line, with how many there are.
fn encode_parts(parts: &super::BuildParts, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    encode_length(parts.len(), out)?;
    for line in parts {
        encode_length(line.len(), out)?;
        for (good, units) in line {
            good.encode(out)?;
            units.encode(out)?;
        }
    }
    Ok(())
}

fn decode_parts(input: &mut Reader<'_>) -> Result<super::BuildParts, CanonicalError> {
    let mut parts = Vec::new();
    for _ in 0..input.length()? {
        let mut line = Vec::new();
        for _ in 0..input.length()? {
            line.push((u32::decode(input)?, u64::decode(input)?));
        }
        parts.push(line);
    }
    Ok(parts)
}

impl Canonical for PlaceTrade {
    #[expect(
        clippy::too_many_lines,
        reason = "The trade save writes each state field in canonical order."
    )]
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.vehicles.len(), out)?;
        for vehicle in &self.vehicles {
            vehicle.number.encode(out)?;
            vehicle.kind.encode(out)?;
            vehicle.pop.encode(out)?;
            vehicle.free.encode(out)?;
            encode_parts(&vehicle.parts, out)?;
            vehicle.gift.encode(out)?;
            vehicle.animals.encode(out)?;
            vehicle.fleece.encode(out)?;
            vehicle.conditions.encode(out)?;
        }
        encode_length(self.jobs.len(), out)?;
        for job in &self.jobs {
            job.number.encode(out)?;
            job.pop.encode(out)?;
            match &job.kind {
                JobKind::Build {
                    vehicle,
                    trip,
                    parts,
                } => {
                    0_u8.encode(out)?;
                    vehicle.encode(out)?;
                    match trip {
                        Some(trip) => {
                            true.encode(out)?;
                            trip.destination.encode(out)?;
                            trip.cargo.encode(out)?;
                            trip.wanted.encode(out)?;
                        }
                        None => false.encode(out)?,
                    }
                    encode_parts(parts, out)?;
                }
                JobKind::Trade { plan } => {
                    1_u8.encode(out)?;
                    plan.encode(out)?;
                }
                JobKind::Held { origin } => {
                    2_u8.encode(out)?;
                    origin.encode(out)?;
                }
                JobKind::Replace { vehicle, of } => {
                    3_u8.encode(out)?;
                    vehicle.encode(out)?;
                    of.encode(out)?;
                }
            }
            job.made.encode(out)?;
            job.need_goods.encode(out)?;
            job.need_animals.encode(out)?;
            job.stock.encode(out)?;
            job.animals.encode(out)?;
            job.fleece.encode(out)?;
            job.conditions.encode(out)?;
            match &job.hands {
                Some(hands) => {
                    true.encode(out)?;
                    hands.pop.encode(out)?;
                    hands.count.encode(out)?;
                    encode_length(hands.by_building.len(), out)?;
                    for (building, count) in &hands.by_building {
                        building.encode(out)?;
                        count.encode(out)?;
                    }
                    hands.rows.encode(out)?;
                    hands.started.encode(out)?;
                    hands.done.encode(out)?;
                    encode_length(hands.paid.len(), out)?;
                    for (good, units) in &hands.paid {
                        good.encode(out)?;
                        units.encode(out)?;
                    }
                }
                None => false.encode(out)?,
            }
            match job.given_up {
                Some(hour) => {
                    true.encode(out)?;
                    hour.encode(out)?;
                }
                None => false.encode(out)?,
            }
        }
        encode_length(self.days_away.len(), out)?;
        for ((building, pop), days) in &self.days_away {
            building.encode(out)?;
            pop.encode(out)?;
            days.encode(out)?;
        }
        encode_length(self.sick_days_millionths.len(), out)?;
        for ((building, pop), amount) in &self.sick_days_millionths {
            building.encode(out)?;
            pop.encode(out)?;
            amount.encode(out)?;
        }
        encode_length(self.worked_days_millionths.len(), out)?;
        for ((building, pop, job), amount) in &self.worked_days_millionths {
            building.encode(out)?;
            pop.encode(out)?;
            job.encode(out)?;
            amount.encode(out)?;
        }
        self.expeditions.encode(out)?;
        encode_length(self.looks.len(), out)?;
        for (pop, look) in &self.looks {
            pop.encode(out)?;
            look.last.encode(out)?;
            match look.rest {
                Some(hour) => {
                    true.encode(out)?;
                    hour.encode(out)?;
                }
                None => false.encode(out)?,
            }
            look.rotation.encode(out)?;
        }
        self.job_spoilage.encode(out)?;
        self.taken_apart.encode(out)?;
        self.market_report.encode(out)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One decode of each saved field of a place's trade state, in the order they are encoded."
    )]
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let count = input.length()?;
        let mut vehicles = Vec::with_capacity(count);
        for _ in 0..count {
            vehicles.push(Vehicle {
                number: u64::decode(input)?,
                kind: u32::decode(input)?,
                pop: u32::decode(input)?,
                free: bool::decode(input)?,
                parts: decode_parts(input)?,
                gift: bool::decode(input)?,
                animals: Vec::<u64>::decode(input)?,
                fleece: BTreeMap::<String, u64>::decode(input)?,
                conditions: crate::herd_condition::Conditions::decode(input)?,
            });
        }
        let count = input.length()?;
        let mut jobs = Vec::with_capacity(count);
        for _ in 0..count {
            let number = u64::decode(input)?;
            let pop = u32::decode(input)?;
            let kind = match u8::decode(input)? {
                0 => JobKind::Build {
                    vehicle: u32::decode(input)?,
                    trip: if bool::decode(input)? {
                        Some(Box::new(Trip {
                            destination: u32::decode(input)?,
                            cargo: Vec::<u64>::decode(input)?,
                            wanted: Vec::<u64>::decode(input)?,
                        }))
                    } else {
                        None
                    },
                    parts: decode_parts(input)?,
                },
                1 => JobKind::Trade {
                    plan: Box::new(Plan::decode(input)?),
                },
                2 => JobKind::Held {
                    origin: Vec::<u64>::decode(input)?,
                },
                3 => JobKind::Replace {
                    vehicle: u64::decode(input)?,
                    of: u32::decode(input)?,
                },
                tag => return Err(CanonicalError::BadTag { ty: "JobKind", tag }),
            };
            let made = u64::decode(input)?;
            let need_goods = Vec::<u64>::decode(input)?;
            let need_animals = Vec::<u64>::decode(input)?;
            let stock = Vec::<u64>::decode(input)?;
            let animals = Vec::<u64>::decode(input)?;
            let fleece = BTreeMap::decode(input)?;
            let conditions = crate::herd_condition::Conditions::decode(input)?;
            let hands = if bool::decode(input)? {
                let pop = u32::decode(input)?;
                let count = u64::decode(input)?;
                let buildings = input.length()?;
                let mut by_building = Vec::with_capacity(buildings);
                for _ in 0..buildings {
                    by_building.push((u32::decode(input)?, u64::decode(input)?));
                }
                let rows = Vec::<crate::away::AwayRow>::decode(input)?;
                let started = u64::decode(input)?;
                let done = u64::decode(input)?;
                let paid_len = input.length()?;
                let mut paid = Vec::with_capacity(paid_len);
                for _ in 0..paid_len {
                    paid.push((u32::decode(input)?, u64::decode(input)?));
                }
                Some(Hands {
                    pop,
                    count,
                    by_building,
                    rows,
                    started,
                    done,
                    paid,
                })
            } else {
                None
            };
            let given_up = if bool::decode(input)? {
                Some(u64::decode(input)?)
            } else {
                None
            };
            jobs.push(Job {
                number,
                pop,
                kind,
                made,
                need_goods,
                need_animals,
                stock,
                animals,
                fleece,
                conditions,
                hands,
                given_up,
            });
        }
        let count = input.length()?;
        let mut days_away = BTreeMap::new();
        for _ in 0..count {
            let key = (u32::decode(input)?, u32::decode(input)?);
            days_away.insert(key, u64::decode(input)?);
        }
        let count = input.length()?;
        let mut sick_days_millionths = BTreeMap::new();
        for _ in 0..count {
            let key = (u32::decode(input)?, u32::decode(input)?);
            if sick_days_millionths
                .insert(key, u64::decode(input)?)
                .is_some()
            {
                return Err(CanonicalError::BadTag {
                    ty: "PlaceTrade.sick_days_millionths",
                    tag: 0,
                });
            }
        }
        let count = input.length()?;
        let mut worked_days_millionths = BTreeMap::new();
        for _ in 0..count {
            let key = (
                u32::decode(input)?,
                u32::decode(input)?,
                String::decode(input)?,
            );
            if worked_days_millionths
                .insert(key, u64::decode(input)?)
                .is_some()
            {
                return Err(CanonicalError::BadTag {
                    ty: "PlaceTrade.worked_days_millionths",
                    tag: 0,
                });
            }
        }
        let expeditions = Vec::<Expedition>::decode(input)?;
        let count = input.length()?;
        let mut looks = BTreeMap::new();
        for _ in 0..count {
            let pop = u32::decode(input)?;
            let last = u64::decode(input)?;
            let rest = if bool::decode(input)? {
                Some(u64::decode(input)?)
            } else {
                None
            };
            let look = Look {
                last,
                rest,
                rotation: Option::decode(input)?,
            };
            if looks.insert(pop, look).is_some() {
                return Err(CanonicalError::BadTag {
                    ty: "PlaceTrade.looks",
                    tag: 0,
                });
            }
        }
        let job_spoilage = BTreeMap::<u64, crate::spoilage::Ages>::decode(input)?;
        if job_spoilage.iter().any(|(number, ages)| {
            ages.is_empty()
                || jobs
                    .iter()
                    .find(|job| job.number == *number)
                    .is_none_or(|job| !ages.valid_for(&job.stock))
        }) {
            return Err(CanonicalError::BadTag {
                ty: "PlaceTrade.spoilage",
                tag: 0,
            });
        }
        let taken_apart = Vec::decode(input)?;
        Ok(Self {
            vehicles,
            jobs,
            days_away,
            sick_days_millionths,
            worked_days_millionths,
            expeditions,
            looks,
            job_spoilage,
            market_report: Option::decode(input)?,
            taken_apart,
            freed_boats: Vec::new(),
            unnumbered: Vec::new(),
            staged_away: Vec::new(),
        })
    }
}

impl Canonical for TradeCounters {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.vehicles.encode(out)?;
        self.jobs.encode(out)?;
        self.expeditions.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            vehicles: u64::decode(input)?,
            jobs: u64::decode(input)?,
            expeditions: u64::decode(input)?,
        })
    }
}
