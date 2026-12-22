//! Mendelian conditions, lineage, penetrance and graded traits.

use super::*;

// --- Mendelian conditions --------------------------------------------------------------------------------------------

fn carriers(genetics: &Genetics, conditions: &[&str]) -> PopGenetics {
    let mut state = irish(genetics);
    for name in conditions {
        state.carrier.insert((*name).into(), PPB / 2);
    }
    state
}

fn copies(store: &CharacterStore, id: u64, name: &str) -> u8 {
    record(store, id).mendelian[name].copies
}

fn find(
    store: &mut CharacterStore,
    ctx: &Context<'_>,
    sex: Sex,
    state: &PopGenetics,
    name: &str,
    wanted: u8,
) -> u64 {
    for _ in 0..2000 {
        let id = founder(store, ctx, sex, state);
        if copies(store, id, name) == wanted {
            return id;
        }
    }
    panic!("no founder with {wanted} copies of {name}");
}

#[test]
fn an_ordinary_recessive_gives_a_quarter_affected_half_carriers_and_a_quarter_clear() {
    let genetics = &rules().genetics;
    let state = carriers(genetics, &["albino"]);
    let ctx = context(genetics, 31);
    let mut store = CharacterStore::default();
    let none = archive("ordinary");
    let father = find(&mut store, &ctx, Sex::Male, &state, "albino", 1);
    let mother = find(&mut store, &ctx, Sex::Female, &state, "albino", 1);
    let samples = 4000;
    let mut counts = [0_usize; 3];
    for index in 0..samples {
        let sex = if index % 2 == 0 {
            Sex::Male
        } else {
            Sex::Female
        };
        let id = child(&mut store, &ctx, sex, (father, mother), &state, &none).expect("child");
        let albino = record(&store, id).mendelian["albino"];
        counts[usize::from(albino.copies)] += 1;
        assert_eq!(
            albino.shows,
            albino.copies == 2,
            "penetrance 1: two copies show"
        );
    }
    within(
        permille(counts[2], samples),
        250,
        tolerance(250, samples),
        "affected",
    );
    within(
        permille(counts[1], samples),
        500,
        tolerance(500, samples),
        "carriers",
    );
    within(
        permille(counts[0], samples),
        250,
        tolerance(250, samples),
        "clear",
    );
}

#[test]
fn an_x_recessive_carrier_mother_gives_half_her_sons_the_condition_and_no_daughter() {
    let genetics = &rules().genetics;
    let state = carriers(genetics, &["bleeder"]);
    let ctx = context(genetics, 32);
    let mut store = CharacterStore::default();
    let none = archive("x");
    let mother = find(&mut store, &ctx, Sex::Female, &state, "bleeder", 1);
    let father = find(&mut store, &ctx, Sex::Male, &state, "bleeder", 0);
    let (mut sons, mut affected_sons, mut daughters, mut carrier_daughters) = (0, 0, 0, 0);
    for index in 0..4000 {
        let sex = if index % 2 == 0 {
            Sex::Male
        } else {
            Sex::Female
        };
        let id = child(&mut store, &ctx, sex, (father, mother), &state, &none).expect("child");
        let bleeder = record(&store, id).mendelian["bleeder"];
        if sex == Sex::Male {
            sons += 1;
            affected_sons += usize::from(bleeder.shows);
            assert_eq!(bleeder.shows, bleeder.copies == 1, "a man's one copy shows");
        } else {
            daughters += 1;
            carrier_daughters += usize::from(bleeder.copies == 1);
            assert!(!bleeder.shows, "no affected daughter");
            assert!(bleeder.copies <= 1);
        }
    }
    within(
        permille(affected_sons, sons),
        500,
        tolerance(500, sons),
        "affected sons",
    );
    within(
        permille(carrier_daughters, daughters),
        500,
        tolerance(500, daughters),
        "carrier daughters",
    );
}

#[test]
fn a_male_founder_has_one_x_copy_and_a_female_founder_two_and_no_y() {
    let extra = "[mendelian.y_mark]\nmode = \"y\"\npenetrance = 1.0\nallele = 1.0\n";
    let genetics = fixture(extra);
    let mut state = irish(&genetics);
    state.carrier.insert("bleeder".into(), PPB);
    assert_eq!(state.carrier["y_mark"], PPB);
    let ctx = context(&genetics, 33);
    let mut store = CharacterStore::default();
    let man = founder(&mut store, &ctx, Sex::Male, &state);
    let woman = founder(&mut store, &ctx, Sex::Female, &state);
    assert_eq!(
        (
            copies(&store, man, "bleeder"),
            copies(&store, woman, "bleeder")
        ),
        (1, 2)
    );
    assert_eq!(
        (
            copies(&store, man, "y_mark"),
            copies(&store, woman, "y_mark")
        ),
        (1, 0)
    );
    // A certain maternal condition is one copy in anyone.
    state.carrier.insert("twin_bearer".into(), PPB);
    let (man, woman) = (
        founder(&mut store, &ctx, Sex::Male, &state),
        founder(&mut store, &ctx, Sex::Female, &state),
    );
    assert_eq!(
        (
            copies(&store, man, "twin_bearer"),
            copies(&store, woman, "twin_bearer")
        ),
        (1, 1)
    );
}

#[test]
fn the_y_line_passes_from_fathers_to_every_son_and_the_maternal_line_from_mothers_to_all() {
    let extra = "[mendelian.y_mark]\nmode = \"y\"\npenetrance = 1.0\nallele = 0.5\n";
    let genetics = fixture(extra);
    let mut state = irish(&genetics);
    state.carrier.insert("twin_bearer".into(), PPB / 2);
    let ctx = context(&genetics, 34);
    let mut store = CharacterStore::default();
    let none = archive("lineage");
    let mut men: Vec<u64> = Vec::new();
    let mut women: Vec<u64> = Vec::new();
    for _ in 0..60 {
        men.push(founder(&mut store, &ctx, Sex::Male, &state));
        women.push(founder(&mut store, &ctx, Sex::Female, &state));
    }
    let mut pick = Lcg(9);
    for _ in 0..4 {
        let (mut next_men, mut next_women) = (Vec::new(), Vec::new());
        for index in 0..120 {
            let sex = if index % 2 == 0 {
                Sex::Male
            } else {
                Sex::Female
            };
            let (father, mother) = (men[pick.next(men.len())], women[pick.next(women.len())]);
            let id = child(&mut store, &ctx, sex, (father, mother), &state, &none).expect("child");
            let (f, m, c) = (
                record(&store, father),
                record(&store, mother),
                record(&store, id),
            );
            assert_eq!(c.paternal, f.paternal, "everyone records the father's line");
            assert_eq!(
                c.maternal, m.maternal,
                "everyone gets the mother's mitochondria"
            );
            let y = c.mendelian["y_mark"].copies;
            assert_eq!(
                y,
                if sex == Sex::Male {
                    f.mendelian["y_mark"].copies
                } else {
                    0
                }
            );
            let twin = c.mendelian["twin_bearer"];
            assert_eq!(
                twin.copies, m.mendelian["twin_bearer"].copies,
                "the mother's, whatever the father has"
            );
            assert_eq!(
                twin.shows,
                twin.copies == 1 && sex == Sex::Female,
                "shown by women only"
            );
            if sex == Sex::Male {
                next_men.push(id);
            } else {
                next_women.push(id);
            }
        }
        (men, women) = (next_men, next_women);
    }
}

#[test]
fn expression_follows_penetrance_and_the_sex_limit_for_founders() {
    let extra = "\
[mendelian.certain]\nmode = \"ordinary\"\ndominance = \"dominant\"\npenetrance = 1.0\nallele = 1.0\n\
[mendelian.never]\nmode = \"ordinary\"\ndominance = \"dominant\"\npenetrance = 0.0\nallele = 1.0\n\
[mendelian.hidden_in_men]\nmode = \"ordinary\"\ndominance = \"dominant\"\npenetrance = 1.0\nallele = 1.0\nshows_in = \"women\"\n\
[mendelian.recessive_clear]\nmode = \"ordinary\"\ndominance = \"recessive\"\npenetrance = 1.0\nallele = 0.0\n";
    let genetics = fixture(extra);
    let state = irish(&genetics);
    let ctx = context(&genetics, 35);
    let mut store = CharacterStore::default();
    for sex in [Sex::Male, Sex::Female] {
        let id = founder(&mut store, &ctx, sex, &state);
        let r = record(&store, id);
        assert!(r.mendelian["certain"].shows);
        assert!(!r.mendelian["never"].shows);
        assert_eq!(
            r.mendelian["hidden_in_men"].copies, 2,
            "both sexes carry it"
        );
        assert_eq!(r.mendelian["hidden_in_men"].shows, sex == Sex::Female);
        assert!(!r.mendelian["recessive_clear"].shows);
    }
}

#[test]
fn deaf_and_blind_are_weak_dominants_that_show_about_a_tenth_of_the_time() {
    let genetics = &rules().genetics;
    let mut state = irish(genetics);
    state.carrier.insert("deaf".into(), PPB);
    state.carrier.insert("blind".into(), PPB);
    let ctx = context(genetics, 36);
    let mut store = CharacterStore::default();
    let samples = 4000;
    let (mut deaf, mut blind) = (0, 0);
    for _ in 0..samples {
        let id = founder(&mut store, &ctx, Sex::Male, &state);
        let r = record(&store, id);
        assert_eq!(
            (r.mendelian["deaf"].copies, r.mendelian["blind"].copies),
            (2, 2)
        );
        deaf += usize::from(r.mendelian["deaf"].shows);
        blind += usize::from(r.mendelian["blind"].shows);
    }
    within(
        permille(deaf, samples),
        100,
        tolerance(100, samples),
        "deaf",
    );
    within(
        permille(blind, samples),
        100,
        tolerance(100, samples),
        "blind",
    );
}

// --- graded traits ---------------------------------------------------------------------------------------------------

fn leveled(
    store: &mut CharacterStore,
    ctx: &Context<'_>,
    sex: Sex,
    base: &PopGenetics,
    level: u8,
) -> u64 {
    let mut state = base.clone();
    state
        .founder
        .insert("beauty".into(), if level == 0 { 0 } else { PPB });
    for _ in 0..5000 {
        let id = founder(store, ctx, sex, &state);
        if record(store, id).level["beauty"] == level {
            return id;
        }
    }
    panic!("no founder of level {level}");
}

/// A row of inheritance-math-r1's exact table (percent x 10, levels none..SSS): the children's distribution.
fn graded_row(father: u8, mother: u8, expected: [u64; 7], seed: u64) {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, seed);
    let mut store = CharacterStore::default();
    let none = archive(&format!("graded-{father}-{mother}-{seed}"));
    let dad = leveled(&mut store, &ctx, Sex::Male, &state, father);
    let mum = leveled(&mut store, &ctx, Sex::Female, &state, mother);
    let samples = 6000;
    let mut counts = [0_usize; 7];
    for index in 0..samples {
        let sex = if index % 2 == 0 {
            Sex::Male
        } else {
            Sex::Female
        };
        let id = child(&mut store, &ctx, sex, (dad, mum), &state, &none).expect("child");
        counts[usize::from(record(&store, id).level["beauty"])] += 1;
    }
    for (level, wanted) in expected.into_iter().enumerate() {
        within(
            permille(counts[level], samples),
            wanted,
            tolerance(wanted, samples),
            &format!("father {father} mother {mother} level {level}"),
        );
    }
}

#[test]
fn graded_children_follow_the_designed_distribution_none_by_none() {
    graded_row(0, 0, [989, 8, 2, 1, 0, 0, 0], 41);
}

#[test]
fn graded_children_follow_the_designed_distribution_c_by_none() {
    graded_row(1, 0, [740, 247, 12, 1, 0, 0, 0], 42);
}

#[test]
fn graded_children_follow_the_designed_distribution_a_by_s() {
    graded_row(3, 4, [0, 4, 155, 589, 243, 10, 0], 43);
}

#[test]
fn graded_children_follow_the_designed_distribution_sss_by_none() {
    graded_row(6, 0, [157, 142, 181, 185, 151, 99, 84], 44);
}
