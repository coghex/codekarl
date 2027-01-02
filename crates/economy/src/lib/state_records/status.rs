//! The standing of a home as it was last measured, as it is saved.

use crate::fractions::Fraction;
use ck_sim::{Canonical, CanonicalError, Reader};

/// One saved component of the monthly status sample, with exact quantities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleComponent {
    /// Component kind.
    pub kind: String,
    /// Weight in the profile, in per-mille.
    pub share: u16,
    /// Holdings measured at the start of the month.
    pub held: Fraction,
    /// Amount that fills this component at that time.
    pub full: Fraction,
    /// Exact fraction of the component filled.
    pub fill: Fraction,
    /// Full amount for one person, absent for luxuries.
    pub per_person: Option<Fraction>,
}

/// Monthly status sample and herd targets; `None` means the pop is not tracked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Status in per-mille, floored once.
    pub status_pm: u16,
    /// Wanted status at the sample.
    pub wanted_pm: u16,
    /// Culture from which the sample was resolved.
    pub culture: String,
    /// The sampled parts in profile order.
    pub components: Vec<SampleComponent>,
    /// Saved exact cattle and horse targets, if the gap made them eligible.
    pub targets: [Option<Fraction>; 2],
}

pub(crate) fn encode_fraction(value: &Fraction, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    value.numerator.to_le_bytes().encode(out)?;
    value.denominator.to_le_bytes().encode(out)
}

pub(crate) fn decode_fraction(input: &mut Reader<'_>) -> Result<Fraction, CanonicalError> {
    let numerator = crate::bigint::Big::from_le_bytes(&Vec::<u8>::decode(input)?);
    let denominator = crate::bigint::Big::from_le_bytes(&Vec::<u8>::decode(input)?);
    if denominator == crate::bigint::Big::default() {
        return Err(CanonicalError::BadTag {
            ty: "status fraction",
            tag: 0,
        });
    }
    Ok(Fraction::new(numerator, denominator))
}

impl Canonical for SampleComponent {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.kind.encode(out)?;
        self.share.encode(out)?;
        encode_fraction(&self.held, out)?;
        encode_fraction(&self.full, out)?;
        encode_fraction(&self.fill, out)?;
        self.per_person.is_some().encode(out)?;
        if let Some(amount) = &self.per_person {
            encode_fraction(amount, out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            kind: String::decode(input)?,
            share: u16::decode(input)?,
            held: decode_fraction(input)?,
            full: decode_fraction(input)?,
            fill: decode_fraction(input)?,
            per_person: if bool::decode(input)? {
                Some(decode_fraction(input)?)
            } else {
                None
            },
        })
    }
}

impl Canonical for Snapshot {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.status_pm.encode(out)?;
        self.wanted_pm.encode(out)?;
        self.culture.encode(out)?;
        self.components.encode(out)?;
        for target in &self.targets {
            target.is_some().encode(out)?;
            if let Some(target) = target {
                encode_fraction(target, out)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let status_pm = u16::decode(input)?;
        let wanted_pm = u16::decode(input)?;
        let culture = String::decode(input)?;
        let components = Vec::<SampleComponent>::decode(input)?;
        let mut targets = [None, None];
        for target in &mut targets {
            if bool::decode(input)? {
                *target = Some(decode_fraction(input)?);
            }
        }
        Ok(Self {
            status_pm,
            wanted_pm,
            culture,
            components,
            targets,
        })
    }
}
