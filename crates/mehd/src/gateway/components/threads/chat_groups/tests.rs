use super::*;
use crate::gateway::{
    GatewayError,
    bench::{Bench, Worker, allow, hello, summary},
};
use meh_link::api::{Scope, WorkerInfo, chat_groups::Edit};
use meh_proto::{
    event::Archived,
    id::{DeviceId, ProfileId, ProjectId, ThreadId},
};

fn caller(gateway: &Gateway) -> Caller {
    gateway.lets_in(gateway.id(), &[Scope::Operate]).unwrap()
}

fn group(replica: DeviceId, sequence: u64, main: ThreadId, child: ThreadId) -> EditGroups {
    EditGroups {
        replica,
        sequence,
        edit: Edit::Group {
            main,
            children: vec![child],
        },
    }
}

#[tokio::test]
async fn the_first_index_and_news_agree_even_after_a_restart() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let worker = Worker::joins(gateway, 2);
    let [chats, project] = [1, 2].map(ProjectId::made_at);
    bench
        .edits(|state| {
            state.projects.entry(chats).or_default().is_for_chats = true;
            state.projects.entry(project).or_default().name = "Work".into();
        })
        .unwrap();
    let [main, child, nested, work] = [1, 2, 3, 4].map(ThreadId::made_at);
    let ordinary = summary(ProfileId::made_at(1));
    let mut pinned = ordinary.clone();
    pinned.pinned = true;
    let mut archived = ordinary.clone();
    archived.archived = Some(Archived::ByHand);
    let mut subthread = ordinary.clone();
    subthread.parent = Some(main);
    let threads = [
        (main, (chats, pinned)),
        (child, (chats, archived)),
        (nested, (chats, subthread)),
        (work, (project, ordinary)),
    ];
    worker.reports(gateway, hello(WorkerInfo::default(), threads));
    let (mut index, mut news) = gateway.news();
    assert_eq!(index.chat_groups, Some(Membership::default()));
    let replica = DeviceId::made_at(3);
    let ask = |sequence, id| {
        edit_groups(
            gateway.clone(),
            caller(gateway),
            group(replica, sequence, main, id),
        )
    };
    let first = ask(1, child).await.unwrap();
    assert_eq!(first.groups[&main], [child]);
    assert_eq!(first.ack(replica), 1);
    let (None, change @ News::ChatGroups { .. }) = news.try_recv().unwrap() else {
        panic!("expected chat groups for all apps");
    };
    index.apply(change);
    assert_eq!(index.chat_groups.as_ref(), Some(&first));
    assert_eq!(ask(1, child).await.unwrap(), first);
    assert_eq!(ask(3, child).await.unwrap(), first);
    assert!(news.try_recv().is_err());
    for (sequence, id) in [(2, nested), (3, work), (4, ThreadId::made_at(5))] {
        let next = ask(sequence, id).await.unwrap();
        assert_eq!(next.groups, first.groups);
        assert_eq!(next.ack(replica), sequence);
        assert!(next.conflicts.contains(&replica));
        index.apply(news.try_recv().unwrap().1);
        assert_eq!(index.chat_groups.as_ref(), Some(&next));
    }
    let copy = gateway.copy_database().unwrap();
    let db = Connection::open(copy.path()).unwrap();
    assert_eq!(load_chat_groups(&db).unwrap(), index.chat_groups);
    let reopened = bench.opened_again();
    assert_eq!(reopened.news().0.chat_groups, index.chat_groups);
    let remove = EditGroups {
        replica,
        sequence: 5,
        edit: Edit::Remove {
            main,
            children: [(child, (replica, 1))].into(),
        },
    };
    let removed = edit_groups(reopened.clone(), caller(&reopened), remove)
        .await
        .unwrap();
    assert!(removed.groups.is_empty());
    let import = EditGroups {
        replica: DeviceId::made_at(4),
        sequence: 1,
        edit: Edit::Import {
            main,
            children: vec![child],
        },
    };
    let again = bench.opened_again();
    let imported = edit_groups(again.clone(), caller(&again), import)
        .await
        .unwrap();
    assert!(imported.groups.is_empty());
    assert_eq!(imported.ack(replica), 5);
}

#[tokio::test]
async fn a_move_or_failed_write_neither_acknowledges_nor_publishes_an_edit() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let replica = DeviceId::made_at(3);
    let [main, child] = [1, 2].map(ThreadId::made_at);
    let ask = |by| edit_groups(gateway.clone(), by, group(replica, 1, main, child));
    let (before, mut news) = gateway.news();
    let admitted = caller(gateway);
    gateway.freeze("next").unwrap();
    assert!(matches!(ask(admitted).await, Err(GatewayError::Moving(_))));
    gateway.unfreeze();
    let db = bench.refuse("INSERT ON kept");
    assert!(ask(caller(gateway)).await.is_err());
    allow(&db);
    assert_eq!(gateway.index().chat_groups, before.chat_groups);
    assert!(
        std::iter::from_fn(|| news.try_recv().ok())
            .all(|(_, item)| !matches!(item, News::ChatGroups { .. }))
    );
    assert_eq!(ask(caller(gateway)).await.unwrap().ack(replica), 1);
}

#[tokio::test]
async fn an_unreadable_snapshot_is_neither_advertised_nor_replaced() {
    let bench = Bench::new();
    let db = Connection::open(bench.database()).unwrap();
    db.execute(
        "INSERT INTO kept (kind, id, held) VALUES (?1, ?2, '{')",
        [KIND.name(), ID],
    )
    .unwrap();
    let gateway = bench.opened_again();
    let (mut index, mut news) = gateway.news();
    assert!(index.chat_groups.is_none());
    let change = EditLayout {
        replica: DeviceId::made_at(4),
        operation: None,
        sequence: 1,
        edit: meh_link::api::layout::Edit::Fold {
            target: meh_link::api::layout::Target::Chats,
            folded: true,
        },
    };
    let layout = edit_layout(gateway.clone(), caller(&gateway), change)
        .await
        .unwrap();
    index.apply(news.try_recv().unwrap().1);
    assert_eq!(index.layout, Some(layout));
    assert!(index.chat_groups.is_none());
    assert!(gateway.index().chat_groups.is_none());
    let asked = group(
        DeviceId::made_at(3),
        1,
        ThreadId::made_at(1),
        ThreadId::made_at(2),
    );
    assert!(
        edit_groups(gateway.clone(), caller(&gateway), asked)
            .await
            .is_err()
    );
    let held: String = db
        .query_row(
            "SELECT held FROM kept WHERE kind = ?1 AND id = ?2",
            [KIND.name(), ID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, "{");
}

#[test]
fn a_conflict_does_not_discard_the_other_chats_or_block_following_edits() {
    let [main, child, conflict, member] = [1, 2, 3, 4].map(ThreadId::made_at);
    let mut membership = Membership::default();
    let replica = DeviceId::made_at(1);
    membership.apply(&group(DeviceId::made_at(2), 1, conflict, member), |_| true);
    let edit = Edit::Group {
        main,
        children: vec![child, conflict],
    };
    let asked = EditGroups {
        replica,
        sequence: 1,
        edit,
    };
    assert!(membership.apply(&asked, |_| true));
    assert!(membership.conflicts.contains(&replica));
    assert_eq!(membership.groups[&main], [child]);
    assert_eq!(membership.groups[&conflict], [member]);
    assert!(membership.apply(&group(replica, 2, main, member), |_| true));
    assert!(!membership.conflicts.contains(&replica));
    assert_eq!(membership.groups[&main], [child, member]);
    assert!(!membership.groups.contains_key(&conflict));
}

#[tokio::test]
async fn layout_and_membership_share_news_but_keep_independent_sequences() {
    use meh_link::api::layout::{Edit as Change, Target};
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let replica = DeviceId::made_at(1);
    let [main, child] = [1, 2].map(ThreadId::made_at);
    let [a, b, c, chats] = [1, 2, 3, 4].map(ProjectId::made_at);
    bench
        .edits(|state| {
            for project in [a, b, c] {
                state.projects.entry(project).or_default().name = project.to_string();
            }
            state.projects.entry(chats).or_default().is_for_chats = true;
        })
        .unwrap();
    let worker = Worker::joins(gateway, 2);
    let threads = [main, child].map(|id| (id, (chats, summary(ProfileId::made_at(1)))));
    worker.reports(gateway, hello(WorkerInfo::default(), threads));
    let (mut index, mut news) = gateway.news();
    assert_eq!(index.layout, Some(Layout::default()));
    let membership = edit_groups(
        gateway.clone(),
        caller(gateway),
        group(replica, 1, main, child),
    )
    .await
    .unwrap();
    index.apply(news.try_recv().unwrap().1);
    let ask = |sequence, edit| {
        edit_layout(
            gateway.clone(),
            caller(gateway),
            EditLayout {
                replica,
                operation: None,
                sequence,
                edit,
            },
        )
    };
    let fold = Change::Fold {
        target: Target::Group(main),
        folded: true,
    };
    let db = bench.refuse("INSERT ON kept");
    assert!(ask(1, fold.clone()).await.is_err());
    allow(&db);
    assert_eq!(gateway.index().layout, index.layout);
    let first = ask(1, fold.clone()).await.unwrap();
    assert!(first.folded(Target::Group(main)));
    assert!(!first.folded(Target::Thread(main)));
    assert_eq!(ask(1, fold.clone()).await.unwrap(), first);
    assert_eq!(ask(3, fold).await.unwrap(), first);
    index.apply(news.try_recv().unwrap().1);
    assert_eq!(index.layout, Some(first));
    assert_eq!(index.chat_groups, Some(membership.clone()));
    assert!(news.try_recv().is_err());
    let remove = EditGroups {
        replica,
        sequence: 2,
        edit: membership.removal(main).unwrap(),
    };
    edit_groups(gateway.clone(), caller(gateway), remove)
        .await
        .unwrap();
    let change = news.try_recv().unwrap().1;
    assert!(
        serde_json::to_value(&change)
            .unwrap()
            .get("layout")
            .is_none()
    );
    index.apply(change);
    assert!(index.layout.as_ref().unwrap().folded(Target::Group(main)));
    let moved = ask(
        2,
        Change::Move {
            source: a,
            target: b,
            after: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(moved.order, [b, a, c]);
    index.apply(news.try_recv().unwrap().1);
    assert!(index.chat_groups.as_ref().unwrap().groups.is_empty());
    let again = bench.opened_again();
    assert_eq!(again.index().layout, Some(moved));
    edit_groups(
        again.clone(),
        caller(&again),
        group(replica, 3, main, child),
    )
    .await
    .unwrap();
    assert!(again.index().layout.unwrap().folded(Target::Group(main)));
}

#[tokio::test]
async fn unreadable_layout_survives_membership_edits_and_rejects_replacement() {
    use meh_link::api::layout::{Edit as Change, Target};
    let bench = Bench::new();
    let db = Connection::open(bench.database()).unwrap();
    let key = [KeptKind::Layout.name(), ID];
    db.execute(
        "INSERT INTO kept (kind, id, held) VALUES (?1, ?2, '{')",
        key,
    )
    .unwrap();
    let gateway = bench.opened_again();
    assert!(gateway.index().layout.is_none());
    let replica = DeviceId::made_at(1);
    let asked = EditLayout {
        replica,
        operation: None,
        sequence: 1,
        edit: Change::Fold {
            target: Target::Chats,
            folded: true,
        },
    };
    assert!(
        edit_layout(gateway.clone(), caller(&gateway), asked)
            .await
            .is_err()
    );
    let [main, child] = [1, 2].map(ThreadId::made_at);
    let membership = edit_groups(
        gateway.clone(),
        caller(&gateway),
        group(replica, 1, main, child),
    )
    .await
    .unwrap();
    assert_eq!(membership.ack(replica), 1);
    let held: String = db
        .query_row(
            "SELECT held FROM kept WHERE kind = ?1 AND id = ?2",
            key,
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, "{");
}
