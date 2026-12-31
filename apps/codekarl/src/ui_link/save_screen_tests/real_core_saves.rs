//! Real `Core` save/load/delete/foreign-build tests over temporary saves directories.

use super::*;

// ---- The real core over a temporary saves directory ----

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use ck_sim::{Date, Simulation};

use crate::game::core::{Core, Message, Outputs, Rebuild, SaveCall};
use crate::game::owner::{self, SimOwner};
use crate::game::saves::Identity;
use crate::game::slot::SimSlot;
use crate::game::tests::{Faults, World, apply_nothing, scheduler, start as game_start};
use crate::testing::Dir;

fn identity(build: &str) -> Identity {
    Identity {
        build: build.to_owned(),
        scenario: "test".to_owned(),
        scenario_hash: "aa".to_owned(),
        map_hash: "bb".to_owned(),
        scripts_hash: "cc".to_owned(),
        rules_hash: "dd".to_owned(),
        start: Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 0,
        },
    }
}

fn core(build: &str, saves: PathBuf, slot: &Arc<SimSlot>) -> Core<World, crate::game::GameCommand> {
    let publishing = Arc::clone(slot);
    let failing = Arc::clone(slot);
    Core::new(
        Simulation::new(
            game_start(),
            42,
            World::default(),
            scheduler(Faults::default()),
            apply_nothing,
        ),
        identity(build),
        saves,
        Rebuild {
            scheduler: Box::new(|| scheduler(Faults::default())),
            reset: Box::new(|_| {}),
            apply: apply_nothing,
        },
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(move |snapshot| publishing.publish(snapshot)),
            fail: Box::new(move |message| failing.fail(message)),
        },
    )
}

/// A real simulation core on its own thread over a temporary saves directory, answering what the rig's `game` calls send. Every message
/// passes a forwarding thread that logs it first (`log`), so a test sees exactly what the script sent.
struct RealSaves {
    _owner: SimOwner,
    dir: Dir,
    log: Arc<Mutex<Vec<String>>>,
}

impl RealSaves {
    fn attach(rig: &mut Rig) -> Self {
        let dir = Dir::new();
        let saves = dir.0.join("saves");
        let (sender, receiver) = owner::channel();
        let slot = Arc::clone(&rig.simulation_slot);
        let thread_slot = Arc::clone(&slot);
        let thread_saves = saves.clone();
        let owner = SimOwner::spawn(sender.clone(), receiver, slot, move || {
            core("this-build", thread_saves, &thread_slot)
        })
        .expect("the simulation thread starts");
        let log = Arc::new(Mutex::new(Vec::new()));
        let incoming = std::mem::replace(&mut rig.control_receiver, mpsc::channel().1);
        let forwarding = Arc::clone(&log);
        std::thread::spawn(move || {
            for message in incoming {
                let line = match &message {
                    Message::Control(control) => format!("control {control:?}"),
                    Message::MarkUnsaved => "mark_unsaved".to_owned(),
                    Message::SetLogChoices(choices) => format!("set_log_choices {choices:?}"),
                    Message::SetMapLayer(layer, shown) => {
                        format!("set_map_layer {layer:?} {shown}")
                    }
                    Message::Save(call, _) => format!("save {call:?}"),
                    Message::GuardedLoad { filename, .. } => format!("guarded {filename}"),
                    Message::Stop => "stop".to_owned(),
                    Message::Cancel => "cancel".to_owned(),
                };
                forwarding
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(line);
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        Self {
            _owner: owner,
            dir,
            log,
        }
    }

    fn saves(&self) -> PathBuf {
        self.dir.0.join("saves")
    }

    /// The messages sent so far, without the menu's own pause.
    fn sent(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|line| !line.starts_with("control "))
            .cloned()
            .collect()
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.saves())
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

/// Writes a save of another build into `saves`, as an older game would have left it.
fn write_foreign_save(saves: &Path, name: &str) {
    let slot = SimSlot::new(Arc::new(|| {}));
    let mut other = core("another-build", saves.to_path_buf(), &slot);
    let (reply, answer) = mpsc::channel();
    other.dispatch(
        Message::Save(SaveCall::New(name.to_owned()), reply),
        Duration::ZERO,
    );
    assert!(
        answer.recv().is_ok(),
        "the other build's core answered the save"
    );
}

/// The Lua that notes each answer to a guarded load as it is delivered (`result FILE OK REASON`), so that Rust can wait for it.
const NOTE_RESULTS: &str = r#"
local real_on_save_result = game.on_save_result
game.on_save_result = function(fn)
  if fn == nil then return real_on_save_result(nil) end
  return real_on_save_result(function(filename, result)
    note("result " .. filename .. " " .. tostring(result.ok) .. " " .. tostring(result.reason))
    fn(filename, result)
  end)
end
"#;

/// A rig over a real core: the stand-in game calls of `SAVES` are not installed; `game.scenario` alone is stood in for.
fn real_rig(extra: &str, steps: &[&str]) -> (Rig, RealSaves) {
    let body = format!(
        r#"
save_lib = require("lib.save_screen")
game.scenario = function() return "ireland_768" end
{SCREEN_MARKS}
{NOTE_RESULTS}
{extra}
"#
    );
    let mut rig = menu_rig(&body, steps);
    let real = RealSaves::attach(&mut rig);
    (rig, real)
}

/// Frames until the script has noted `needle`, at most a few thousand: the core answers on its own thread.
fn wait_for_note(rig: &mut Rig, needle: &str) {
    for _ in 0..5000 {
        if super::super::listbar_tests::notes(rig)
            .iter()
            .any(|line| line.starts_with(needle))
        {
            return;
        }
        frame(rig);
        std::thread::yield_now();
    }
    panic!("the script never noted {needle}");
}

#[test]
fn the_screen_tracks_the_real_core_saved_flag_through_marks_saves_and_loads() {
    let (mut rig, _real) = real_rig(
        r#"
game.on_time(function(time)
  save_lib.set_time(time)
  save_status_events = (save_status_events or 0) + 1
  note("save status " .. tostring(time.unsaved) .. " " .. save_status_events)
end)
menu.open(VIEW)
mark_buttons()
function expect_status(label, colour)
  local found
  for _, line in ipairs(lines_in(the_screen().window.content)) do
    if line_text(line) == label then found = line end
  end
  expect(found ~= nil, "the screen shows " .. label)
  eq(found.colour, theme_lib.colour(colour), "the " .. label .. " word has its theme colour")
end
"#,
        &[
            r#"
open_screen()
expect_status("saved", "saved")
game.mark_unsaved()
mark_screen()
"#,
            r#"
expect_status("unsaved", "dim")
the_screen().field:set("one")
mark_screen()
"#,
            r#"
expect_status("saved", "saved")
eq(order(), "one.cksave", "the successful save is listed")
game.mark_unsaved()
mark_screen()
"#,
            r#"
expect_status("unsaved", "dim")
local failed = game.save("")
expect(not failed.ok, "the real core refuses an empty save name")
expect_status("unsaved", "dim")
mark_screen()
"#,
            r#"
expect_status("unsaved", "dim")
mark_screen()
"#,
            r#"
expect(the_screen().question ~= nil, "the guarded load answers unsaved")
expect_status("unsaved", "dim")
mark_screen()
"#,
            r#"
expect(the_screen() == nil and not menu.is_open(), "the confirmed load closes the screen as before")
menu.open(VIEW)
mark_buttons()
open_screen()
expect_status("saved", "saved")
"#,
        ],
    );

    wait_for_note(&mut rig, "save status false 1");
    rig.opened(); // saved at open

    wait_for_note(&mut rig, "save status true 2");
    rig.opened(); // the mark reaches the open screen

    press(&mut rig, "new_save");
    wait_for_note(&mut rig, "save status false 3");
    rig.opened(); // a successful save clears the label

    wait_for_note(&mut rig, "save status true 4");
    rig.opened(); // the second mark makes it unsaved again

    press(&mut rig, "card1");
    rig.opened(); // select the saved game
    press(&mut rig, "btn_load");
    wait_for_note(&mut rig, "result one.cksave false unsaved");
    rig.opened(); // guarded-load refusal agrees with the label

    press(&mut rig, "q_load");
    wait_for_note(&mut rig, "save status false 5");
    rig.opened(); // the plain load succeeds and reopening reads saved
}

#[test]
fn new_save_save_over_and_delete_work_on_real_files_in_a_temporary_saves_directory() {
    let (mut rig, real) = real_rig(
        "menu.open(VIEW)\nmark_buttons()",
        &[
            r#"
open_screen()
eq(order(), "", "no saves yet: a saves directory that does not exist is an empty list")
the_screen().field:set("first")
mark_screen()
"#,
            r#"
eq(order(), "first.cksave", "the new save is listed")
eq(the_screen().rows[1].entry.name, "first")
eq(the_screen().rows[1].entry.fit, "fits")
eq(the_screen().rows[1].entry.this_build, "yes")
expect(the_screen().rows[1].entry.written ~= nil and the_screen().rows[1].entry.date == "1 Jan 768", "its header has the time written and the in-game date")
expect(field_text() ~= "first", "the name field got a fresh name")
mark_screen()
"#,
            r"mark_screen()",
            r#"expect(the_screen().question ~= nil, "save asks") mark_screen()"#,
            r#"
expect(the_screen().question == nil)
eq(order(), "first.cksave", "still one save: the same file")
mark_screen()
"#,
            r"mark_screen()",
            r#"expect(the_screen().question ~= nil, "delete asks") mark_screen()"#,
            r#"eq(order(), "", "the save is gone")"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "new_save");
    rig.opened(); // 2
    assert_eq!(real.files(), ["first.cksave"], "one file on disk");
    press(&mut rig, "card1");
    rig.opened(); // 3
    press(&mut rig, "btn_save");
    rig.opened(); // 4
    press(&mut rig, "q_overwrite");
    rig.opened(); // 5
    assert_eq!(real.files(), ["first.cksave"], "the same file");
    press(&mut rig, "card1");
    rig.opened(); // 6
    press(&mut rig, "btn_delete");
    rig.opened(); // 7
    press(&mut rig, "q_delete");
    rig.opened(); // 8
    assert!(real.files().is_empty(), "the file is deleted");
    assert_eq!(
        real.sent(),
        [
            "save List",
            "save New(\"first\")",
            "save List",
            "save Over(\"first.cksave\")",
            "save List",
            "save Delete(\"first.cksave\")",
            "save List",
        ],
        "what the script sent the core, in order"
    );
}

#[test]
fn a_press_of_load_asks_the_real_core_which_answers_success_or_unsaved() {
    let (mut rig, real) = real_rig(
        "menu.open(VIEW)\nmark_buttons()",
        &[
            r#"open_screen() the_screen().field:set("one") mark_screen()"#,
            r"mark_screen()",
            r"mark_screen()",
            // 4: after the first load: the clean game loaded at once
            r#"
expect(the_screen() == nil and not menu.is_open(), "a game with no unsaved changes loads at once, the screen and the menu closing")
menu.open(VIEW)
mark_buttons()
open_screen()
game.mark_unsaved()
mark_screen()
"#,
            r"mark_screen()",
            // 6: the second press: unsaved
            r#"
local s = the_screen()
expect(s ~= nil and s.question ~= nil, "unsaved changes: the question opens")
eq(s.question.window.title, "Load this save?")
eq(refusal_text(), nil, "no refusal line")
mark_screen()
"#,
            r#"expect(the_screen() == nil and not menu.is_open(), "the question's load loaded the game")"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "new_save");
    rig.opened(); // 2
    press(&mut rig, "card1");
    rig.opened(); // 3
    press(&mut rig, "btn_load");
    wait_for_note(&mut rig, "result one.cksave true");
    rig.opened(); // 4
    press(&mut rig, "card1");
    rig.opened(); // 5
    press(&mut rig, "btn_load");
    wait_for_note(&mut rig, "result one.cksave false unsaved");
    rig.opened(); // 6
    press(&mut rig, "q_load");
    rig.opened(); // 7
    assert!(!rig.controls.keys_blocked(), "the keys are unblocked");
    assert_eq!(
        real.sent(),
        [
            "save List",
            "save New(\"one\")",
            "save List",
            "guarded one.cksave",
            "save List",
            "mark_unsaved",
            "guarded one.cksave",
            "save Load(\"one.cksave\")",
        ],
        "one guarded load for each press, and one plain load, from the question"
    );
}

#[test]
fn a_save_of_another_build_is_listed_greyed_under_other_versions_and_can_be_deleted() {
    let (mut rig, real) = real_rig(
        "menu.open(VIEW)\nmark_buttons()",
        &[
            r#"
open_screen()
eq(order(), "", "the filter starts on this version: the other build's save is hidden")
eq(count_text(), "0 of 1")
the_screen().bar:toggle(1, "other versions")
eq(order(), "elsewhere.cksave", "other versions shows it")
local lines = card_lines(1)
eq(lines.name, "elsewhere") eq(lines.left, "made by another version: cannot load")
eq(card_frame(1).line, theme_lib.colour("track"))
mark_screen()
"#,
            r"mark_screen()",
            r"expect(the_screen().question ~= nil) mark_screen()",
            r#"eq(order(), "")"#,
        ],
    );
    write_foreign_save(&real.saves(), "elsewhere");
    assert_eq!(real.files(), ["elsewhere.cksave"]);
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    press(&mut rig, "btn_delete");
    rig.opened(); // 3
    press(&mut rig, "q_delete");
    rig.opened(); // 4
    assert!(real.files().is_empty());
}

#[test]
fn the_screen_and_an_open_question_are_centred_again_when_the_view_changes() {
    let mut rig = save_rig(
        &format!("{QUESTION}\n{LOAD_SAVES}"),
        &[
            r"open_screen() mark_screen()",
            r"mark_screen()",
            r"
local s = the_screen()
local w = s.window
local width, height = w:size()
local x, y = w:position()
expect(math.abs(x + width / 2 - 500) <= P and math.abs(y + height / 2 - 350) <= P, 'the screen is centred in the new view')
local qw = s.question.window
local qwidth, qheight = qw:size()
local qx, qy = qw:position()
expect(math.abs(qx + qwidth / 2 - 500) <= P and math.abs(qy + qheight / 2 - 350) <= P, 'and so is the question')
local bx, by, bw, bh = hit_rect(s.question.backdrop.key)
eq(bw, 1000) eq(bh, 700)
",
        ],
    );
    rig.opened();
    press(&mut rig, "card1");
    rig.opened();
    press(&mut rig, "btn_save");
    rig.deliver_fixture_frame_at(1000, 700, 2);
    rig.opened();
}
