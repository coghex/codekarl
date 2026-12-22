//! Passions, birthdays and happenings that make strands.

use super::{
    PassionTarget, TARGET_KINDS, age_at, date_of, is_bond, kind_index, plus_years, year_of,
};
use crate::{
    ArchiveSink, Character, CharacterStore, Error, Office, Populations, Tier, UNKNOWN,
    events::{
        EventError, FirstError, LogSink, World, age_years, conclude, exact_ppb, holds, keep,
        pop_facts,
    },
    genetics::roll,
    ties::{MAX_STRENGTH, Passion},
};
use ck_economy::{
    events::{Moment, MomentTrigger, PASSION_KINDS, Target},
    genetics::PPB,
};
use ck_sim::GameTime;
use std::collections::BTreeSet;

/// The strand rule (`[strands.happenings]`) a happening of this name is bound to, or `""`.
fn strand_rule_name(happening: &str) -> &'static str {
    match happening {
        "battle_comrades" => "battle_comrades",
        "rescued" => "rescue",
        "insulted" => "insult",
        "kin_killed" => "kin_killed",
        "duel" => "duel",
        _ => "",
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Passions

impl CharacterStore {
    /// Whether `c` meets the extra conditions of a live moment (CK-368 §6): `ruler_years_min`, `years_in_pop_min`, `in_ruling_house` and
    /// `standing_min`, on top of the conditions of slice 4.
    pub(super) fn moment_holds(
        &self,
        c: &Character,
        moment: &Moment,
        when: GameTime,
    ) -> Result<bool, Error> {
        let since = |from: GameTime| -> Result<u32, Error> {
            Ok(age_years(date_of(from)?, date_of(when)?))
        };
        let w = &moment.when;
        if let Some(years) = w.ruler_years_min {
            let from = c.ties.office_since.map_or(c.ties.location_since, |office| {
                office.max(c.ties.location_since)
            });
            if c.office != Some(Office::Ruler) || since(from)? < years {
                return Ok(false);
            }
        }
        if let Some(years) = w.years_in_pop_min
            && since(c.ties.in_pop_since)? < years
        {
            return Ok(false);
        }
        if w.in_ruling_house && !self.ruling_house(&c.life.house) {
            return Ok(false);
        }
        if let Some(fame) = w.fame_min
            && c.personality.fame < fame
        {
            return Ok(false);
        }
        Ok(true)
    }

    /// The target of a moment's passion for `c` (CK-368 §6), or `None` when it has none (a houseless character's house, an unresolved pop).
    fn passion_target<P: Populations>(
        populations: &P,
        c: &Character,
        target: &Target,
        killer_house: Option<&str>,
    ) -> Option<PassionTarget> {
        let (kind, key) = match target {
            Target::KillerHouse => (2, killer_house?.to_owned()),
            Target::Location => (0, c.pop.place.clone()),
            Target::Religion => (1, populations.religion(&c.pop)?),
            Target::House => (2, c.life.house.clone()),
            Target::Culture => (3, populations.culture(&c.pop)?),
            Target::Deferred(_) => return None,
        };
        (!key.is_empty()).then_some(PassionTarget { kind, key })
    }

    /// Run the live moments that `trigger` starts for `id` on `when`: each whose conditions hold rolls its chance times the tier factor
    /// (purpose `passion.<moment>`) and, on success, starts or renews a passion.
    fn run_moments<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        trigger: &MomentTrigger,
        killer_house: Option<&str>,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        let full = self.tier(id, when) == Some(Tier::Full);
        let tier = if full {
            rules.passions.full_ppb
        } else {
            rules.passions.coarse_ppb
        };
        for moment in rules
            .passions
            .moments
            .iter()
            .filter(|m| m.live && m.trigger == *trigger)
        {
            let Some(c) = self.live.get(&id) else {
                return Ok(());
            };
            let pop = pop_facts(world.rules, world.populations, &c.pop)?;
            if !holds(&moment.when, c, &pop, age_at(c, when)?)
                || !self.moment_holds(c, moment, when)?
            {
                continue;
            }
            let chance = exact_ppb(moment.chance_ppb, &[(u128::from(tier), u128::from(PPB))]);
            let purpose = format!("passion.{}", moment.key);
            if chance == 0
                || !roll(
                    &mut self.dated_stream(world.seed, id, &purpose, when)?,
                    chance,
                )?
            {
                continue;
            }
            self.gain_passion(world, id, moment, killer_house, when, first);
        }
        Ok(())
    }

    /// Start a passion at `start_strength` or add 1 to the same kind and target (max 10), setting `renewed`; the lines are written after.
    pub(super) fn gain_passion<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        moment: &Moment,
        killer_house: Option<&str>,
        when: GameTime,
        first: &mut FirstError,
    ) {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        let Some(c) = self.live.get_mut(&id) else {
            return;
        };
        let Some(target) = Self::passion_target(world.populations, c, &moment.target, killer_house)
        else {
            return;
        };
        let Some(kind) = PASSION_KINDS.iter().position(|known| *known == moment.kind) else {
            return;
        };
        let kind = u8::try_from(kind).unwrap_or(0);
        let name = c.name.clone();
        let (line, new) = if let Some(passion) = c
            .ties
            .passions
            .iter_mut()
            .find(|p| p.kind == kind && p.target == target)
        {
            let old = passion.strength;
            passion.strength = (old + 1).min(MAX_STRENGTH);
            passion.renewed = passion.renewed.max(when);
            (
                (old < MAX_STRENGTH && passion.strength == MAX_STRENGTH)
                    .then(|| rules.passion_at_10.clone()),
                passion.strength,
            )
        } else {
            let start = u8::try_from(rules.passions.start_strength)
                .unwrap_or(1)
                .clamp(1, MAX_STRENGTH);
            c.ties.passions.push(Passion {
                kind,
                target: target.clone(),
                strength: start,
                renewed: when,
                last_fade: when,
            });
            (rules.passion_gained.get(&moment.kind).cloned(), start)
        };
        let _ = new;
        if let Some(text) = line {
            let rendered = text
                .replace("{name}", &name)
                .replace("{target}", &Self::target_text(world.populations, &target))
                .replace("{kind}", &moment.kind);
            Self::line(world, id, when, &rendered, first);
        }
    }

    /// The text a log line shows for a passion's target: the source's display name, else the canonical key.
    fn target_text<P: Populations>(populations: &P, target: &PassionTarget) -> String {
        TARGET_KINDS
            .get(usize::from(target.kind))
            .and_then(|kind| populations.target_name(kind, &target.key))
            .unwrap_or_else(|| target.key.clone())
    }

    /// The fade of `id`'s passions on `when` (CK-368 §6): while `when` is at or past the later of `renewed` and `last_fade` plus
    /// `fade_years`, a passion loses 1 and its last fade advances by `fade_years`; at 0 it ends.
    fn fade_passions<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        let years = rules.passions.fade_years;
        let Some(c) = self.live.get_mut(&id) else {
            return Ok(());
        };
        let name = c.name.clone();
        let mut ended = Vec::new();
        for passion in &mut c.ties.passions {
            loop {
                let due = plus_years(passion.renewed.max(passion.last_fade), years)?;
                if when < due {
                    break;
                }
                passion.strength = passion.strength.saturating_sub(1);
                passion.last_fade = due;
                if passion.strength == 0 {
                    ended.push((passion.kind, passion.target.clone()));
                    break;
                }
            }
        }
        c.ties.passions.retain(|p| p.strength > 0);
        for (kind, target) in ended {
            let label = PASSION_KINDS.get(usize::from(kind)).copied().unwrap_or("");
            let rendered = rules
                .passion_faded
                .replace("{name}", &name)
                .replace("{target}", &Self::target_text(world.populations, &target))
                .replace("{kind}", label);
            Self::line(world, id, when, &rendered, first);
        }
        Ok(())
    }

    /// A character's yearly passions on `when`: the yearly moments first (a renewal on a due date happens before the fade), then the fade.
    pub(super) fn connection_passions<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        if !world.lifecycle.connections.loaded {
            return Ok(());
        }
        self.run_moments(world, id, &MomentTrigger::Yearly, None, when, first)?;
        self.fade_passions(world, id, when, first)
    }

    /// Stage 11 of the birthday (CK-368 §4, §6): the strand rolls, the feeling fade and the passions, after the marriage wish.
    pub(crate) fn connection_birthday<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        if !rules.loaded {
            return Ok(());
        }
        let year = year_of(when)?;
        let full = self.tier(id, when) == Some(Tier::Full);
        // A character promoted to the full tier keeps its strands and rolls as full tier from this birthday. Its passions for the years it
        // spent in the coarse tier are backfilled by the first daily pass after the promotion, which starts the day (CK-368 §9), never here.
        self.connection_rolls(world, id, when, first)?;
        self.connection_fade(world, id, when, first)?;
        if full && let Some(c) = self.live.get_mut(&id) {
            c.ties.last_full = c.ties.last_full.max(year);
        }
        self.connection_passions(world, id, when, first)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Happenings that make strands (CK-368 §5)

impl CharacterStore {
    /// The strand rules and passion moments of a happening reported to `id`, after its events (CK-368 §5, §6). The strand rules run only
    /// if both characters are still alive.
    ///
    /// | happening | rule | strands |
    /// |---|---|---|
    /// | `battle_comrades` | `battle_comrades` | friend (a bond, one roll for the pair) |
    /// | `rescued` | `rescue` | love and respect of `id` toward the counterpart |
    /// | `insulted` | `insult` | hatred of `id` toward the counterpart |
    /// | `kin_killed` | `kin_killed` | hatred of `id` toward the counterpart (the killer) |
    /// | `duel` | `duel` | rival (a bond) and respect each toward the other |
    ///
    /// # Errors
    /// Refuses arithmetic that does not fit; a life-log failure is kept in `first`.
    pub(crate) fn after_happening<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        happening: &str,
        counterpart: Option<u64>,
        date: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        if !rules.loaded || !self.live.contains_key(&id) {
            return Ok(());
        }
        // The draws below are on the game's own seed: fixed here, after the happening's events have committed, if no pass has fixed it.
        self.fix_seed(world.seed);
        let rule = strand_rule_name(happening);
        if let Some(other) = counterpart
            && other != id
            && let Some(rule_data) = rules.strands.happenings.get(rule)
            // A rule whose chance is zero changes no strand, so it reaches no pair (CK-368 §9).
            && rule_data.chance_ppb > 0
        {
            let year = year_of(date)?;
            for kind_name in &rule_data.kinds {
                let Some(kind) = kind_index(kind_name) else {
                    continue;
                };
                let both = rule == "duel" && !is_bond(kind);
                let sides: Vec<(u64, u64)> = if both {
                    vec![(id, other), (other, id)]
                } else {
                    vec![(id, other)]
                };
                for (holder, partner) in sides {
                    if !self.live.contains_key(&holder) || !self.live.contains_key(&partner) {
                        continue;
                    }
                    let purpose = format!("happening.{rule}.{kind_name}.{partner}");
                    if roll(
                        &mut self.dated_stream(world.seed, holder, &purpose, date)?,
                        rule_data.chance_ppb,
                    )? && let Some(change) = self.bump(holder, partner, kind, year)
                    {
                        self.strand_lines(world, kind, change, holder, partner, date, first);
                    }
                }
            }
        }
        // The moments the happening starts: a killer's house comes from his live or archived record.
        let killer_house = match counterpart {
            Some(other) if happening == "kin_killed" => self
                .record(&*world.archive, other)?
                .map(|killer| killer.life.house),
            _ => None,
        };
        if self.live.contains_key(&id) {
            self.run_moments(
                world,
                id,
                &MomentTrigger::Happening(happening.to_owned()),
                killer_house.as_deref(),
                date,
                first,
            )?;
        }
        Ok(())
    }

    /// Report a killing (CK-368 §5), used after the victim's death has committed: the victim's record is read from the archive (or live,
    /// if called before death) and no event is dispatched for the victim. `kin_killed` is dispatched with the killer as counterpart to
    /// each surviving close kin of the victim (parents, children, siblings and spouses, each once); the hatred applies only if the
    /// killer is alive, and the passion goes toward the killer's house from his live or archived record.
    ///
    /// # Errors
    /// Refuses a victim nobody holds and an archive read that fails; the first failure of a later step is returned once every relative has
    /// been looked at.
    pub fn report_killing<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        victim: u64,
        killer: u64,
        date: GameTime,
    ) -> Result<(), EventError> {
        self.fix_seed(world.seed);
        let record = self
            .record(&*world.archive, victim)?
            .ok_or(Error::MissingCharacter)?;
        let mut kin: BTreeSet<u64> = BTreeSet::new();
        let parents: Vec<u64> = [record.father, record.mother]
            .into_iter()
            .filter(|parent| *parent != UNKNOWN)
            .collect();
        kin.extend(parents.iter().copied());
        kin.extend(record.spouses.iter().copied());
        kin.extend(self.children_of(&*world.archive, victim)?);
        for parent in &parents {
            kin.extend(self.children_of(&*world.archive, *parent)?);
        }
        kin.remove(&victim);
        let mut first: FirstError = None;
        for relative in kin {
            if !self.live.contains_key(&relative) {
                continue;
            }
            if let Err(error) =
                self.report_happening_with(world, relative, "kin_killed", Some(killer), date)
            {
                keep(&mut first, error);
            }
        }
        conclude(first)
    }
}
