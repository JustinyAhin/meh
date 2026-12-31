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
    let mut board = open(&mock, &home, &Showing::default());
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
        layout: Some(current.clone()),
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
