//! The shipped save loader rejects malformed outside-ore plans before play begins.

use std::fs;

use crate::{
    config::GameConfig,
    game::setup::{Request, prepare},
};

#[test]
fn a_short_saved_ore_plan_is_refused_by_the_game_loader() {
    let (dir, prepared, _) = super::start_768::shipped(42);
    let rules = ck_economy::Rules::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let target = farm
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    let mut save = prepared.simulation.save(prepared.identity.meta(42));
    let place = save
        .state
        .economy
        .places
        .iter_mut()
        .find(|place| {
            place
                .buildings
                .iter()
                .any(|building| building.kind == "farm")
        })
        .unwrap();
    let place_id = place.id.clone();
    let building = place
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    building.planned_move = Some(ck_economy::PlannedMove {
        records_version: building.records_version,
        sources: Vec::new(),
        target: u32::try_from(target).unwrap(),
        grounds: vec![None],
        ore_claims: vec![ck_economy::ore_claims::SavedOreClaim {
            local_pm: 0,
            cells: Vec::new(),
        }],
        feeders: Vec::new(),
        downsize: None,
    });
    let mut archive = fs::File::open(prepared.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(prepared.storage.path.join("LOGS")).unwrap();
    let mut bytes = Vec::new();
    save.write_with_sections(
        &mut bytes,
        &mut [
            (*b"ARCH", archive.metadata().unwrap().len(), &mut archive),
            (*b"LOGS", logs.metadata().unwrap().len(), &mut logs),
        ],
    )
    .unwrap();
    let path = dir.0.join("invalid-ore.cksave");
    fs::write(&path, bytes).unwrap();
    let config = GameConfig {
        scenario: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let result = prepare(
        &Request {
            game: &config,
            vms: &[],
            load: Some(&path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    );
    let Err(error) = result else {
        panic!("short ore plan was accepted");
    };
    assert!(
        error.contains(&place_id) && error.contains("farm") && error.contains("short"),
        "{error}"
    );
}
