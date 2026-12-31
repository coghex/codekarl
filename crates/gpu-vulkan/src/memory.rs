//! Pooled device memory for the texture store's images (design §7.2, the Vulkan proposal), as pure bookkeeping.
//!
//! The pool never touches Vulkan: it asks a [`MemorySource`] for whole blocks and dedicated allocations, so
//! the tests drive it with fake handles. The store gives it a source that allocates through the context, which
//! is also where the allocation count is kept.
//!
//! - **Segregated classes.** Only optimal-tiling, sampled images come from this pool. Linear resources (the
//!   staging buffers) never share a block with them, so `bufferImageGranularity` never applies inside a
//!   block.
//! - **Blocks.** One list per memory type index; each block is [`BLOCK_SIZE`] bytes and is suballocated
//!   first-fit over an offset-ordered free list, at the queried alignment. Adjacent free ranges coalesce on
//!   release, and a block whose last range is released is freed.
//! - **Dedicated allocations.** An image that requires a dedicated allocation, or that is larger than half a
//!   block, or that prefers one and is at least [`PREFER_DEDICATED_MIN`], has an allocation of its own, of the
//!   queried size.
//! - **`texture_bytes` is a hard ceiling.** A block or a dedicated allocation is reserved at its queried size
//!   *before* the source is asked for memory, and a request that cannot fit is refused without asking.
//! - **No reuse while live.** A range returns to the free list only through [`ImagePool::release`], which the
//!   store calls when the image is destroyed. Nothing here ever hands out a range that is still held.

use std::collections::HashMap;
use std::fmt;

/// The size of one pooled block: 64 MiB (a constant, not a setting).
pub(crate) const BLOCK_SIZE: u64 = 64 * 1024 * 1024;

/// The smallest image whose *preferred* dedicated allocation is honoured: a sixteenth of a block (4 MiB).
///
/// `prefersDedicatedAllocation` is a hint. A driver may set it on every image, including 16 x 16 ones (`MoltenVK`
/// does), and honouring it for those would make one `vkAllocateMemory` per image, which defeats the pool and
/// the allocation-count limit it exists to respect. An image that *requires* a dedicated allocation always gets
/// one, and so does an image larger than half a block.
pub(crate) const PREFER_DEDICATED_MIN: u64 = BLOCK_SIZE / 16;

/// Rounds `value` up to a multiple of `alignment` (`alignment` is not zero); `None` on overflow.
pub(crate) fn align_up(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment.checked_sub(1)?)
        .map(|sum| sum / alignment * alignment)
}

/// Whether an image wants its own allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dedication {
    /// The driver has no preference.
    No,
    /// `prefersDedicatedAllocation`.
    Preferred,
    /// `requiresDedicatedAllocation`.
    Required,
}

/// What one image needs, as `vkGetImageMemoryRequirements2` reported it, with the memory type already chosen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Request {
    pub(crate) size: u64,
    pub(crate) alignment: u64,
    pub(crate) memory_type: u32,
    pub(crate) dedication: Dedication,
    /// The image's raw handle, named in the dedicated allocation when it is one the driver asked for.
    pub(crate) image: u64,
}

/// Why a source could not allocate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SourceError {
    /// The allocation count is at its limit.
    Count { in_use: u32, limit: u32 },
    /// The device refused (or the test injected a refusal).
    Device(String),
}

/// Where whole allocations come from.
pub(crate) trait MemorySource {
    /// A handle to one allocation.
    type Handle: Copy + Eq + fmt::Debug;

    /// Allocates `size` bytes of `memory_type`; `dedicated` names the image that gets the whole allocation.
    fn allocate(
        &mut self,
        size: u64,
        memory_type: u32,
        dedicated: Option<u64>,
    ) -> Result<Self::Handle, SourceError>;

    /// Frees an allocation this source made.
    fn free(&mut self, handle: Self::Handle);
}

/// Why the pool refused a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AllocError {
    /// The allocation would take the reserved bytes over `texture_bytes`.
    Budget {
        needed: u64,
        reserved: u64,
        limit: u64,
    },
    /// The source refused.
    Source(SourceError),
}

/// A held range of an allocation. Handed back to [`ImagePool::release`] exactly once.
#[derive(Debug)]
pub(crate) struct Placement<H> {
    pub(crate) memory: H,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    block: usize,
}

struct Block<H> {
    memory: H,
    size: u64,
    memory_type: u32,
    dedicated: bool,
    /// Free ranges `(offset, size)`, ordered by offset, never adjacent.
    free: Vec<(u64, u64)>,
    /// Bytes held by placements.
    used: u64,
}

/// The image memory of one store.
pub(crate) struct ImagePool<H> {
    limit: u64,
    reserved: u64,
    peak: u64,
    blocks: Vec<Option<Block<H>>>,
    vacant: Vec<usize>,
    /// The suballocated blocks of each memory type, in creation order.
    by_type: HashMap<u32, Vec<usize>>,
}

impl<H: Copy + Eq + fmt::Debug> ImagePool<H> {
    /// A pool that reserves at most `limit` bytes (`texture_bytes`).
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            limit,
            reserved: 0,
            peak: 0,
            blocks: Vec::new(),
            vacant: Vec::new(),
            by_type: HashMap::new(),
        }
    }

    /// The bytes reserved now: every live block and dedicated allocation, at its queried size.
    #[cfg(test)]
    pub(crate) fn reserved(&self) -> u64 {
        self.reserved
    }

    /// The most bytes ever reserved at once.
    pub(crate) fn peak(&self) -> u64 {
        self.peak
    }

    /// How many allocations (blocks and dedicated ones) are live.
    #[cfg(test)]
    pub(crate) fn allocations(&self) -> usize {
        self.blocks.iter().flatten().count()
    }

    /// Places an image.
    ///
    /// # Errors
    ///
    /// [`AllocError::Budget`] when a new block or dedicated allocation would pass the ceiling (the source is
    /// not asked), [`AllocError::Source`] when the source refuses (nothing is reserved then).
    pub(crate) fn allocate<S: MemorySource<Handle = H>>(
        &mut self,
        source: &mut S,
        request: &Request,
    ) -> Result<Placement<H>, AllocError> {
        let size = request.size.max(1);
        let alignment = request.alignment.max(1);
        let honoured = match request.dedication {
            Dedication::Required => true,
            Dedication::Preferred => size >= PREFER_DEDICATED_MIN,
            Dedication::No => false,
        };
        if honoured || size > BLOCK_SIZE / 2 {
            return self.allocate_dedicated(source, request, size);
        }
        if let Some(placement) = self.suballocate(request.memory_type, size, alignment) {
            return Ok(placement);
        }
        self.reserve(BLOCK_SIZE)?;
        let memory = match source.allocate(BLOCK_SIZE, request.memory_type, None) {
            Ok(memory) => memory,
            Err(error) => {
                self.reserved -= BLOCK_SIZE;
                return Err(AllocError::Source(error));
            }
        };
        let id = self.insert(Block {
            memory,
            size: BLOCK_SIZE,
            memory_type: request.memory_type,
            dedicated: false,
            free: vec![(0, BLOCK_SIZE)],
            used: 0,
        });
        self.by_type
            .entry(request.memory_type)
            .or_default()
            .push(id);
        // A fresh block starts at offset zero, which every alignment divides, and the request is at most half
        // of it: the first fit cannot fail.
        self.carve(id, size, alignment).ok_or_else(|| {
            AllocError::Source(SourceError::Device(
                "a fresh block could not hold the request".to_owned(),
            ))
        })
    }

    fn allocate_dedicated<S: MemorySource<Handle = H>>(
        &mut self,
        source: &mut S,
        request: &Request,
        size: u64,
    ) -> Result<Placement<H>, AllocError> {
        self.reserve(size)?;
        // The image is named only when the driver asked for a dedicated allocation and it is honoured; an image
        // that is merely too big for a block gets a plain allocation of its own.
        let image = match request.dedication {
            Dedication::Required => Some(request.image),
            Dedication::Preferred if size >= PREFER_DEDICATED_MIN => Some(request.image),
            _ => None,
        };
        let memory = match source.allocate(size, request.memory_type, image) {
            Ok(memory) => memory,
            Err(error) => {
                self.reserved -= size;
                return Err(AllocError::Source(error));
            }
        };
        let id = self.insert(Block {
            memory,
            size,
            memory_type: request.memory_type,
            dedicated: true,
            free: Vec::new(),
            used: size,
        });
        Ok(Placement {
            memory,
            offset: 0,
            size,
            block: id,
        })
    }

    /// Reserves `bytes` against the ceiling.
    fn reserve(&mut self, bytes: u64) -> Result<(), AllocError> {
        let total = self.reserved.checked_add(bytes);
        match total {
            Some(total) if total <= self.limit => {
                self.reserved = total;
                self.peak = self.peak.max(total);
                Ok(())
            }
            _ => Err(AllocError::Budget {
                needed: bytes,
                reserved: self.reserved,
                limit: self.limit,
            }),
        }
    }

    fn insert(&mut self, block: Block<H>) -> usize {
        if let Some(id) = self.vacant.pop() {
            self.blocks[id] = Some(block);
            id
        } else {
            self.blocks.push(Some(block));
            self.blocks.len() - 1
        }
    }

    /// First fit over the blocks of `memory_type`, in creation order.
    fn suballocate(&mut self, memory_type: u32, size: u64, alignment: u64) -> Option<Placement<H>> {
        let ids = self.by_type.get(&memory_type)?.clone();
        ids.into_iter()
            .find_map(|id| self.carve(id, size, alignment))
    }

    /// Takes `size` bytes at `alignment` from the first free range of block `id` that holds them.
    fn carve(&mut self, id: usize, size: u64, alignment: u64) -> Option<Placement<H>> {
        let block = self.blocks.get_mut(id)?.as_mut()?;
        let (index, start) =
            block
                .free
                .iter()
                .enumerate()
                .find_map(|(index, &(offset, length))| {
                    let start = align_up(offset, alignment)?;
                    let end = start.checked_add(size)?;
                    (end <= offset + length).then_some((index, start))
                })?;
        let (offset, length) = block.free[index];
        let end = start + size;
        let tail = (offset + length) - end;
        // The range leaves the list, and what the alignment and the size leave on either side stays in it.
        let mut leftovers = Vec::with_capacity(2);
        if start > offset {
            leftovers.push((offset, start - offset));
        }
        if tail > 0 {
            leftovers.push((end, tail));
        }
        block.free.splice(index..=index, leftovers);
        block.used += size;
        Some(Placement {
            memory: block.memory,
            offset: start,
            size,
            block: id,
        })
    }

    /// Returns a placement's range. A block that holds nothing any more is freed.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "taking the placement by value is what makes a range return exactly once"
    )]
    pub(crate) fn release<S: MemorySource<Handle = H>>(
        &mut self,
        source: &mut S,
        placement: Placement<H>,
    ) {
        let Placement {
            memory,
            offset,
            size,
            block: id,
        } = placement;
        let Some(block) = self.blocks.get_mut(id).and_then(Option::as_mut) else {
            debug_assert!(false, "a placement of a block that does not exist");
            return;
        };
        debug_assert_eq!(block.memory, memory);
        block.used = block.used.saturating_sub(size);
        if !block.dedicated {
            let at = block.free.partition_point(|&(start, _)| start < offset);
            debug_assert!(
                block
                    .free
                    .get(at)
                    .is_none_or(|&(start, _)| start >= offset + size),
                "a released range overlaps a free one"
            );
            block.free.insert(at, (offset, size));
            // Merge with the next range, then with the previous one.
            if at + 1 < block.free.len() {
                let (offset, length) = block.free[at];
                let (next_offset, next_length) = block.free[at + 1];
                if offset + length == next_offset {
                    block.free[at] = (offset, length + next_length);
                    block.free.remove(at + 1);
                }
            }
            if at > 0 {
                let (previous_offset, previous_length) = block.free[at - 1];
                let (offset, length) = block.free[at];
                if previous_offset + previous_length == offset {
                    block.free[at - 1] = (previous_offset, previous_length + length);
                    block.free.remove(at);
                }
            }
        }
        if block.used > 0 {
            return;
        }
        let (memory, bytes, memory_type, dedicated) =
            (block.memory, block.size, block.memory_type, block.dedicated);
        self.blocks[id] = None;
        self.vacant.push(id);
        if !dedicated && let Some(ids) = self.by_type.get_mut(&memory_type) {
            ids.retain(|held| *held != id);
            if ids.is_empty() {
                self.by_type.remove(&memory_type);
            }
        }
        self.reserved = self.reserved.saturating_sub(bytes);
        source.free(memory);
    }
}

#[cfg(test)]
mod tests;
