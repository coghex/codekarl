//! Unit tests for Vulkan image-memory pool suballocation, alignment, dedication, and caps.

use std::collections::HashSet;

use super::{
    AllocError, BLOCK_SIZE, Dedication, ImagePool, MemorySource, Placement, Request, SourceError,
    align_up,
};

const MIB: u64 = 1024 * 1024;

/// Fake memory: counts allocations against a limit and remembers what is live.
struct Fake {
    next: u64,
    live: HashSet<u64>,
    limit: u32,
    asked: Vec<(u64, u32, Option<u64>)>,
    fail: bool,
}

impl Fake {
    fn new(limit: u32) -> Self {
        Self {
            next: 1,
            live: HashSet::new(),
            limit,
            asked: Vec::new(),
            fail: false,
        }
    }
}

impl MemorySource for Fake {
    type Handle = u64;

    fn allocate(
        &mut self,
        size: u64,
        memory_type: u32,
        dedicated: Option<u64>,
    ) -> Result<u64, SourceError> {
        self.asked.push((size, memory_type, dedicated));
        if self.fail {
            return Err(SourceError::Device("refused".to_owned()));
        }
        let in_use = u32::try_from(self.live.len()).expect("a small count");
        if in_use >= self.limit {
            return Err(SourceError::Count {
                in_use,
                limit: self.limit,
            });
        }
        let handle = self.next;
        self.next += 1;
        self.live.insert(handle);
        Ok(handle)
    }

    fn free(&mut self, handle: u64) {
        assert!(self.live.remove(&handle), "freed twice or unknown");
    }
}

fn request(size: u64, alignment: u64) -> Request {
    Request {
        size,
        alignment,
        memory_type: 0,
        dedication: Dedication::No,
        image: 7,
    }
}

/// Whether any two placements of one memory overlap.
fn overlap(placements: &[&Placement<u64>]) -> bool {
    placements.iter().enumerate().any(|(index, a)| {
        placements[index + 1..].iter().any(|b| {
            a.memory == b.memory && a.offset < b.offset + b.size && b.offset < a.offset + a.size
        })
    })
}

#[test]
fn a_range_is_aligned_and_the_first_fit_takes_the_lowest_one() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(256 * MIB);
    let first = pool
        .allocate(&mut source, &request(1000, 256))
        .expect("fits");
    let second = pool
        .allocate(&mut source, &request(100, 4096))
        .expect("fits");
    assert_eq!(first.offset, 0);
    assert_eq!(second.offset, 4096, "aligned past the first range");
    let third = pool.allocate(&mut source, &request(64, 1)).expect("fits");
    assert_eq!(
        third.offset, 1000,
        "the hole before the aligned range is first fit"
    );
    assert!(!overlap(&[&first, &second, &third]));
    assert_eq!(pool.allocations(), 1);
    assert_eq!(pool.reserved(), BLOCK_SIZE);
}

#[test]
fn released_neighbours_coalesce_and_the_empty_block_is_freed() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(256 * MIB);
    let a = pool.allocate(&mut source, &request(4096, 256)).expect("a");
    let b = pool.allocate(&mut source, &request(4096, 256)).expect("b");
    let c = pool.allocate(&mut source, &request(4096, 256)).expect("c");
    pool.release(&mut source, b);
    pool.release(&mut source, a);
    // a and b merged into one 8 KiB range that a larger request now takes whole.
    let d = pool.allocate(&mut source, &request(8192, 256)).expect("d");
    assert_eq!(d.offset, 0);
    assert!(!overlap(&[&c, &d]));
    pool.release(&mut source, c);
    assert_eq!(pool.allocations(), 1, "d still holds the block");
    pool.release(&mut source, d);
    assert_eq!(pool.allocations(), 0);
    assert_eq!(pool.reserved(), 0);
    assert!(
        source.live.is_empty(),
        "the empty block went back to the source"
    );
}

#[test]
fn a_full_block_makes_a_second_one_and_each_memory_type_has_its_own_list() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(512 * MIB);
    let half = BLOCK_SIZE / 2;
    let a = pool.allocate(&mut source, &request(half, 1)).expect("a");
    let b = pool.allocate(&mut source, &request(half, 1)).expect("b");
    assert_eq!(a.memory, b.memory, "two halves fill one block");
    let c = pool.allocate(&mut source, &request(1, 1)).expect("c");
    assert_ne!(c.memory, a.memory, "the first block is full");
    let mut other = request(1, 1);
    other.memory_type = 3;
    let d = pool.allocate(&mut source, &other).expect("d");
    assert_ne!(d.memory, c.memory, "another type, another list");
    assert_eq!(pool.allocations(), 3);
    assert_eq!(source.asked.len(), 3);
    assert!(
        source
            .asked
            .iter()
            .all(|(size, _, image)| *size == BLOCK_SIZE && image.is_none())
    );
}

#[test]
fn a_reservation_past_the_ceiling_is_refused_before_the_source_is_asked() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(64 * MIB);
    let first = pool
        .allocate(&mut source, &request(MIB, 1))
        .expect("one block fits");
    let mut other = request(1, 1);
    other.memory_type = 1;
    let refused = pool
        .allocate(&mut source, &other)
        .expect_err("a second block does not");
    assert_eq!(
        refused,
        AllocError::Budget {
            needed: BLOCK_SIZE,
            reserved: BLOCK_SIZE,
            limit: 64 * MIB
        }
    );
    assert_eq!(source.asked.len(), 1, "the source was not asked");
    assert_eq!(pool.reserved(), BLOCK_SIZE);
    // The held block still serves what fits in it.
    let second = pool
        .allocate(&mut source, &request(MIB, 1))
        .expect("room in the block");
    assert!(!overlap(&[&first, &second]));
}

#[test]
fn dedicated_allocations_are_reserved_at_their_queried_size() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(512 * MIB);
    let mut required = request(10 * MIB, 1);
    required.dedication = Dedication::Required;
    let mut preferred = request(8 * MIB, 1);
    preferred.dedication = Dedication::Preferred;
    let big = request(BLOCK_SIZE / 2 + 1, 1);
    let a = pool.allocate(&mut source, &required).expect("required");
    let b = pool.allocate(&mut source, &preferred).expect("preferred");
    let c = pool.allocate(&mut source, &big).expect("over half a block");
    assert_eq!(pool.reserved(), 10 * MIB + 8 * MIB + BLOCK_SIZE / 2 + 1);
    assert_eq!(
        source.asked,
        vec![
            (10 * MIB, 0, Some(7)),
            (8 * MIB, 0, Some(7)),
            (BLOCK_SIZE / 2 + 1, 0, None)
        ],
        "the image is named when the driver asked for a dedicated allocation, not for a big one"
    );
    for placement in [&a, &b, &c] {
        assert_eq!(placement.offset, 0);
    }
    pool.release(&mut source, a);
    pool.release(&mut source, b);
    pool.release(&mut source, c);
    assert_eq!(pool.reserved(), 0);
    assert!(source.live.is_empty());
}

#[test]
fn a_preferred_dedication_below_the_minimum_is_pooled_like_any_other_image() {
    // A driver that sets the hint on every image (MoltenVK) must not get one allocation per image.
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(512 * MIB);
    let mut hinted = request(1024, 4);
    hinted.dedication = Dedication::Preferred;
    let placements: Vec<_> = (0..50)
        .map(|_| pool.allocate(&mut source, &hinted).expect("room"))
        .collect();
    assert_eq!(
        source.asked.len(),
        1,
        "one block served fifty hinted images"
    );
    assert_eq!(pool.allocations(), 1);
    let refs: Vec<&Placement<u64>> = placements.iter().collect();
    assert!(!overlap(&refs));
    // The hint at the minimum is honoured, and the image is named.
    let mut large = request(super::PREFER_DEDICATED_MIN, 4);
    large.dedication = Dedication::Preferred;
    let own = pool.allocate(&mut source, &large).expect("own allocation");
    assert_eq!(source.asked[1], (super::PREFER_DEDICATED_MIN, 0, Some(7)));
    pool.release(&mut source, own);
    for placement in placements {
        pool.release(&mut source, placement);
    }
    assert!(source.live.is_empty());
}

#[test]
fn a_dedicated_allocation_that_does_not_fit_the_ceiling_is_refused() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(64 * MIB);
    let mut required = request(48 * MIB, 1);
    required.dedication = Dedication::Required;
    let held = pool.allocate(&mut source, &required).expect("fits");
    let mut second = request(32 * MIB, 1);
    second.dedication = Dedication::Required;
    assert!(matches!(
        pool.allocate(&mut source, &second),
        Err(AllocError::Budget { needed, reserved, limit })
            if needed == 32 * MIB && reserved == 48 * MIB && limit == 64 * MIB
    ));
    pool.release(&mut source, held);
    pool.allocate(&mut source, &second)
        .expect("fits after the release");
}

#[test]
fn the_count_limit_refuses_and_reserves_nothing() {
    let mut source = Fake::new(1);
    let mut pool = ImagePool::<u64>::new(512 * MIB);
    let held = pool
        .allocate(&mut source, &request(1, 1))
        .expect("the one allocation");
    let mut other = request(1, 1);
    other.memory_type = 5;
    assert_eq!(
        pool.allocate(&mut source, &other)
            .expect_err("the count is at its limit"),
        AllocError::Source(SourceError::Count {
            in_use: 1,
            limit: 1
        })
    );
    assert_eq!(
        pool.reserved(),
        BLOCK_SIZE,
        "the refused block reserved nothing"
    );
    pool.release(&mut source, held);
    pool.allocate(&mut source, &other)
        .expect("a freed allocation frees the count");
}

#[test]
fn a_source_that_refuses_reserves_nothing() {
    let mut source = Fake::new(8);
    source.fail = true;
    let mut pool = ImagePool::<u64>::new(512 * MIB);
    assert!(matches!(
        pool.allocate(&mut source, &request(1, 1)),
        Err(AllocError::Source(SourceError::Device(_)))
    ));
    assert_eq!(pool.reserved(), 0);
    assert_eq!(pool.allocations(), 0);
}

#[test]
fn a_range_is_never_reused_before_its_release() {
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(256 * MIB);
    let mut live: Vec<Placement<u64>> = Vec::new();
    for round in 0..2000_u64 {
        let size = 1 + (round * 7919) % 20_000;
        let alignment = 1 << (round % 9);
        live.push(
            pool.allocate(&mut source, &request(size, alignment))
                .expect("room"),
        );
        if round % 3 == 2 {
            let released = live.remove(usize::try_from(round % 5).expect("small") % live.len());
            pool.release(&mut source, released);
        }
        let refs: Vec<&Placement<u64>> = live.iter().collect();
        assert!(
            !overlap(&refs),
            "two live placements overlap after round {round}"
        );
    }
    for placement in live {
        pool.release(&mut source, placement);
    }
    assert_eq!(pool.reserved(), 0);
    assert!(source.live.is_empty());
}

#[test]
fn negative_control_freeing_a_range_at_retirement_hands_a_live_range_out_again() {
    // A store that returned the range when the revision was retired (while a frame still read the image)
    // instead of when the image was destroyed: the next image lands on top of the live one, which the
    // overlap check names.
    let mut source = Fake::new(8);
    let mut pool = ImagePool::<u64>::new(256 * MIB);
    let live = pool
        .allocate(&mut source, &request(4096, 256))
        .expect("live");
    let keep_other = pool
        .allocate(&mut source, &request(4096, 256))
        .expect("other");
    let copy = Placement {
        memory: live.memory,
        offset: live.offset,
        size: live.size,
        block: live.block,
    };
    pool.release(&mut source, live); // the early free
    let next = pool
        .allocate(&mut source, &request(4096, 256))
        .expect("next");
    assert!(
        overlap(&[&copy, &next]),
        "the early free let a new image take the live range"
    );
    assert!(!overlap(&[&keep_other, &next]));
    // The honest sequence never overlaps: covered by the previous test.
    pool.release(&mut source, next);
    pool.release(&mut source, keep_other);
}

#[test]
fn align_up_rounds_and_reports_overflow() {
    assert_eq!(align_up(0, 4), Some(0));
    assert_eq!(align_up(1, 4), Some(4));
    assert_eq!(align_up(4, 4), Some(4));
    assert_eq!(align_up(u64::MAX, 4), None);
    assert_eq!(align_up(7, 0), None);
}
