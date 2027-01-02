//! The security of pops and places as it is saved (CK-471). How it is sampled is tested in `ck-economy-contracts`.

use super::*;
use crate::security::{Modifier, ModifierSource, PlaceRecord, Snapshot};

#[test]
fn security_records_read_back_as_written_and_a_contradiction_is_refused() {
    let sources = [
        ModifierSource::Protection {
            contract: 7,
            kind: "base_clientship".to_owned(),
            protector: 42,
        },
        ModifierSource::ProtectorStrength {
            contract: 7,
            protector: 42,
            status_pm: 650,
        },
        ModifierSource::HomeStrength,
        ModifierSource::Retinue,
        ModifierSource::Violence,
    ];
    let amounts = [150, 30, 50, 100, -40];
    let modifiers = sources.into_iter().zip(amounts);
    let modifiers = modifiers.map(|(source, amount_pm)| Modifier { source, amount_pm });
    let mut sample = Snapshot::from_modifiers(600, modifiers.collect());
    assert_eq!(sample.security_pm, 790);
    let bytes = sample.to_bytes().unwrap();
    assert_eq!(Snapshot::from_bytes(&bytes).unwrap(), sample);
    sample.security_pm = 791;
    assert!(Snapshot::from_bytes(&sample.to_bytes().unwrap()).is_err());

    let mut place = PlaceRecord::for_month(768, 10);
    assert!(place.violence.record_homicide());
    place.violence.prepare_month(768, 11);
    assert!(place.violence.record_homicide() && place.violence.record_homicide());
    place.snapshot_people = Some(499);
    let read = PlaceRecord::from_bytes(&place.to_bytes().unwrap()).unwrap();
    assert_eq!(read, place);
    assert_eq!((read.violence.current, read.violence.completed[11]), (2, 1));
}
