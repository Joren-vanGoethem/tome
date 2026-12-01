//! Player tests with a recording fake host and an in-memory database.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, unbounded};

use super::host::Host;
use super::*;
use crate::model::{BookPosition, ImportedChapter, ImportedFile};

const SKIP: SkipConfig = SkipConfig {
    rewind: Duration::from_secs(30),
    forward: Duration::from_secs(30),
};

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

#[derive(Default)]
struct Record {
    commands: RefCell<Vec<EngineCommand>>,
    inhibit: Cell<bool>,
    power: RefCell<Vec<PowerAction>>,
}

struct FakeHost(Rc<Record>);

impl Host for FakeHost {
    fn send(&self, command: EngineCommand) {
        self.0.commands.borrow_mut().push(command);
    }

    fn set_inhibit(&mut self, active: bool) {
        self.0.inhibit.set(active);
    }

    fn power(&self, action: PowerAction) {
        self.0.power.borrow_mut().push(action);
    }
}

struct Fixture {
    player: Player,
    record: Rc<Record>,
    engine: Sender<EngineEvent>,
    db: Rc<Database>,
    dir: tempfile::TempDir,
    book: BookId,
}

impl Fixture {
    fn take_commands(&self) -> Vec<EngineCommand> {
        std::mem::take(&mut *self.record.commands.borrow_mut())
    }

    fn emit(&self, event: EngineEvent) {
        self.engine.send(event).expect("engine channel");
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn stored(&self) -> Book {
        self.db.book(self.book).expect("read").expect("book exists")
    }
}

fn imported(path: &Path, chapters: Vec<(u32, u64, u64)>) -> ImportedFile {
    ImportedFile {
        path: path.to_path_buf(),
        modified: 1,
        book_name: "Book".into(),
        author: "Author".into(),
        reader: "Reader".into(),
        disc: 1,
        cover: None,
        chapters: chapters
            .into_iter()
            .map(|(number, start, length)| ImportedChapter {
                name: format!("Part {number}"),
                number,
                start: secs(start),
                length: secs(length),
            })
            .collect(),
    }
}

/// `a.mp3` holds chapters [0,100) and [100,200); `b.mp3` one 50 s chapter.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Rc::new(Database::open_in_memory().expect("db"));
    let (a, b) = (dir.path().join("a.mp3"), dir.path().join("b.mp3"));
    std::fs::write(&a, b"").expect("write a");
    std::fs::write(&b, b"").expect("write b");
    let book = db
        .import_file(&imported(&a, vec![(1, 0, 100), (2, 100, 100)]))
        .expect("import a");
    db.import_file(&imported(&b, vec![(3, 0, 50)]))
        .expect("import b");
    let record = Rc::new(Record::default());
    let (engine, events) = unbounded();
    let host = Box::new(FakeHost(Rc::clone(&record)));
    let mut player = Player::with_host(
        Rc::clone(&db),
        0.8,
        dir.path().join("offline"),
        host,
        events,
    );
    player.resolve_path = |_, _, _, chapter| chapter.path.clone();
    let fixture = Fixture {
        player,
        record,
        engine,
        db,
        dir,
        book,
    };
    fixture.take_commands();
    fixture
}

fn chapter_ids(f: &Fixture) -> Vec<ChapterId> {
    f.stored().chapters.iter().map(|c| c.id).collect()
}

#[test]
fn play_pause_book_loads_the_current_chapter_and_plays() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    let load = EngineCommand::Load {
        path: f.path("a.mp3"),
        start: secs(0),
        autoplay: true,
    };
    assert_eq!(f.take_commands(), vec![EngineCommand::SetSpeed(1.0), load]);
    assert!(f.player.is_playing());
    let events = f.player.update();
    let first = chapter_ids(&f)[0];
    assert_eq!(
        events,
        vec![PlayerEvent::ChapterChanged {
            book: f.book,
            chapter: first
        }]
    );
    assert_eq!(f.db.last_played_book().expect("read"), Some(f.book));
    assert!(f.stored().last_played > 0);
    assert!(f.record.inhibit.get());
    f.player.play_pause_book(f.book);
    assert!(!f.player.is_playing());
    assert_eq!(f.take_commands(), vec![EngineCommand::Pause]);
}

#[test]
fn passing_a_chapter_end_in_the_same_file_advances_without_reloading() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.take_commands();
    f.emit(EngineEvent::Position(secs(0)));
    f.emit(EngineEvent::Position(secs(101)));
    let events = f.player.update();
    let second = chapter_ids(&f)[1];
    assert!(events.contains(&PlayerEvent::ChapterChanged {
        book: f.book,
        chapter: second
    }));
    assert!(f.take_commands().is_empty());
    assert_eq!(f.player.position_in_chapter(), secs(1));
    assert_eq!(f.stored().position, BookPosition::Chapter(second));
}

#[test]
fn end_of_stream_loads_the_next_file_and_finishes_the_book() {
    let mut f = fixture();
    let ids = chapter_ids(&f);
    f.player.play_chapter(f.book, ids[1]);
    f.player.update();
    f.take_commands();
    f.emit(EngineEvent::Position(secs(100)));
    f.emit(EngineEvent::EndOfStream);
    f.player.update();
    let load = EngineCommand::Load {
        path: f.path("b.mp3"),
        start: secs(0),
        autoplay: true,
    };
    assert!(f.take_commands().contains(&load));
    f.emit(EngineEvent::Position(secs(0)));
    f.emit(EngineEvent::EndOfStream);
    let events = f.player.update();
    assert!(events.contains(&PlayerEvent::BookFinished(f.book)));
    assert!(f.player.book().is_none());
    assert_eq!(f.stored().position, BookPosition::Finished);
    assert_eq!(f.db.last_played_book().expect("read"), None);
}

#[test]
fn end_of_chapter_timer_stops_at_the_chapter_end_inside_a_file() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.player.set_sleep_timer(SleepTimer::EndOfChapter);
    f.player.update();
    f.emit(EngineEvent::Position(secs(0)));
    f.emit(EngineEvent::Position(secs(100)));
    let events = f.player.update();
    assert!(events.contains(&PlayerEvent::SleepTimerFinished { quit: false }));
    assert!(!f.player.is_playing());
    assert_eq!(f.player.sleep_timer(), SleepTimer::Off);
    assert_eq!(f.player.chapter().map(|c| c.id), Some(chapter_ids(&f)[1]));
    assert!(f.take_commands().contains(&EngineCommand::Seek(secs(100))));
}

#[test]
fn rewind_carries_into_the_previous_file() {
    let mut f = fixture();
    let ids = chapter_ids(&f);
    f.player.play_chapter(f.book, ids[2]);
    f.emit(EngineEvent::Position(secs(0)));
    f.emit(EngineEvent::Position(secs(10)));
    f.player.update();
    f.take_commands();
    f.player.rewind(SKIP);
    let load = EngineCommand::Load {
        path: f.path("a.mp3"),
        start: secs(180),
        autoplay: true,
    };
    assert!(
        f.take_commands().contains(&load),
        "rewind should reload a.mp3 at 180 s"
    );
    assert_eq!(f.player.chapter().map(|c| c.id), Some(ids[1]));
}

#[test]
fn a_user_chapter_change_cancels_the_end_of_chapter_timer() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.player.set_sleep_timer(SleepTimer::EndOfChapter);
    f.player.next_chapter();
    assert_eq!(f.player.sleep_timer(), SleepTimer::Off);
}

#[test]
fn previous_on_the_first_chapter_restarts_it_paused() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.emit(EngineEvent::Position(secs(0)));
    f.emit(EngineEvent::Position(secs(40)));
    f.player.update();
    f.take_commands();
    f.player.previous_chapter();
    assert_eq!(
        f.take_commands(),
        vec![
            EngineCommand::SetSpeed(1.0),
            EngineCommand::Seek(secs(0)),
            EngineCommand::Pause
        ]
    );
    assert!(!f.player.is_playing());
}

#[test]
fn an_end_of_stream_before_a_pending_seek_is_ignored() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.emit(EngineEvent::EndOfStream);
    f.player.update();
    assert_eq!(f.player.chapter().map(|c| c.id), Some(chapter_ids(&f)[0]));
}

#[test]
fn a_missing_file_reports_file_not_found_and_unloads() {
    let mut f = fixture();
    std::fs::remove_file(f.path("a.mp3")).expect("remove");
    f.player.play_pause_book(f.book);
    let events = f.player.update();
    assert!(
        matches!(events.as_slice(), [PlayerEvent::FileNotFound { .. }]),
        "{events:?}"
    );
    assert!(f.player.book().is_none());
}

#[test]
fn an_engine_error_stops_playback_with_a_toast() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.player.update();
    f.emit(EngineEvent::Error("decoder broke".into()));
    let events = f.player.update();
    assert_eq!(events, vec![PlayerEvent::Error("decoder broke".into())]);
    assert!(!f.player.is_playing());
    assert!(f.player.book().is_some());
}

#[test]
fn speed_is_clamped_snapped_to_five_percent_and_saved() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.player.set_speed(1.234);
    assert_eq!(f.player.speed(), 1.25);
    f.player.set_speed(0.92);
    assert_eq!(f.player.speed(), 0.9);
    f.player.set_speed(9.0);
    assert_eq!(f.player.speed(), 3.5);
    assert_eq!(f.stored().speed, 3.5);
}

#[test]
fn sleep_timer_fades_then_pauses_and_runs_the_power_action() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.player.set_power_action(PowerAction::Shutdown);
    f.player.set_sleep_timer(SleepTimer::Remaining(secs(30)));
    let start = Instant::now();
    f.player.last_tick = start;
    f.player.update_at(start + secs(20));
    f.take_commands();
    f.player.update_at(start + secs(25));
    let volume = f.take_commands().into_iter().find_map(|c| match c {
        EngineCommand::SetVolume(v) => Some(v),
        _ => None,
    });
    assert_eq!(volume, Some(0.8 * 0.25));
    let events = f.player.update_at(start + secs(31));
    assert_eq!(events, vec![PlayerEvent::SleepTimerFinished { quit: true }]);
    assert!(f.take_commands().contains(&EngineCommand::SetVolume(0.8)));
    assert_eq!(*f.record.power.borrow(), vec![PowerAction::Shutdown]);
    assert!(!f.player.is_playing());
}

#[test]
fn remote_double_tap_skips_a_chapter_and_single_tap_forwards() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    let start = Instant::now();
    f.player.handle_remote_at(RemoteCommand::Next, SKIP, start);
    f.player.handle_remote_at(
        RemoteCommand::Next,
        SKIP,
        start + Duration::from_millis(200),
    );
    assert_eq!(f.player.chapter().map(|c| c.id), Some(chapter_ids(&f)[1]));
    f.take_commands();
    f.player
        .handle_remote_at(RemoteCommand::Next, SKIP, start + secs(1));
    assert!(f.player.next_update_at(start + secs(1)) <= Duration::from_millis(250));
    f.player.update_at(start + secs(2));
    assert!(f.take_commands().contains(&EngineCommand::Seek(secs(130))));
}

#[test]
fn remote_set_position_ignores_other_chapters() {
    let mut f = fixture();
    f.player.play_pause_book(f.book);
    f.take_commands();
    let other = chapter_ids(&f)[1];
    f.player.handle_remote(
        RemoteCommand::SetPosition {
            chapter_id: other,
            position: secs(5),
        },
        SKIP,
    );
    assert!(f.take_commands().is_empty());
    let current = chapter_ids(&f)[0];
    f.player.handle_remote(
        RemoteCommand::SetPosition {
            chapter_id: current,
            position: secs(5),
        },
        SKIP,
    );
    assert_eq!(f.take_commands(), vec![EngineCommand::Seek(secs(5))]);
}

#[test]
fn restore_loads_paused_and_replays_once() {
    let mut f = fixture();
    let ids = chapter_ids(&f);
    f.db.set_chapter_position(ids[1], secs(150))
        .expect("position");
    f.db.set_book_position(f.book, BookPosition::Chapter(ids[1]))
        .expect("book position");
    f.db.set_last_played_book(Some(f.book))
        .expect("last played");
    f.player.restore_last_played(true, SKIP);
    let load = EngineCommand::Load {
        path: f.path("a.mp3"),
        start: secs(150),
        autoplay: false,
    };
    let commands = f.take_commands();
    assert!(commands.contains(&load), "{commands:?}");
    assert!(
        commands.contains(&EngineCommand::Seek(secs(120))),
        "{commands:?}"
    );
    assert!(!f.player.is_playing());
    let snapshot = f.player.now_playing();
    assert_eq!(snapshot.status, crate::remote::PlaybackStatus::Paused);
    assert_eq!(snapshot.chapter_number, 2);
    assert_eq!(snapshot.position, secs(20));
    assert_eq!(snapshot.chapter_title, "Part 2");
}

#[test]
fn the_default_resolver_plays_the_original_file_of_an_online_book() {
    let mut f = fixture();
    f.player.resolve_path = crate::offline::playback_path;
    f.player.play_pause_book(f.book);
    let load = EngineCommand::Load {
        path: f.path("a.mp3"),
        start: secs(0),
        autoplay: true,
    };
    assert!(f.take_commands().contains(&load));
}

#[test]
fn a_paused_book_takes_newer_progress_from_another_device() {
    let mut f = fixture();
    let ids = chapter_ids(&f);
    f.db.set_chapter_position(ids[0], secs(10))
        .expect("position");
    f.db.set_book_position(f.book, BookPosition::Chapter(ids[0]))
        .expect("book position");
    f.db.set_last_played(f.book, 100).expect("last played");
    f.db.set_last_played_book(Some(f.book)).expect("last book");
    f.player.restore_last_played(false, SKIP);
    assert_eq!(f.stored().last_played, 100, "restoring must not stamp");

    // A network sync stores the computer's newer spot.
    f.db.set_chapter_position(ids[1], secs(150))
        .expect("position");
    f.db.set_book_position(f.book, BookPosition::Chapter(ids[1]))
        .expect("book position");
    f.db.set_last_played(f.book, 200).expect("last played");
    f.take_commands();
    f.player.reload_book();

    assert_eq!(f.player.chapter().map(|c| c.id), Some(ids[1]));
    assert_eq!(f.player.position_in_chapter(), secs(50));
    assert_eq!(f.stored().chapters[1].position, secs(150));
}
