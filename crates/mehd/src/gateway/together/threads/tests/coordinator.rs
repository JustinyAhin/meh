use super::{
    super::start_thread,
    delivering::{Queue, id},
    *,
};
use crate::gateway::together::for_agents;
use meh_link::{
    api::{Ask, Commits, ask, settings::Change},
    pairing::Bytes,
    shared::Project,
};
use meh_proto::thread::ThreadLayout;

async fn next_start_order(worker: &mut Worker) -> (u64, order::Start) {
    loop {
        let order = worker.next_order().await;
        let its = match order.what {
            What::Start(its) | What::StartInSandbox(order::StartInSandbox { start: its }) => {
                Some(its)
            }
            _ => None,
        };
        if let Some(its) = its {
            return (order.id, its);
        }
    }
}

#[tokio::test]
async fn start_thread_decides_is_coordinator_from_setting_and_project_kind() {
    let mut home = Home::new();
    let project = home.start.project;
    let caller = home.someone();

    home.start.id = ThreadId::made_at(10);
    home.start.is_coordinator = true;
    let first = tokio::spawn(start_thread(
        home.gateway.clone(),
        caller.clone(),
        home.start.clone(),
    ));
    let (order_id, sent) = next_start_order(&mut home.near).await;
    assert!(!sent.start.is_coordinator);
    home.near.answers(&home.gateway, order_id, &home.start.id);
    soon(first).await.unwrap().unwrap();

    home.gateway
        .set(Change::CoordinatorThreads { on: true })
        .unwrap();

    home.start.id = ThreadId::made_at(11);
    home.start.is_coordinator = false;
    let second = tokio::spawn(start_thread(
        home.gateway.clone(),
        caller.clone(),
        home.start.clone(),
    ));
    let (order_id, sent) = next_start_order(&mut home.near).await;
    assert!(sent.start.is_coordinator);
    home.near.answers(&home.gateway, order_id, &home.start.id);
    soon(second).await.unwrap().unwrap();

    let mut parent_summary = home.its();
    parent_summary.is_coordinator = true;
    home.near.reports(
        &home.gateway,
        Report::Thread {
            thread: home.start.id,
            project,
            summary: Box::new(parent_summary),
        },
    );

    let sub_id = ThreadId::made_at(12);
    let sub_start = StartThread {
        id: sub_id,
        parent: Some(home.start.id),
        is_coordinator: true,
        ..home.start.clone()
    };
    let sub = tokio::spawn(start_thread(
        home.gateway.clone(),
        caller.clone(),
        sub_start,
    ));
    let (order_id, sent) = next_start_order(&mut home.near).await;
    assert!(!sent.start.is_coordinator);
    home.near.answers(&home.gateway, order_id, &sub_id);
    soon(sub).await.unwrap().unwrap();

    let chat_project = ProjectId::made_at(20);
    let folder_project = ProjectId::made_at(21);
    home.bench
        .edits(|state| {
            state.projects.insert(
                chat_project,
                Project {
                    name: "Chats".into(),
                    is_for_chats: true,
                    ..Project::default()
                },
            );
            state.projects.insert(
                folder_project,
                Project {
                    name: "Notes".into(),
                    is_folder: true,
                    ..Project::default()
                },
            );
        })
        .unwrap();
    let mut info = home.gateway.index().workers[&home.near.id].clone();
    info.projects.has.insert(chat_project);
    info.projects.has.insert(folder_project);
    home.near.reports(&home.gateway, Report::Info { info });

    for (id_at, proj) in [(13, chat_project), (14, folder_project)] {
        let tid = ThreadId::made_at(id_at);
        let req = StartThread {
            id: tid,
            project: proj,
            parent: None,
            is_coordinator: true,
            ..home.start.clone()
        };
        let handle = tokio::spawn(start_thread(home.gateway.clone(), caller.clone(), req));
        let (order_id, sent) = next_start_order(&mut home.near).await;
        assert!(!sent.start.is_coordinator);
        home.near.answers(&home.gateway, order_id, &tid);
        soon(handle).await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn offline_starting_freezes_is_coordinator_across_setting_toggle() {
    let mut queue = Queue::before_any_thread();
    queue.home.start.may_wait = true;
    queue.home.start.message = Some(id(10));
    queue.home.is_off();
    queue
        .home
        .gateway
        .unlink(queue.home.far.id, queue.home.far.link);
    queue
        .home
        .gateway
        .set(Change::CoordinatorThreads { on: true })
        .unwrap();

    let who = queue.who(queue.phone);
    let started = soon(start_thread(
        queue.home.gateway.clone(),
        who,
        queue.home.start.clone(),
    ))
    .await
    .unwrap();
    assert_eq!(started.device, None);
    assert!(
        queue.home.gateway.index().starting[&queue.home.start.id]
            .start
            .is_coordinator
    );

    queue
        .home
        .gateway
        .set(Change::CoordinatorThreads { on: false })
        .unwrap();

    queue.home.near.comes_back(&queue.home.gateway);
    queue.home.says_hello(&queue.home.near, true);
    let (order_id, sent) = next_start_order(&mut queue.home.near).await;
    assert!(sent.start.is_coordinator);
    queue
        .home
        .near
        .answers(&queue.home.gateway, order_id, &queue.home.start.id);
}

#[tokio::test]
async fn placed_retry_freezes_is_coordinator_across_restart_and_setting_toggle() {
    let mut home = Home::new();
    home.gateway
        .set(Change::CoordinatorThreads { on: true })
        .unwrap();
    let caller = home.someone();

    let _lost = tokio::spawn(start_thread(
        home.gateway.clone(),
        caller.clone(),
        home.start.clone(),
    ));
    let (_, first_sent) = next_start_order(&mut home.near).await;
    assert!(first_sent.start.is_coordinator);

    home.restarts();
    home.says_hello(&home.near, true);
    home.gateway
        .set(Change::CoordinatorThreads { on: false })
        .unwrap();

    let retry = tokio::spawn(start_thread(
        home.gateway.clone(),
        caller,
        StartThread {
            is_coordinator: false,
            ..home.start.clone()
        },
    ));
    let (order_id, retry_sent) = next_start_order(&mut home.near).await;
    assert!(retry_sent.start.is_coordinator);
    home.near.answers(&home.gateway, order_id, &home.start.id);
    soon(retry).await.unwrap().unwrap();
}

#[tokio::test]
async fn for_agents_propagates_from_default_branch_only_for_same_project_coordinators() {
    let mut home = Home::new();
    let api = home.start.project;
    let web = ProjectId::made_at(2);
    home.bench
        .edits(|state| {
            state.projects.insert(
                web,
                Project {
                    name: "web".into(),
                    remote: Some("https://example.com/web.git".into()),
                    ..Project::default()
                },
            );
        })
        .unwrap();

    let coord_id = ThreadId::made_at(30);
    let plain_id = ThreadId::made_at(31);
    let mut coord_summary = home.its();
    coord_summary.is_coordinator = true;
    let plain_summary = home.its();
    home.near.reports(
        &home.gateway,
        Report::Thread {
            thread: coord_id,
            project: api,
            summary: Box::new(coord_summary),
        },
    );
    home.near.reports(
        &home.gateway,
        Report::Thread {
            thread: plain_id,
            project: api,
            summary: Box::new(plain_summary),
        },
    );

    let sub_far_id = ThreadId::made_at(32);
    let ask_coord_far = Ask::from(ask::Start {
        start: Box::new(StartThread {
            id: sub_far_id,
            on: Where::Computer { id: home.far.id },
            project: api,
            parent: Some(coord_id),
            is_coordinator: true,
            ..home.start.clone()
        }),
        from: None,
        parcel: None,
        from_default_branch: true,
    });
    let pending = tokio::spawn({
        let gateway = home.gateway.clone();
        let near = home.near.id;
        async move { for_agents::answers(&gateway, near, ask_coord_far).await }
    });
    let (order_id, sent) = next_start_order(&mut home.far).await;
    assert!(sent.from_default_branch);
    assert!(!sent.in_another_project);
    assert!(!sent.start.is_coordinator);
    assert!(sent.from.is_none());
    home.far.answers(&home.gateway, order_id, &sub_far_id);
    soon(pending).await.unwrap().unwrap();

    let sub_with_commits_id = ThreadId::made_at(33);
    let commits = Commits {
        branch: "feature".into(),
        commit: "abc".into(),
        bundle: Bytes(vec![1, 2, 3]),
    };
    let ask_with_commits = Ask::from(ask::Start {
        start: Box::new(StartThread {
            id: sub_with_commits_id,
            on: Where::Computer { id: home.far.id },
            project: api,
            parent: Some(coord_id),
            is_coordinator: false,
            ..home.start.clone()
        }),
        from: Some(commits.clone()),
        parcel: None,
        from_default_branch: false,
    });
    let pending = tokio::spawn({
        let gateway = home.gateway.clone();
        let near = home.near.id;
        async move { for_agents::answers(&gateway, near, ask_with_commits).await }
    });
    let (order_id, sent) = next_start_order(&mut home.far).await;
    assert!(!sent.from_default_branch);
    assert_eq!(sent.from, Some(commits));
    home.far
        .answers(&home.gateway, order_id, &sub_with_commits_id);
    soon(pending).await.unwrap().unwrap();

    let sub_other_project_id = ThreadId::made_at(34);
    let ask_other_project = Ask::from(ask::Start {
        start: Box::new(StartThread {
            id: sub_other_project_id,
            on: Where::Computer { id: home.near.id },
            project: web,
            parent: Some(coord_id),
            is_coordinator: false,
            ..home.start.clone()
        }),
        from: None,
        parcel: None,
        from_default_branch: true,
    });
    let pending = tokio::spawn({
        let gateway = home.gateway.clone();
        let near = home.near.id;
        async move { for_agents::answers(&gateway, near, ask_other_project).await }
    });
    let (order_id, sent) = next_start_order(&mut home.near).await;
    assert!(!sent.from_default_branch);
    assert!(sent.in_another_project);
    home.near
        .answers(&home.gateway, order_id, &sub_other_project_id);
    soon(pending).await.unwrap().unwrap();

    let sub_plain_local_id = ThreadId::made_at(35);
    let ask_plain_local = Ask::from(ask::Start {
        start: Box::new(StartThread {
            id: sub_plain_local_id,
            on: Where::Computer { id: home.near.id },
            project: api,
            parent: Some(plain_id),
            is_coordinator: false,
            ..home.start.clone()
        }),
        from: None,
        parcel: None,
        from_default_branch: true,
    });
    let pending = tokio::spawn({
        let gateway = home.gateway.clone();
        let near = home.near.id;
        async move { for_agents::answers(&gateway, near, ask_plain_local).await }
    });
    let (order_id, sent) = next_start_order(&mut home.near).await;
    assert!(!sent.from_default_branch);
    home.near
        .answers(&home.gateway, order_id, &sub_plain_local_id);
    soon(pending).await.unwrap().unwrap();

    let sub_plain_far_id = ThreadId::made_at(36);
    let ask_plain_far = Ask::from(ask::Start {
        start: Box::new(StartThread {
            id: sub_plain_far_id,
            on: Where::Computer { id: home.far.id },
            project: api,
            parent: Some(plain_id),
            is_coordinator: false,
            ..home.start.clone()
        }),
        from: None,
        parcel: None,
        from_default_branch: true,
    });
    let refused = soon(for_agents::answers(
        &home.gateway,
        home.near.id,
        ask_plain_far,
    ))
    .await
    .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "a thread on another device needs its parent's commits"
    );
}

#[test]
fn worker_rereport_does_not_churn_on_computed_display() {
    let home = Home::new();
    let coord_id = ThreadId::made_at(40);
    let mut summary = home.its();
    summary.is_coordinator = true;
    home.near.reports(
        &home.gateway,
        Report::Thread {
            thread: coord_id,
            project: home.start.project,
            summary: Box::new(summary.clone()),
        },
    );
    assert_eq!(
        home.gateway.index().threads[&coord_id].display.layout,
        ThreadLayout::Coordinator
    );

    let re_reported = Listed::new(home.near.id, home.start.project, summary);
    assert_eq!(re_reported.display.layout, ThreadLayout::Full);
    let diff = home
        .gateway
        .with(|core| threads::whats_new(&core.view(), coord_id, re_reported));
    assert!(diff.is_none());
}
