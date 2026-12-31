use super::*;
use crate::{
    board::{Happened, Stores},
    link::{Following, Told},
    mock::{Mock, Pacing, Scenario},
    sidebar::Showing,
};
use meh_link::api::{News, layout::Target};
use meh_testing::Folder;
use tokio::{runtime::Handle, sync::mpsc::UnboundedReceiver};

fn chats(index: &Index) -> [ThreadId; 3] {
    index
        .threads
        .keys()
        .copied()
        .filter(|&id| ordinary_chat(index, id))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

struct App {
    board: Board,
    happened: UnboundedReceiver<Happened>,
    following: Following<Told>,
}

impl App {
    fn open(mock: &Mock, home: &Path) -> Self {
        let (mut board, happened) = Board::new(Stores::memory());
        let link = mock.link(Handle::current());
        let following = link.follow();
        board.connects(link);
        board.load_chat_groups(home).unwrap();
        board.load_layout(home, &Showing::default(), false).unwrap();
        Self {
            board,
            happened,
            following,
        }
    }

    async fn news(&mut self) {
        loop {
            if let Told::News(news) = self.following.news.recv().await.unwrap() {
                let groups = matches!(news, News::All { .. } | News::ChatGroups { .. });
                self.board.hears(news);
                if groups {
                    return;
                }
            }
        }
    }

    async fn sent(&mut self) {
        while self.board.groups.sending.is_some() || self.board.layout.sending.is_some() {
            let event = self.happened.recv().await.unwrap();
            let notices = self.board.happened(event);
            assert!(
                notices
                    .iter()
                    .all(|notice| !matches!(notice, Notice::Problem(_))),
                "{notices:?}"
            );
        }
        assert!(self.board.groups.saved.pending.is_empty());
    }
}

#[tokio::test]
async fn chat_groups_sync_folds_across_restarts_and_regrouping_without_changing_threads() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let (mac, phone) = (Folder::new(), Folder::new());
    let mut a = App::open(&mock, &mac);
    a.news().await;
    let before = a.board.index.threads.clone();
    let [main, child, other] = chats(&a.board.index);
    let mut local = ChatGroups::default();
    local.group(main, &[child]);
    local.toggle(main);
    let legacy = phone.join("chat-groups-v1.json");
    local.save(&legacy, &ChatGroups::default()).unwrap();
    let mut b = App::open(&mock, &phone);
    b.news().await;
    b.sent().await;
    a.news().await;
    a.news().await;
    assert_eq!(b.board.chat_groups, local);
    assert_eq!(a.board.chat_groups, local);
    a.board.is_cut_off();
    a.board.group_chats(main, &[other]).unwrap();
    assert!(!a.board.is_folded(Target::Group(main)));
    assert!(a.board.group_chats(child, &[main]).is_err());
    assert!(a.board.group_chats(main, &[child, child]).is_err());
    drop(a);
    b.board.ungroup_chat(child).unwrap();
    b.sent().await;
    let mut a = App::open(&mock, &mac);
    assert!(a.board.chat_groups.contains(other));
    a.board.reaches();
    assert!(a.board.groups.sending.is_none());
    a.news().await;
    a.sent().await;
    assert!(!a.board.chat_groups.contains(child));
    assert!(a.board.chat_groups.contains(other));
    drop(b);
    let mut b = App::open(&mock, &phone);
    b.news().await;
    assert!(!a.board.is_folded(Target::Group(main)));
    assert_eq!(a.board.chat_groups, b.board.chat_groups);
    assert_eq!(before, b.board.index.threads);
    b.board.ungroup_chat(main).unwrap();
    b.sent().await;
    drop(a);
    let mut a = App::open(&mock, &mac);
    a.news().await;
    assert!(!a.board.chat_groups.contains(main));
    a.board.set_fold(Target::Group(main), true).unwrap();
    a.board.group_chats(main, &[child]).unwrap();
    local.toggle(main);
    assert_eq!(a.board.chat_groups, local);
    a.sent().await;
    assert!(ChatGroups::load(&legacy).unwrap().contains(child));
}

#[tokio::test]
async fn chat_groups_keep_late_legacy_members_and_edits_on_an_older_gateway() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut index = mock.link(Handle::current()).index().await.unwrap();
    let [main, child, other] = chats(&index);
    let mut local = ChatGroups::default();
    local.group(main, &[child, other]);
    local
        .save(&home.join("chat-groups-v1.json"), &ChatGroups::default())
        .unwrap();
    let mut a = App::open(&mock, &home);
    index.chat_groups = None;
    let listed = index.threads.remove(&child).unwrap();
    a.board.hears(News::All {
        index: Box::new(index),
    });
    assert!(a.board.chat_groups.contains(child));
    assert!(a.board.chat_groups.contains(other));
    assert_eq!(a.board.groups.saved.projected().groups[&main], [other]);
    a.board.hears(News::Thread {
        thread: child,
        listed: Box::new(listed),
    });
    assert_eq!(a.board.chat_groups, local);
    a.board.ungroup_chat(child).unwrap();
    assert!(a.board.groups.sending.is_none());
    drop(a);
    let mut a = App::open(&mock, &home);
    a.news().await;
    a.sent().await;
    assert!(!a.board.chat_groups.contains(child));
    assert!(a.board.chat_groups.contains(other));
}

#[tokio::test]
async fn chat_groups_offline_removal_cannot_undo_a_new_attachment() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let (first, second) = (Folder::new(), Folder::new());
    let mut a = App::open(&mock, &first);
    a.news().await;
    let [main, child, other] = chats(&a.board.index);
    a.board.group_chats(main, &[child]).unwrap();
    a.sent().await;
    let mut b = App::open(&mock, &second);
    b.news().await;
    b.board.is_cut_off();
    b.board.ungroup_chat(main).unwrap();
    drop(b);
    a.board.group_chats(other, &[child]).unwrap();
    a.sent().await;
    assert!(!a.board.chat_groups.contains(main));
    a.board.group_chats(main, &[child]).unwrap();
    a.sent().await;
    let mut b = App::open(&mock, &second);
    b.news().await;
    b.sent().await;
    assert_eq!(a.board.chat_groups, b.board.chat_groups);
    assert!(b.board.chat_groups.contains(child));
    assert!(!b.board.chat_groups.contains(other));
}

#[tokio::test]
async fn chat_groups_import_only_the_changes_made_by_an_older_app() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let index = mock.link(Handle::current()).index().await.unwrap();
    let [main, child, other] = chats(&index);
    let file = home.join("chat-groups-v1.json");
    let mut old = ChatGroups::default();
    old.group(main, &[child]);
    old.save(&file, &ChatGroups::default()).unwrap();
    let mut a = App::open(&mock, &home);
    a.news().await;
    a.sent().await;
    drop(a);
    let mut changed = old.clone();
    changed.ungroup(child);
    changed.group(main, &[other]);
    changed.save(&file, &old).unwrap();
    let mut a = App::open(&mock, &home);
    assert_eq!(a.board.chat_groups, changed);
    a.news().await;
    a.sent().await;
    assert_eq!(a.board.chat_groups, changed);
    let second = Folder::new();
    let mut b = App::open(&mock, &second);
    b.news().await;
    assert_eq!(b.board.chat_groups, changed);
}

#[tokio::test]
async fn chat_groups_resume_pending_edits_after_a_gateway_restore() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut a = App::open(&mock, &home);
    a.news().await;
    let [main, child, other] = chats(&a.board.index);
    let backup = mock.link(Handle::current()).index().await.unwrap();
    a.board.group_chats(main, &[child]).unwrap();
    a.sent().await;
    let current = a.board.groups.saved.replica;
    a.board.hears(News::All {
        index: Box::new(backup.clone()),
    });
    assert_eq!(a.board.groups.saved.replica, current);
    assert!(a.board.chat_groups.contains(child));
    a.board.is_cut_off();
    a.board.group_chats(main, &[other]).unwrap();
    a.board.ungroup_chat(other).unwrap();
    let replica = a.board.groups.saved.replica;
    a.board.hears(News::All {
        index: Box::new(backup),
    });
    assert_ne!(a.board.groups.saved.replica, replica);
    assert!(!a.board.chat_groups.contains(other));
    assert_eq!(a.board.groups.saved.pending.len(), 2);
}

#[tokio::test]
async fn chat_groups_keep_an_older_apps_reordered_children() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let index = mock.link(Handle::current()).index().await.unwrap();
    let [main, child, other] = chats(&index);
    let file = home.join("chat-groups-v1.json");
    let mut old = ChatGroups::default();
    old.group(main, &[child, other]);
    old.save(&file, &ChatGroups::default()).unwrap();
    let mut a = App::open(&mock, &home);
    a.news().await;
    a.sent().await;
    drop(a);
    let mut reordered = old.clone();
    reordered.ungroup(child);
    reordered.group(main, &[child]);
    reordered.save(&file, &old).unwrap();
    let mut a = App::open(&mock, &home);
    a.news().await;
    a.sent().await;
    assert_eq!(a.board.groups.saved.remote.groups[&main], [other, child]);
}

#[tokio::test]
async fn a_phone_move_and_offline_desktop_folds_survive_reconnection() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let (mac, phone) = (Folder::new(), Folder::new());
    let mut desktop = App::open(&mock, &mac);
    let mut mobile = App::open(&mock, &phone);
    desktop.news().await;
    mobile.news().await;
    let projects: Vec<_> = desktop
        .board
        .index
        .state
        .real_projects()
        .map(|(&id, _)| id)
        .collect();
    let (first, second) = (projects[0], projects[1]);
    desktop.board.is_cut_off();
    desktop
        .board
        .set_fold(Target::Project(first), true)
        .unwrap();
    desktop.board.set_fold(Target::Chats, true).unwrap();
    drop(desktop);
    mobile.board.move_project(second, first, false).unwrap();
    mobile.sent().await;
    mobile.news().await;
    let mut desktop = App::open(&mock, &mac);
    desktop.news().await;
    desktop.sent().await;
    mobile.news().await;
    mobile.news().await;
    for app in [&desktop, &mobile] {
        let mut showing = Showing::default();
        app.board.apply_layout(&mut showing);
        assert_eq!(&showing.project_order[..2], &[second, first]);
        assert!(showing.folded.contains(&first));
        assert!(app.board.is_folded(Target::Chats));
    }
}

#[tokio::test]
async fn a_failed_expansion_never_sends_a_group_change() {
    let mock = Mock::new(Scenario::Chats, Pacing::Instant);
    let home = Folder::new();
    let mut app = App::open(&mock, &home);
    app.news().await;
    let [main, child, other] = chats(&app.board.index);
    app.board.is_cut_off();
    app.board.group_chats(main, &[child]).unwrap();
    app.board.set_fold(Target::Group(main), true).unwrap();
    let before = app.board.groups.saved.clone();
    app.board.layout.blocked = true;
    assert!(app.board.group_chats(main, &[other]).is_err());
    assert!(app.board.groups.saved == before);
    assert!(!app.board.chat_groups.contains(other));
    assert!(app.board.is_folded(Target::Group(main)));
}
