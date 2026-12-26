//! The persistent list of manually placed low-pressure systems and passing highs.

use ck_sim::{Canonical, CanonicalError, Reader};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Low {
    pub(crate) number: u64,
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) radius: i64,
    pub(crate) depth: i64,
    pub(crate) strongest: i64,
}

impl Canonical for Low {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.x.encode(out)?;
        self.y.encode(out)?;
        self.radius.encode(out)?;
        self.depth.encode(out)?;
        self.strongest.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            number: u64::decode(input)?,
            x: i64::decode(input)?,
            y: i64::decode(input)?,
            radius: i64::decode(input)?,
            depth: i64::decode(input)?,
            strongest: i64::decode(input)?,
        })
    }
}

/// A passing high. Its number comes from the same run as the lows'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct High {
    pub(crate) number: u64,
    pub(crate) x: i64,
    pub(crate) y: i64,
    pub(crate) radius: i64,
    /// Pascals by which it raises the pressure at its centre.
    pub(crate) height: i64,
    /// Thousandths of a degree.
    pub(crate) air: i64,
    /// The greatest height it has had.
    pub(crate) greatest: i64,
    /// Pascals that lows have worn from it in all its life.
    pub(crate) worn: i64,
    /// Pascals that the surface has given it in all its life, negative when it has taken more.
    pub(crate) fed: i64,
}

impl Canonical for High {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.x.encode(out)?;
        self.y.encode(out)?;
        self.radius.encode(out)?;
        self.height.encode(out)?;
        self.air.encode(out)?;
        self.greatest.encode(out)?;
        self.worn.encode(out)?;
        self.fed.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            number: u64::decode(input)?,
            x: i64::decode(input)?,
            y: i64::decode(input)?,
            radius: i64::decode(input)?,
            height: i64::decode(input)?,
            air: i64::decode(input)?,
            greatest: i64::decode(input)?,
            worn: i64::decode(input)?,
            fed: i64::decode(input)?,
        })
    }
}

/// The lows and the passing highs, each in order of number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lows {
    pub(crate) next: u64,
    pub(crate) entries: Vec<Low>,
    pub(crate) highs: Vec<High>,
}

impl Lows {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.highs.is_empty()
    }
}

impl Default for Lows {
    fn default() -> Self {
        Self {
            next: 1,
            entries: Vec::new(),
            highs: Vec::new(),
        }
    }
}

#[cfg(test)]
impl Lows {
    pub(super) fn from_entries(next: u64, mut entries: Vec<Low>) -> Self {
        entries.sort_by_key(|low| low.number);
        Self {
            next,
            entries,
            highs: Vec::new(),
        }
    }
}

impl Canonical for Lows {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.next.encode(out)?;
        self.entries.encode(out)?;
        self.highs.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            next: u64::decode(input)?,
            entries: Vec::decode(input)?,
            highs: Vec::decode(input)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_round_trips_with_next_number_and_all_fields() {
        let list = Lows {
            next: 8,
            entries: vec![Low {
                number: 4,
                x: 21_361_500,
                y: 15_777_500,
                radius: 500_000,
                depth: 3_000,
                strongest: 4_489,
            }],
            highs: vec![High {
                number: 5,
                x: 21_228_500,
                y: 15_559_500,
                radius: 800_000,
                height: 2_000,
                air: -5_000,
                greatest: 2_100,
                worn: 7,
                fed: -40,
            }],
        };
        let bytes = list.to_bytes().unwrap();
        assert_eq!(Lows::from_bytes(&bytes).unwrap(), list);
        assert_eq!(Lows::default().next, 1);
        assert!(Lows::default().is_empty());
    }
}

/// The systems that ended in an hour, each kind in the order in which they ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Endings {
    pub(crate) lows: Vec<Ending>,
    pub(crate) highs: Vec<HighEnding>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ending {
    pub(crate) number: u64,
    pub(crate) kind: EndKind,
    /// Wide, since an hour's travel can end any distance outside the rows.
    pub(crate) cell: (i128, i128),
    pub(crate) strongest: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EndKind {
    Merged(u64),
    Left,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HighEnding {
    pub(crate) number: u64,
    pub(crate) kind: HighEnd,
    pub(crate) cell: (i128, i128),
    /// The greatest height it had, the hour in which it ended included.
    pub(crate) greatest: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HighEnd {
    /// It joined the high with this number.
    Merged(u64),
    /// The surface took it below the least height.
    Faded,
    /// Lows took it below the least height.
    Worn,
    /// Its centre left the backdrop's rows.
    Left,
    /// It came inside the equatorial belt.
    Belt,
    /// It joined a standing high of the backdrop.
    Joined,
}
