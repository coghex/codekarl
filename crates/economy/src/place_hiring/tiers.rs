//! The groups of people that a job's next hire is chosen from, one after the other (CK-818).

use super::{
    Choice, DataError, HireSource, Idle, MovementPool, NextHire, NextInputs, PlaceState, Quitter,
    Sex, SexCounts, UnemployedPool, choose, fail, most_idle, unemployed::has_room,
};

/// People who are asked together: nobody of a later group while an earlier one has somebody for the job.
#[derive(Default)]
struct Tier<'a> {
    quitters: Vec<&'a Quitter>,
    unemployed: Vec<&'a UnemployedPool>,
    /// The pools of movement with those of them that belong to this group.
    movement: Vec<(&'a MovementPool, SexCounts)>,
}

impl Tier<'_> {
    /// Its people by source: quitters, people without work, movers.
    fn pools(&self) -> [SexCounts; 3] {
        let mut pools: [SexCounts; 3] = Default::default();
        for row in &self.quitters {
            let count = match row.sex {
                Sex::Man => &mut pools[0].men,
                Sex::Woman => &mut pools[0].women,
            };
            *count = count.saturating_add(row.count);
        }
        let idle = self.unemployed.iter().map(|row| (1, &row.people));
        let movers = self.movement.iter().map(|(_, people)| (2, people));
        for (source, people) in idle.chain(movers) {
            pools[source].men = pools[source].men.saturating_add(people.men);
            pools[source].women = pools[source].women.saturating_add(people.women);
        }
        pools
    }

    /// The source of the sex and pool chosen, in the established order of each.
    fn source(&self, place: &PlaceState, choice: &Choice) -> Result<HireSource, DataError> {
        Ok(match choice.source {
            0 => {
                let mut rows = self.quitters.iter();
                let row = rows.find(|row| row.sex == choice.sex).ok_or_else(fail)?;
                HireSource::Quitter((*row).clone())
            }
            1 => HireSource::Unemployed(
                most_idle(self.unemployed.iter().map(|row| Idle {
                    pop: row.pop,
                    kind: &place.pops[row.pop].kind,
                    free: row.people.of(choice.sex),
                    adults: row.adults.of(choice.sex),
                }))
                .ok_or_else(fail)?,
            ),
            2 => {
                let mut rows = self.movement.iter();
                let (row, _) = rows
                    .find(|(_, people)| people.of(choice.sex) > 0)
                    .ok_or_else(fail)?;
                HireSource::Movement {
                    source_place: row.source_place,
                    source_pop: row.source_pop,
                    destination_kind: row.destination_kind.clone(),
                }
            }
            _ => return Err(fail()),
        })
    }
}

/// The groups of one job, in the order they are asked.
pub(super) struct HireTiers<'a>(Vec<Tier<'a>>);

impl<'a> HireTiers<'a> {
    /// A job of one kind, or one that anybody may hold, asks all together. A job of several kinds asks its own kinds one after the
    /// other, and the people who change their kind for it where they stand: a peasant without work becomes a labourer before the
    /// later kinds are asked, but nobody is made a monk or a nun while one of the later kinds is there. People in other work come
    /// after them, and people of other places last.
    pub(super) fn new(
        place: &PlaceState,
        input: &NextInputs<'a>,
        quitters: &'a [Quitter],
        unemployed: &'a [UnemployedPool],
    ) -> Self {
        let job = input.job;
        if !job.is_mixed() {
            let movement = input.movement.iter();
            return Self(vec![Tier {
                quitters: quitters.iter().collect(),
                unemployed: unemployed.iter().collect(),
                movement: movement.map(|row| (row, row.people.clone())).collect(),
            }]);
        }
        let of_kind = |kind: &String| Tier {
            quitters: quitters
                .iter()
                .filter(|row| place.pops[row.pop].kind == *kind)
                .collect(),
            unemployed: unemployed
                .iter()
                .filter(|row| place.pops[row.pop].kind == *kind)
                .collect(),
            movement: Vec::new(),
        };
        let movers = |local: bool, people: fn(&MovementPool) -> SexCounts| Tier {
            movement: input
                .movement
                .iter()
                .filter(|row| row.local == local)
                .map(|row| (row, people(row)))
                .collect(),
            ..Tier::default()
        };
        let idle = movers(true, |row| row.idle.clone());
        let at_work = movers(true, |row| SexCounts {
            women: row.people.women.saturating_sub(row.idle.women),
            men: row.people.men.saturating_sub(row.idle.men),
        });
        let from_elsewhere = movers(false, |row| row.people.clone());
        let mut tiers = vec![of_kind(&job.pop_types[0])];
        let later = job.later_kinds().iter().map(of_kind);
        if job.asks_peasants_second() {
            tiers.push(idle);
            tiers.extend(later);
        } else {
            tiers.extend(later);
            tiers.push(idle);
        }
        tiers.extend([at_work, from_elsewhere]);
        Self(tiers)
    }

    /// The next hire: with a target the sex it calls is sought in all groups before, in the second pass, the other one is; without a
    /// target the first group that has anybody for the job draws the sex.
    pub(super) fn next_hire(
        &self,
        place: &PlaceState,
        input: &NextInputs<'_>,
        room: &SexCounts,
    ) -> Result<Option<NextHire>, DataError> {
        let only = |sex: Sex| SexCounts {
            women: if sex == Sex::Woman { room.women } else { 0 },
            men: if sex == Sex::Man { room.men } else { 0 },
        };
        let target = input.job.sex_target.as_ref().map(|target| target.women);
        let rooms = match target {
            None => vec![room.clone()],
            Some(women) => match input.carry.called(women) {
                Some(Sex::Woman) => vec![only(Sex::Woman), only(Sex::Man)],
                Some(Sex::Man) => vec![only(Sex::Man), only(Sex::Woman)],
                None => return Ok(None),
            },
        };
        let tries = if input.pass == 1 { 1 } else { rooms.len() };
        for asked in &rooms[..tries] {
            for tier in &self.0 {
                let pools = tier.pools();
                if !pools.iter().any(|people| has_room(people, asked)) {
                    continue;
                }
                let Some(choice) = choose(input.carry, target, input.pass, &pools, room) else {
                    return Ok(None);
                };
                let source = tier.source(place, &choice)?;
                return Ok(Some(NextHire { choice, source }));
            }
        }
        Ok(None)
    }
}
