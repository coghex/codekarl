//! Archive transactions, corrupt frames and scoped readers and logs.

use super::*;

/// A request for a man whose two dead parents are both archived, so that two archive records are published together.
fn old_man() -> GenerateRequest {
    request(Sex::Male, date(690, 1, 1), date(692, 12, 31), "old")
}

/// A seed for which `old_man` has two dead parents.
fn seed_with_two_dead_parents() -> u64 {
    (0..80)
        .find(|seed| {
            let pops = tara();
            let mut env = Env::new("probe");
            let mut store = CharacterStore::default();
            store
                .generate(&mut world(shipped(), &mut env, &pops, *seed), &old_man())
                .is_ok_and(|made| made.archived.len() == 2)
        })
        .expect("a seed with two dead parents")
}

fn fail_after(first: u32, batch: bool, tag: &str) -> FailAfter {
    FailAfter {
        inner: ck_characters::Archive::open(path(tag)).expect("archive"),
        ok: std::cell::Cell::new(first),
        batch,
    }
}

#[test]
fn a_refused_batch_leaves_the_archive_and_the_store_as_they_were_and_the_retry_links_everyone() {
    let seed = seed_with_two_dead_parents();
    let pops = tara();
    let mut archive = fail_after(1, true, "batch-arch");
    let mut logs = ck_characters::LifeLog::open(path("batch-logs")).expect("logs");
    let mut store = CharacterStore::default();
    {
        let mut w = ck_characters::World {
            rules: &rules().events,
            personality: &rules().personality,
            genetics: &rules().genetics,
            lifecycle: shipped(),
            seed,
            populations: &pops,
            archive: &mut archive,
            logs: &mut logs,
        };
        let error = store.generate(&mut w, &old_man()).unwrap_err();
        assert!(matches!(error, EventError::Archive(_)), "{error:?}");
    }
    // Nothing of the rejected family was published, and the live state is as it was.
    assert_eq!(store, CharacterStore::default());
    assert_eq!(archive.inner.ids().count(), 0);
    assert_whole_in(&store, &archive.inner, &pops);
    // The retry makes the same family, and every spouse and child link resolves both ways.
    archive.ok.set(10);
    let mut w = ck_characters::World {
        rules: &rules().events,
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: shipped(),
        seed,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    let made = store.generate(&mut w, &old_man()).expect("the retry");
    assert_eq!(made.archived.len(), 2);
    let child = store.get(made.id).expect("live").clone();
    for parent in [child.father, child.mother] {
        let p = record_in(&store, &archive.inner, parent);
        assert_eq!(p.children, [child.id], "{parent} names its child");
        assert_eq!(p.spouses.len(), 1);
        let spouse = record_in(&store, &archive.inner, p.spouses[0]);
        assert_eq!(spouse.spouses, [p.id], "spouses name each other");
    }
    assert_whole_in(&store, &archive.inner, &pops);
}

#[test]
fn an_archive_that_cannot_publish_a_batch_is_refused_before_the_first_of_several_writes() {
    let seed = seed_with_two_dead_parents();
    let pops = tara();
    let mut archive = fail_after(10, false, "nobatch-arch");
    let mut logs = ck_characters::LifeLog::open(path("nobatch-logs")).expect("logs");
    let mut store = CharacterStore::default();
    {
        let mut w = ck_characters::World {
            rules: &rules().events,
            personality: &rules().personality,
            genetics: &rules().genetics,
            lifecycle: shipped(),
            seed,
            populations: &pops,
            archive: &mut archive,
            logs: &mut logs,
        };
        let error = store.generate(&mut w, &old_man()).unwrap_err();
        assert!(matches!(error, EventError::Archive(_)), "{error:?}");
    }
    assert_eq!(store, CharacterStore::default());
    assert_eq!(archive.inner.ids().count(), 0);
    assert_whole_in(&store, &archive.inner, &pops);
    // A character with a single dead parent needs no batch and is published.
    let single = request(Sex::Male, date(715, 1, 1), date(718, 12, 31), "one");
    let published = (0..60).any(|seed| {
        let mut store = CharacterStore::default();
        let mut archive = fail_after(10, false, "nobatch-one");
        let mut w = ck_characters::World {
            rules: &rules().events,
            personality: &rules().personality,
            genetics: &rules().genetics,
            lifecycle: shipped(),
            seed,
            populations: &pops,
            archive: &mut archive,
            logs: &mut logs,
        };
        store
            .generate(&mut w, &single)
            .is_ok_and(|made| made.archived.len() == 1)
    });
    assert!(published);
}

#[test]
fn the_archive_publishes_a_batch_whole_or_not_at_all() {
    let mut env = Env::new("batch-whole");
    let dead = |id: u64| {
        let mut c = person(id, Sex::Male, date(700, 1, 1), locator("tara", 0), "");
        c.death = Some(date(760, 1, 1));
        c
    };
    ck_characters::ArchiveSink::append(&mut env.archive, &dead(1)).expect("one");
    // A batch with a record that is already archived is refused whole: neither of its records is readable, and the file is as it was.
    let size = std::fs::metadata(env.archive_path()).expect("file").len();
    let error =
        ck_characters::ArchiveSink::append_all(&mut env.archive, &[dead(2), dead(1)]).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(
        std::fs::metadata(env.archive_path()).expect("file").len(),
        size
    );
    assert!(!env.archive.contains(2));
    // A batch that repeats an id, or holds a live record, is refused too.
    assert!(ck_characters::ArchiveSink::append_all(&mut env.archive, &[dead(3), dead(3)]).is_err());
    let live = person(4, Sex::Male, date(700, 1, 1), locator("tara", 0), "");
    assert!(ck_characters::ArchiveSink::append_all(&mut env.archive, &[dead(5), live]).is_err());
    assert_eq!(env.archived_ids(), [1]);
    // A good batch is all readable, also after the archive is opened again.
    ck_characters::ArchiveSink::append_all(&mut env.archive, &[dead(6), dead(7), dead(8)])
        .expect("batch");
    let reopened = ck_characters::Archive::open(env.archive_path()).expect("reopen");
    assert_eq!(reopened.ids().collect::<Vec<_>>(), [1, 6, 7, 8]);
    for id in [6, 7, 8] {
        assert_eq!(reopened.get(id).expect("read").expect("held").id, id);
    }
}

/// A dead character for the archive tests.
fn dead(id: u64) -> ck_characters::Character {
    let mut c = person(id, Sex::Male, date(700, 1, 1), locator("tara", 0), "");
    c.death = Some(date(760, 1, 1));
    c
}

#[test]
fn a_torn_batch_is_never_published_and_the_next_publication_cleans_it_away() {
    use ck_characters::ArchiveSink;
    use std::io::Write;
    // The bytes of a two-record batch, as the archive writes it.
    let source = path("torn-source");
    let mut other = ck_characters::Archive::open(&source).expect("archive");
    other.append_all(&[dead(2), dead(3)]).expect("batch");
    let whole = std::fs::read(&source).expect("bytes");
    // A batch cut anywhere short of its end (inside the length, inside the header, at the header, inside a record) leaves what a refused write
    // followed by a failed truncate leaves: the published records stay readable and the torn bytes are not published.
    for cut in [2, 9, 16, 20, whole.len() - 1] {
        let target = path("torn-target");
        let mut archive = ck_characters::Archive::open(&target).expect("archive");
        archive.append(&dead(1)).expect("one");
        let published = std::fs::metadata(&target).expect("file").len();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .expect("file");
        file.write_all(&whole[..cut]).expect("torn tail");
        drop(file);
        let reopened = ck_characters::Archive::open(&target).expect("a torn tail is not an error");
        assert_eq!(reopened.ids().collect::<Vec<_>>(), [1], "cut {cut}");
        assert!(reopened.get(1).expect("read").is_some());
        // The archive that held it open when it happened publishes next, and so does one that opened it afterwards; each cuts the tail first.
        for mut next in [archive, reopened] {
            let fresh = path("torn-copy");
            std::fs::copy(&target, &fresh).expect("copy");
            let mut again = ck_characters::Archive::open(&fresh).expect("open");
            again
                .append_all(&[dead(4), dead(5)])
                .expect("a clean retry");
            assert!(std::fs::metadata(&fresh).expect("file").len() > published);
            let last = ck_characters::Archive::open(&fresh).expect("reopen");
            assert_eq!(last.ids().collect::<Vec<_>>(), [1, 4, 5], "cut {cut}");
            // The same on the handle that was there when the tail was torn.
            next.append_all(&[dead(6), dead(7)]).expect("a clean retry");
            let after = ck_characters::Archive::open(&target).expect("reopen");
            assert_eq!(after.ids().collect::<Vec<_>>(), [1, 6, 7], "cut {cut}");
            std::fs::copy(&target, path("torn-restore")).expect("copy");
            // Back to the torn state for the other handle.
            std::fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .expect("file")
                .set_len(published)
                .expect("cut");
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&target)
                .expect("file");
            file.write_all(&whole[..cut]).expect("torn tail");
        }
    }
}

#[test]
fn a_corrupt_batch_header_is_refused_not_mistaken_for_a_torn_write() {
    use ck_characters::ArchiveSink;
    let target = path("corrupt-frame");
    let mut archive = ck_characters::Archive::open(&target).expect("archive");
    archive.append_all(&[dead(1), dead(2)]).expect("batch");
    let mut bytes = std::fs::read(&target).expect("bytes");
    // The count of the frame, changed: its checksum no longer holds.
    bytes[4] ^= 1;
    std::fs::write(&target, &bytes).expect("corrupt");
    assert!(ck_characters::Archive::open(&target).is_err());
}

#[test]
fn a_stale_archive_handle_is_refused_and_never_deletes_what_another_handle_committed() {
    use ck_characters::ArchiveSink;
    let target = path("stale");
    let mut first = ck_characters::Archive::open(&target).expect("archive");
    first.append(&dead(1)).expect("one");
    // A second handle to the same file, opened after record 1: it knows only that.
    let mut second = ck_characters::Archive::open(&target).expect("second handle");
    first
        .append_all(&[dead(2), dead(3)])
        .expect("committed by the first");
    let committed = std::fs::read(&target).expect("bytes");
    // The stale handle cannot publish: what follows what it read is a whole frame, not a torn write, and is not its to remove.
    let error = second.append_all(&[dead(4), dead(5)]).unwrap_err();
    assert!(error.to_string().contains("changed since"), "{error}");
    assert!(second.append(&dead(6)).is_err());
    assert_eq!(
        std::fs::read(&target).expect("bytes"),
        committed,
        "the committed bytes are untouched"
    );
    let reopened = ck_characters::Archive::open(&target).expect("reopen");
    assert_eq!(reopened.ids().collect::<Vec<_>>(), [1, 2, 3]);
    // A handle opened afresh publishes.
    let mut fresh = reopened;
    fresh
        .append_all(&[dead(4), dead(5)])
        .expect("a current handle");
    assert_eq!(
        ck_characters::Archive::open(&target)
            .expect("reopen")
            .ids()
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
}

#[test]
fn a_truncated_legacy_length_is_refused_and_only_the_start_of_a_frame_marker_is_a_torn_write() {
    use ck_characters::ArchiveSink;
    use std::io::Write;
    let tail = |bytes: &[u8], tag: &str| {
        let target = path(tag);
        let mut archive = ck_characters::Archive::open(&target).expect("archive");
        archive.append(&dead(1)).expect("one");
        std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .expect("file")
            .write_all(bytes)
            .expect("tail");
        ck_characters::Archive::open(&target)
    };
    // The first three bytes of a second legacy record's length are a truncated record, as ever.
    assert!(tail(&[0xc1, 0x02, 0x00], "legacy-cut").is_err());
    assert!(tail(&[0x01], "one-byte").is_err());
    // The first one to three bytes of the frame marker are what a torn frame can leave.
    for torn in [&[0xf0][..], &[0xf0, 0xff][..], &[0xf0, 0xff, 0xff][..]] {
        let reopened = tail(torn, "marker-prefix").expect("a torn frame marker is not an error");
        assert_eq!(reopened.ids().collect::<Vec<_>>(), [1]);
    }
}

#[test]
fn scoped_archive_reads_follow_open_file_until_the_next_scope() {
    use ck_characters::ArchiveSink;
    let target = path("scoped-archive");
    let detached = path("scoped-archive-old");
    let replacement = path("scoped-archive-new");
    let mut old = ck_characters::Archive::open(&target).unwrap();
    old.append(&dead(1)).unwrap();
    old.append(&dead(2)).unwrap();
    old.begin_scope();
    let first = old.get(1).unwrap().unwrap();
    let mut changed = dead(1);
    changed.name = "Different".into();
    let mut next = ck_characters::Archive::open(&replacement).unwrap();
    next.append(&changed).unwrap();
    next.append(&dead(2)).unwrap();
    std::fs::rename(&target, &detached).unwrap();
    std::fs::rename(&replacement, &target).unwrap();
    assert_eq!(old.get(1).unwrap().unwrap(), first);
    assert_eq!(old.get(2).unwrap().unwrap(), dead(2));
    old.end_scope();
    let fresh = ck_characters::Archive::open(&target).unwrap();
    fresh.begin_scope();
    assert_eq!(fresh.get(1).unwrap().unwrap(), changed);
}

#[test]
fn scoped_log_reports_detached_output() {
    let target = path("scoped-log");
    let detached = path("scoped-log-old");
    let mut log = ck_characters::LifeLog::open(&target).unwrap();
    log.begin_scope();
    log.append(1, date(760, 1, 1), "first").unwrap();
    std::fs::rename(&target, &detached).unwrap();
    std::fs::write(&target, []).unwrap();
    log.append(1, date(760, 1, 2), "second").unwrap();
    assert!(log.finish_scope().is_err());
    assert!(std::fs::read(&target).unwrap().is_empty());
    assert_eq!(
        ck_characters::LifeLog::open(&detached)
            .unwrap()
            .read(1)
            .unwrap()
            .len(),
        2
    );
}

#[cfg(unix)]
#[test]
fn scoped_log_accepts_revoked_write_access_to_the_same_file() {
    use std::os::unix::fs::PermissionsExt;
    let target = path("scoped-log-mode");
    let mut log = ck_characters::LifeLog::open(&target).unwrap();
    log.begin_scope();
    log.append(1, date(760, 1, 1), "first").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o400)).unwrap();
    log.append(1, date(760, 1, 2), "second").unwrap();
    log.finish_scope().unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(log.read(1).unwrap().len(), 2);
}

#[test]
fn a_scoped_reader_survives_a_torn_tail_cut_back_and_republication() {
    use ck_characters::ArchiveSink;
    use std::io::Write;

    let source = path("scoped-torn-source");
    let mut source_archive = ck_characters::Archive::open(&source).unwrap();
    source_archive.append_all(&[dead(2), dead(3)]).unwrap();
    let frame = std::fs::read(&source).unwrap();

    let target = path("scoped-torn-target");
    let mut archive = ck_characters::Archive::open(&target).unwrap();
    let original = dead(1);
    let added = [dead(4), dead(5)];
    archive.append(&original).unwrap();
    archive.begin_scope();
    assert_eq!(archive.get(1).unwrap(), Some(original.clone()));
    let published_len = std::fs::metadata(&target).unwrap().len();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&target)
        .unwrap()
        .write_all(&frame[..frame.len() - 1])
        .unwrap();
    assert!(std::fs::metadata(&target).unwrap().len() > published_len);

    archive.append_all(&added).unwrap();
    let fresh = ck_characters::Archive::open(&target).unwrap();
    for record in std::iter::once(&original).chain(added.iter()) {
        assert_eq!(archive.get(record.id).unwrap().as_ref(), Some(record));
        assert_eq!(fresh.get(record.id).unwrap().as_ref(), Some(record));
    }
    assert_eq!(fresh.ids().collect::<Vec<_>>(), [1, 4, 5]);
}
