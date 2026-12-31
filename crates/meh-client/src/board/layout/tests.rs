use super::*;
use crate::{
    board::Stores,
    mock::{Mock, Pacing, Scenario},
    sidebar::tests::Bench,
};
use meh_link::api::News;
use meh_testing::Folder;
use tokio::runtime::Handle;

fn open(mock: &Mock, home: &Path, legacy: &Showing) -> Board {
    let (mut board, _) = Board::new(Stores::memory());
    board.connects(mock.link(Handle::current()));
    board.load_chat_groups(home).unwrap();
    board.load_layout(home, legacy, false).unwrap();
    board
}

#[tokio::test]
async fn legacy_changes_survive_missing_projects_without_replaying_unchanged_preferences() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut bench = Bench::new();
    let a = bench.project;
    let b = bench.another_project("B");
    let c = bench.another_project("C");
    let chats = bench.chats_in(None);
    let thread = bench.thread("family", |_| {});
    bench.index.layout = None;
    let mut legacy = Showing {
        folded: [a, chats].into(),
        folded_threads: [thread].into(),
        project_order: vec![a, b, c],
        ..Showing::default()
    };
    let mut board = open(&mock, &home, &legacy);
    board.set_fold(Target::Project(b), false).unwrap();
    board.set_fold(Target::Chats, true).unwrap();
    board.set_fold(Target::Project(a), false).unwrap();
    drop(board);

    legacy.folded = [a, b].into();
    legacy.folded_threads.clear();
    legacy.project_order = vec![c, ProjectId::made_at(999), b, a];
    drop(open(&mock, &home, &legacy));
    let mut board = open(&mock, &home, &legacy);
    board.hears(News::All {
        index: Box::new(bench.index.clone()),
    });
    assert!(!board.is_folded(Target::Thread(thread)));
    assert!(!board.is_folded(Target::Project(a)));
    assert!(board.is_folded(Target::Project(b)));
    assert!(!board.is_folded(Target::Chats));
    assert_eq!(board.projected_layout().order, [c, b, a]);

    let mut remote = board.projected_layout().into_owned();
    let replica = DeviceId::made_at(42);
    for (sequence, edit) in [
        Edit::Fold {
            target: Target::Project(b),
            folded: false,
        },
        Edit::Move {
            source: a,
            target: c,
            after: false,
        },
    ]
    .into_iter()
    .enumerate()
    {
        assert!(remote.apply(
            &EditLayout {
                replica,
                sequence: sequence as u64 + 1,
                operation: None,
                edit,
            },
            [a, b, c].into_iter()
        ));
    }
    let mut synced = board.layout.saved.clone();
    synced.pending.clear();
    synced.remote = remote;
    board.layout.keep(synced).unwrap();
    drop(board);
    let mut board = open(&mock, &home, &legacy);
    board.hears(News::All {
        index: Box::new(bench.index),
    });
    assert!(board.layout.saved.pending.is_empty());
    assert!(!board.is_folded(Target::Project(b)));
    assert_eq!(board.projected_layout().order, [a, c, b]);
}

#[tokio::test]
async fn blocked_groups_defer_import_and_later_group_edits_override_shared_folds() {
    use crate::sidebar::ChatGroups;
    use meh_proto::id::ThreadId;

    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let file = home.join("chat-groups-v1.json");
    fs::write(&file, "broken").unwrap();
    let (mut board, _) = Board::new(Stores::memory());
    board.connects(mock.link(Handle::current()));
    assert!(board.load_chat_groups(&home).is_err());
    board
        .load_layout(&home, &Showing::default(), false)
        .unwrap();
    drop(board);

    fs::remove_file(&file).unwrap();
    let main = ThreadId::made_at(1);
    let mut groups = ChatGroups::default();
    groups.group(main, &[ThreadId::made_at(2)]);
    groups.toggle(main);
    groups.save(&file, &ChatGroups::default()).unwrap();
    let target = Target::Group(main);
    let mut board = open(&mock, &home, &Showing::default());
    assert!(board.is_folded(target));
    board.set_fold(target, false).unwrap();
    drop(board);
    let mut board = open(&mock, &home, &Showing::default());
    assert!(!board.is_folded(target));
    board.set_fold(target, true).unwrap();
    drop(board);

    let before = groups.clone();
    groups.toggle(main);
    groups.save(&file, &before).unwrap();
    assert!(!open(&mock, &home, &Showing::default()).is_folded(target));
    before.save(&file, &groups).unwrap();
    assert!(open(&mock, &home, &Showing::default()).is_folded(target));
}

#[tokio::test]
async fn layout_migrates_late_chats_and_replays_offline_edits_on_an_older_gateway() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut bench = Bench::new();
    let a = bench.project;
    let b = bench.another_project("B");
    let c = bench.another_project("C");
    let chats = bench.chats_in(None);
    let other = bench.chats_in(Some("other"));
    let thread = bench.thread("family", |_| {});
    bench.index.layout = None;
    let legacy = Showing {
        folded: [a, chats].into(),
        folded_threads: [thread].into(),
        project_order: vec![b, c, a],
        ..Showing::default()
    };
    drop(open(&mock, &home, &legacy));
    let mut board = open(&mock, &home, &legacy);
    board.hears(News::All {
        index: Box::new(bench.index.clone()),
    });
    let mut shown = Showing {
        open: Some(thread),
        unsent: [thread].into(),
        ..Showing::default()
    };
    board.apply_layout(&mut shown);
    assert_eq!(shown.folded, [a, chats, other].into());
    assert_eq!(shown.folded_threads, [thread].into());
    assert_eq!(shown.project_order, [b, c, a]);
    assert!(!board.is_folded(Target::Project(chats)));
    board.set_fold(Target::Project(a), false).unwrap();
    board.set_fold(Target::Chats, false).unwrap();
    board.move_project(a, b, false).unwrap();
    assert!(board.layout.sending.is_none());
    drop(board);
    let mut board = open(&mock, &home, &legacy);
    board.index.beneath(|index| *index = bench.index);
    board.apply_layout(&mut shown);
    assert!(shown.folded.is_empty());
    assert_eq!(shown.open, Some(thread));
    assert_eq!(shown.unsent, [thread].into());
    assert_eq!(shown.project_order, [a, b, c]);
    assert_eq!(shown.folded_threads, [thread].into());
    board.swap_stores(Stores::memory());
    assert!(!board.is_folded(Target::Thread(thread)));
    Board::forget_layout(&home).unwrap();
    assert!(!open(&mock, &home, &Showing::default()).is_folded(Target::Thread(thread)));
}

#[tokio::test]
async fn layout_rejects_another_writers_edits_before_display() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut first = open(&mock, &home, &Showing::default());
    let mut second = open(&mock, &home, &Showing::default());
    first.set_fold(Target::Chats, true).unwrap();
    assert!(second.set_fold(Target::Chats, true).is_err());
    assert!(!second.is_folded(Target::Chats));
    assert!(open(&mock, &home, &Showing::default()).is_folded(Target::Chats));
}

#[test]
fn layout_ignores_delayed_snapshots_and_rebases_pending_edits_after_restore() {
    let (mut board, _) = Board::new(Stores::memory());
    let backup = Index {
        layout: Some(Layout::default()),
        ..Index::default()
    };
    board.hears(News::All {
        index: Box::new(backup.clone()),
    });
    board.set_fold(Target::Chats, true).unwrap();
    let replica = board.layout.saved.replica;
    let current = board.projected_layout().into_owned();
    board.hears(News::ChatGroups {
        membership: Default::default(),
        layout: Some(Box::new(current.clone())),
    });
    assert!(board.layout.saved.pending.is_empty());
    board.hears(News::ChatGroups {
        membership: Default::default(),
        layout: None,
    });
    assert_eq!(board.index.layout.as_ref(), Some(&current));
    board.hears(News::All {
        index: Box::new(backup.clone()),
    });
    assert_eq!(board.layout.saved.replica, replica);
    assert!(board.is_folded(Target::Chats));
    board.is_cut_off();
    let project = Target::Project(ProjectId::made_at(4));
    board.set_fold(project, true).unwrap();
    board.hears(News::All {
        index: Box::new(backup),
    });
    assert_ne!(board.layout.saved.replica, replica);
    assert!(!board.is_folded(Target::Chats));
    assert!(board.is_folded(project));
    assert_eq!(board.projected_layout().ack(board.layout.saved.replica), 1);
}

#[test]
fn cloned_layout_replays_its_own_offline_edits_after_a_sequence_collision() {
    let (mut original, _) = Board::new(Stores::memory());
    let (mut copy, _) = Board::new(Stores::memory());
    copy.layout.saved = original.layout.saved.clone();
    let replica = original.layout.saved.replica;
    let project = Target::Project(ProjectId::made_at(1));
    original.set_fold(Target::Chats, true).unwrap();
    copy.set_fold(project, true).unwrap();
    copy.set_fold(Target::Chats, false).unwrap();
    let request = |saved: &Saved| saved.next(&saved.remote, saved.pending.front().unwrap());
    let offline = request(&copy.layout.saved);
    assert!(offline.operation.is_some());
    let bytes = serde_json::to_vec(&copy.layout.saved).unwrap();
    copy.layout.saved = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(request(&copy.layout.saved), offline);

    let mut remote = original.projected_layout().into_owned();
    assert!(!remote.apply(&offline, std::iter::empty()));
    copy.refresh_layout(Some(&remote), true);
    let retry = request(&copy.layout.saved);
    assert_ne!(retry.replica, replica);
    assert_eq!(retry.sequence, 1);
    assert_eq!(retry.operation, offline.operation);
    assert_eq!(copy.layout.saved.pending.len(), 2);
    assert!(copy.is_folded(project));
    assert!(!copy.is_folded(Target::Chats));

    assert!(remote.apply(&retry, std::iter::empty()));
    copy.refresh_layout(Some(&remote), false);
    assert_eq!(copy.layout.saved.pending.len(), 1);
    let second = request(&copy.layout.saved);
    assert_eq!(second.sequence, 2);
    assert!(remote.apply(&second, std::iter::empty()));
    copy.refresh_layout(Some(&remote), false);
    assert!(copy.layout.saved.pending.is_empty());
    assert!(remote.folded(project));
    assert!(!remote.folded(Target::Chats));
}

#[test]
fn layout_upgrades_legacy_pending_edits_and_keeps_them_on_a_sequence_gap() {
    let (mut board, _) = Board::new(Stores::memory());
    let replica = board.layout.saved.replica;
    let edit = Edit::Fold {
        target: Target::Chats,
        folded: true,
    };
    let mut wire = serde_json::json!(board.layout.saved);
    wire["pending"] = serde_json::json!([edit, edit]);
    board.layout.saved = serde_json::from_value(wire).unwrap();
    board.refresh_layout(None, false);
    let pending = board.layout.saved.pending.clone();
    assert!(pending[0].operation.is_some());
    assert_ne!(pending[0].operation, pending[1].operation);

    let remote = board.projected_layout().into_owned();
    assert_eq!(remote.ack(replica), 2);
    board.refresh_layout(Some(&remote), false);
    assert_ne!(board.layout.saved.replica, replica);
    assert_eq!(board.layout.saved.pending, pending);
}
