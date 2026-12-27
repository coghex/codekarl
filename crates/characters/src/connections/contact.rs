//! Contact, circle membership, ancestry and strand probabilities.

use super::{
    Candidate, Chance, ENVY, FEAR, FRIEND, HATRED, HUMOURS_AT, LOVE, LOVER, Lines, ONE, RESPECT,
    RIVAL, age_at, day_start, manner, power, vice,
};
use crate::{
    ArchiveSink, Character, CharacterStore, Error, Office, Populations, UNKNOWN, character_stream,
};
use ck_economy::{
    events::{BOND_KINDS, Connections},
    genetics::PPB,
};
use ck_sim::GameTime;
use std::collections::BTreeMap;

impl CharacterStore {
    /// The stream of `id` and `purpose` for a draw dated `when`: the game's stable seed and the start of that day, so a live draw and a
    /// replay of the same date, and the draws of a calendar year, are the same whenever they are taken.
    pub(crate) fn dated_stream(
        &self,
        pass_seed: u64,
        id: u64,
        purpose: &str,
        when: GameTime,
    ) -> Result<ck_sim::Stream, Error> {
        Ok(character_stream(
            self.daily_seed(pass_seed, when)?,
            id,
            purpose,
            day_start(when)?,
        ))
    }

    /// Whether a living `ruler`-marked character lives at `place` (in any pop).
    pub(super) fn ruler_at(&self, place: &str) -> bool {
        self.by_place.get(place).is_some_and(|ids| {
            ids.iter().any(|id| {
                #[cfg(feature = "test-fixtures")]
                self.visited.0.set(self.visited.0.get() + 1);
                self.live
                    .get(id)
                    .is_some_and(|c| c.office == Some(Office::Ruler))
            })
        })
    }

    /// The contact of `a` and `b` in ppb, and whether they share a live setting other than the same location (CK-368 §3). Computed,
    /// never stored: the highest shared live setting plus `extra_setting` for each further one, capped at 1.
    pub(crate) fn contact<P: Populations>(
        rules: &Connections,
        populations: &P,
        a: &Character,
        b: &Character,
        ruler_here: bool,
    ) -> (u32, bool) {
        if a.pop.place != b.pop.place || !rules.loaded {
            return (0, false);
        }
        let live = |name: &str| {
            rules
                .settings
                .get(name)
                .filter(|setting| setting.live)
                .map(|setting| setting.contact_ppb)
        };
        let mut shared: Vec<u32> = Vec::new();
        let mut elsewhere = false;
        if a.pop == b.pop {
            if let Some(value) = live("household") {
                let house = !a.life.house.is_empty() && a.life.house == b.life.house;
                if house || close_kin(a, b) {
                    shared.push(value);
                    elsewhere = true;
                }
            }
            if let Some(value) = live("monastery")
                && populations.kind(&a.pop).as_deref() == Some("clergy")
            {
                shared.push(value);
                elsewhere = true;
            }
        } else if let Some(value) = live("same_location") {
            shared.push(value);
        }
        if let Some(value) = live("court")
            && ruler_here
            && populations.kind(&a.pop).as_deref() == Some("noble")
            && populations.kind(&b.pop).as_deref() == Some("noble")
        {
            shared.push(value);
            elsewhere = true;
        }
        let Some(best) = shared.iter().copied().max() else {
            return (0, false);
        };
        let extra = u64::from(rules.extra_setting_ppb) * (shared.len() as u64 - 1);
        let total = (u64::from(best) + extra).min(u64::from(PPB));
        (u32::try_from(total).unwrap_or(PPB), elsewhere)
    }

    /// The contact of two live characters now.
    pub(crate) fn contact_now<P: Populations>(
        &self,
        rules: &Connections,
        populations: &P,
        a: &Character,
        b: &Character,
    ) -> u32 {
        Self::contact(rules, populations, a, b, self.ruler_at(&a.pop.place)).0
    }

    /// The circle of `a` on `when` (CK-368 §4): the live characters at its location aged `min_age` or more whose contact is at least the
    /// floor, the `size` closest by contact, ties by id. Found through the place index: the work is the characters at `a`'s location.
    pub(crate) fn circle<P: Populations>(
        &self,
        rules: &Connections,
        populations: &P,
        a: &Character,
        when: GameTime,
    ) -> Result<Vec<Candidate>, Error> {
        let mut found: Vec<Candidate> = Vec::new();
        let ruler_here = self.ruler_at(&a.pop.place);
        for id in self.by_place.get(&a.pop.place).into_iter().flatten() {
            #[cfg(feature = "test-fixtures")]
            self.visited.0.set(self.visited.0.get() + 1);
            let Some(b) = self.live.get(id) else {
                continue;
            };
            if b.id == a.id || age_at(b, when)? < rules.circle.min_age {
                continue;
            }
            let (contact, elsewhere) = Self::contact(rules, populations, a, b, ruler_here);
            if contact >= rules.circle.floor_ppb {
                found.push((b.id, contact, elsewhere));
            }
        }
        found.sort_by_key(|(id, contact, _)| (std::cmp::Reverse(*contact), *id));
        found.truncate(rules.circle.size as usize);
        Ok(found)
    }

    /// The parents and grandparents of `c`, live or archived, held in `cache`.
    pub(super) fn lines<A: ArchiveSink>(
        &self,
        archive: &A,
        cache: &mut BTreeMap<u64, Lines>,
        c: &Character,
    ) -> Result<Lines, Error> {
        if let Some(lines) = cache.get(&c.id) {
            return Ok(lines.clone());
        }
        let [parents, grandparents, _] = self.ancestors(archive, c)?;
        let lines = [parents, grandparents];
        cache.insert(c.id, lines.clone());
        Ok(lines)
    }

    /// Whether `a` and `b` are kin for a lover or a love: they share a parent or a grandparent, or one is the other's parent, grandparent,
    /// or uncle or aunt (a sibling of a parent, of the half blood too).
    fn kin<A: ArchiveSink>(
        &self,
        archive: &A,
        cache: &mut BTreeMap<u64, Lines>,
        a: &Character,
        b: &Character,
    ) -> Result<bool, Error> {
        if [a.father, a.mother].contains(&b.id) || [b.father, b.mother].contains(&a.id) {
            return Ok(true);
        }
        let (x, y) = (
            self.lines(archive, cache, a)?,
            self.lines(archive, cache, b)?,
        );
        // A parent of an uncle or aunt is a grandparent of the niece or nephew.
        let elder = |id: u64, own: &Lines, other: &Lines| {
            other[1].contains(&id) || !own[0].is_disjoint(&other[1])
        };
        Ok(
            (0..2).any(|generation| !x[generation].is_disjoint(&y[generation]))
                || elder(a.id, &x, &y)
                || elder(b.id, &y, &x),
        )
    }

    /// The chance in ppb that a bond of `kind` (friend, rival or lover) forms or grows between `a` and `b` in a year: `base x contact x
    /// factors` (CK-368 §4), exact, a negative result 0, capped at 1.
    ///
    /// # Errors
    /// An archive read failure and a date outside the calendar.
    #[expect(
        clippy::too_many_arguments,
        clippy::many_single_char_names,
        reason = "the rules, the archive and its cache, the kind, both characters, the contact and the date are all inputs; a and b are the pair"
    )]
    pub(crate) fn bond_chance<A: ArchiveSink>(
        &self,
        rules: &Connections,
        archive: &A,
        cache: &mut BTreeMap<u64, Lines>,
        kind: usize,
        a: &Character,
        b: &Character,
        contact: u32,
        when: GameTime,
    ) -> Result<u32, Error> {
        let s = &rules.strands;
        let (age_a, age_b) = (age_at(a, when)?, age_at(b, when)?);
        let gap = |years: u32| {
            (
                u128::from(years),
                u128::from(years) + u128::from(age_a.abs_diff(age_b)),
            )
        };
        let mut chance = Chance::default();
        chance.push(i128::from(contact), ONE.unsigned_abs());
        match kind {
            FRIEND => {
                chance.linear(
                    s.friend_gregarious,
                    manner(a, "solitary_gregarious") + manner(b, "solitary_gregarious"),
                    2,
                    Some(100_000_000),
                );
                chance.linear(
                    s.friend_kindness,
                    vice(a, "envy_kindness") + vice(b, "envy_kindness"),
                    2,
                    Some(100_000_000),
                );
                let humours: i128 = (0..4)
                    .map(|i| {
                        i128::from(a.genetics.value[HUMOURS_AT + i])
                            .abs_diff(i128::from(b.genetics.value[HUMOURS_AT + i]))
                            .cast_signed()
                    })
                    .sum();
                // `1 + w x (1 - sum / 20)`, the sum in thousandths of a point.
                let denominator = 20_000 * ONE;
                chance.push(
                    denominator + i128::from(s.friend_humours_alike) * (20_000 - humours),
                    denominator.unsigned_abs(),
                );
                for c in [a, b] {
                    chance.ppb(s.friend_withdrawn[usize::from(c.grade("melancholy"))]);
                    chance.ppb(s.friend_withdrawn[usize::from(c.grade("recluse"))]);
                }
                let (drunk_a, drunk_b) = (a.grade("drunkard"), b.grade("drunkard"));
                if drunk_a > 0 && drunk_b > 0 {
                    chance.ppb(s.friend_drunkards[usize::from(drunk_a.min(drunk_b))]);
                }
                let (n, d) = gap(s.friend_age_gap);
                chance.push(i128::try_from(n).unwrap_or(0), d);
            }
            RIVAL => {
                if power(a) == power(b) && power(a) > 0 {
                    chance.ppb(s.rival_same_power);
                }
                chance.linear(
                    s.rival_ambition,
                    manner(a, "content_ambitious") + manner(b, "content_ambitious"),
                    2,
                    Some(100_000_000),
                );
                chance.linear(
                    s.rival_envy,
                    vice(a, "envy_kindness") + vice(b, "envy_kindness"),
                    2,
                    Some(100_000_000),
                );
                if [a.father, a.mother].contains(&b.id) || [b.father, b.mother].contains(&a.id) {
                    chance.ppb(s.rival_parent_child);
                }
                let (n, d) = gap(s.rival_age_gap);
                chance.push(i128::try_from(n).unwrap_or(0), d);
            }
            LOVER => {
                if !(attracted(a, b) && attracted(b, a))
                    || age_a.min(age_b) < rules.circle.lover_min_age
                    || self.kin(archive, cache, a, b)?
                {
                    return Ok(0);
                }
                chance.linear(
                    s.lover_lust,
                    vice(a, "lust_chastity") + vice(b, "lust_chastity"),
                    2,
                    Some(50_000_000),
                );
                for c in [a, b] {
                    chance.ppb(s.lover_beauty[usize::from(c.grade("beauty"))]);
                    chance.ppb(s.lover_ill_favoured[usize::from(c.grade("ill_favoured"))]);
                }
                let elsewhere = |c: &Character, other: u64| {
                    c.spouses
                        .iter()
                        .any(|spouse| *spouse != other && self.live.contains_key(spouse))
                };
                if elsewhere(a, b.id) || elsewhere(b, a.id) {
                    chance.ppb(s.lover_married_elsewhere);
                }
                let (n, d) = gap(s.lover_age_gap);
                chance.push(i128::try_from(n).unwrap_or(0), d);
            }
            _ => return Ok(0),
        }
        Ok(chance.finish(s.base_ppb.get(BOND_KINDS[kind]).copied().unwrap_or(0)))
    }

    /// The chance in ppb of `a`'s feeling of `kind` (love, respect, envy, fear or hatred) toward `b` in a year (CK-368 §4).
    ///
    /// # Errors
    /// An archive read failure.
    #[expect(
        clippy::too_many_arguments,
        reason = "the rules, the archive and its cache, the kind, both characters and the contact are all inputs"
    )]
    pub(crate) fn feeling_chance<A: ArchiveSink>(
        &self,
        rules: &Connections,
        archive: &A,
        cache: &mut BTreeMap<u64, Lines>,
        kind: usize,
        a: &Character,
        b: &Character,
        contact: u32,
    ) -> Result<u32, Error> {
        let s = &rules.strands;
        let mut chance = Chance::default();
        chance.push(i128::from(contact), ONE.unsigned_abs());
        match kind {
            LOVE => {
                if a.spouses.contains(&b.id) {
                    chance.ppb(s.love_spouse);
                }
                if [a.father, a.mother].contains(&b.id) || [b.father, b.mother].contains(&a.id) {
                    chance.ppb(s.love_parent_child);
                }
                if attracted(a, b) && !self.kin(archive, cache, a, b)? {
                    chance.ppb(s.love_beauty[usize::from(b.grade("beauty"))]);
                }
            }
            RESPECT => {
                // (1 + fame_per x max(0, b's fame) / 10) x (b's skills / divisor) x (1 + power_per x b's power).
                chance.linear(
                    s.respect_fame_per,
                    i128::from(b.personality.fame.max(0)),
                    1,
                    None,
                );
                let skills: i128 = b.life.skills.values().map(|level| i128::from(*level)).sum();
                chance.push(skills, 1000 * u128::from(s.respect_skills_divisor));
                chance.push(
                    ONE + i128::from(s.respect_power_per) * power(b),
                    ONE.unsigned_abs(),
                );
            }
            ENVY => {
                let envy = (-vice(a, "envy_kindness")).max(0);
                let divisor = i128::from(s.envy_divisor);
                chance.push(
                    envy * ONE + i128::from(s.envy_floor) * 1000 * divisor,
                    (1000 * divisor * ONE).unsigned_abs(),
                );
                chance.push(
                    ONE + i128::from(s.envy_beauty_per_grade) * i128::from(b.grade("beauty")),
                    ONE.unsigned_abs(),
                );
                if power(b) > power(a) {
                    chance.ppb(s.envy_more_power);
                }
            }
            FEAR => {
                chance.push((power(b) - power(a)).max(0), 1);
                chance.push(
                    ONE + i128::from(s.fear_rage_per_grade) * i128::from(b.grade("rage_fits")),
                    ONE.unsigned_abs(),
                );
                if b.grade("ill_favoured") >= 4 {
                    chance.ppb(s.fear_grim_face);
                }
                chance.linear(s.fear_daring_per_point, manner(a, "wary_daring"), 1, None);
            }
            HATRED => {
                chance.linear(s.hatred_patience, vice(a, "wrath_patience"), 1, None);
                chance.linear(s.hatred_kindness, vice(a, "envy_kindness"), 1, None);
            }
            _ => return Ok(0),
        }
        Ok(chance.finish(
            s.base_ppb
                .get(ck_economy::events::ALL_KINDS[kind])
                .copied()
                .unwrap_or(0),
        ))
    }
}

/// Whether `a` is drawn to `b` by orientation alone.
fn attracted(a: &Character, b: &Character) -> bool {
    a.ties.orientation.attracted(a.sex == b.sex)
}

/// Whether two characters are close kin: a parent, child, sibling (sharing a known parent) or spouse.
fn close_kin(a: &Character, b: &Character) -> bool {
    let parents = |c: &Character| [c.father, c.mother].into_iter().filter(|p| *p != UNKNOWN);
    a.spouses.contains(&b.id)
        || b.spouses.contains(&a.id)
        || parents(a).any(|p| p == b.id)
        || parents(b).any(|p| p == a.id)
        || parents(a).any(|p| parents(b).any(|q| p == q))
}
