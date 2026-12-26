use meh_link::api::{Index, Listed, ancestors};
use meh_proto::{
    id::ThreadId,
    thread::{ChildBlocker, ChildBlockerReason, Does, ThreadDisplay, ThreadLayout},
};
use std::collections::BTreeMap;

pub fn is_active_coordinator(listed: &Listed) -> bool {
    listed.summary.is_coordinator && listed.summary.archived.is_none()
}

pub fn is_blocking_approval(listed: &Listed) -> bool {
    listed.summary.question.is_some() && listed.summary.is_blocked()
}

pub fn is_unanswered_question(listed: &Listed, parent: Option<&Listed>) -> bool {
    listed.summary.archived.is_none()
        && listed.summary.question.is_some()
        && parent.is_some_and(|parent| {
            !is_active_coordinator(parent)
                && !parent.status.moves()
                && parent.status.does != Does::Waits
        })
}

fn is_active_descendant(listed: &Listed) -> bool {
    listed.summary.archived.is_none()
        && (listed.status.moves()
            || matches!(
                listed.status.does,
                Does::Waits | Does::Starting | Does::InLine | Does::Background
            ))
}

fn child_blocker(
    thread_id: ThreadId,
    listed: &Listed,
    parent: Option<&Listed>,
) -> Option<ChildBlocker> {
    let summary = &listed.summary;
    if summary.archived.is_some() {
        return None;
    }
    if let Some(sign_in) = &summary.sign_in {
        return Some(ChildBlocker {
            thread_id,
            title: summary.title.clone(),
            reason: ChildBlockerReason::SignIn,
            detail: sign_in.clone(),
        });
    }
    if let Some(secret) = &summary.secret {
        return Some(ChildBlocker {
            thread_id,
            title: summary.title.clone(),
            reason: ChildBlockerReason::Secret,
            detail: secret.name.clone(),
        });
    }
    if is_blocking_approval(listed) || is_unanswered_question(listed, parent) {
        let detail = if !summary.asked.is_empty() {
            summary.asked.clone()
        } else {
            summary.said.clone().unwrap_or_default()
        };
        return Some(ChildBlocker {
            thread_id,
            title: summary.title.clone(),
            reason: ChildBlockerReason::Approval,
            detail,
        });
    }
    None
}

pub fn recompute(index: &mut Index) -> Vec<ThreadId> {
    let has_coordinator_state = index.threads.values().any(|listed| {
        listed.summary.is_coordinator
            || listed.display.hidden_in_sidebar
            || !listed.display.is_default()
    });
    if !has_coordinator_state {
        return Vec::new();
    }

    let mut displays: BTreeMap<ThreadId, ThreadDisplay> = index
        .threads
        .iter()
        .map(|(&thread_id, listed)| {
            let layout = match listed.summary.is_coordinator {
                true => ThreadLayout::Coordinator,
                false => ThreadLayout::Full,
            };
            (
                thread_id,
                ThreadDisplay {
                    layout,
                    hidden_in_sidebar: false,
                    working_count: 0,
                    child_blockers: Vec::new(),
                },
            )
        })
        .collect();

    let parent_of = |thread_id: ThreadId| -> Option<ThreadId> {
        index
            .threads
            .get(&thread_id)
            .map(|listed| listed.summary.parent)
            .unwrap_or_else(|| {
                index
                    .starting
                    .get(&thread_id)
                    .and_then(|starting| starting.start.parent)
            })
    };

    for (&thread_id, listed) in &index.threads {
        let active_coordinators: Vec<ThreadId> = ancestors(thread_id, parent_of)
            .filter(|ancestor| {
                index
                    .threads
                    .get(ancestor)
                    .is_some_and(is_active_coordinator)
            })
            .collect();
        if active_coordinators.is_empty() {
            continue;
        }
        if let Some(display) = displays.get_mut(&thread_id) {
            display.hidden_in_sidebar = true;
        }
        let is_active = is_active_descendant(listed);
        let direct_parent = listed
            .summary
            .parent
            .and_then(|parent_id| index.threads.get(&parent_id));
        let blocker = child_blocker(thread_id, listed, direct_parent);
        for coordinator_id in active_coordinators {
            let Some(display) = displays.get_mut(&coordinator_id) else {
                continue;
            };
            if is_active {
                display.working_count = display.working_count.saturating_add(1);
            }
            if let Some(blocker) = &blocker {
                display.child_blockers.push(blocker.clone());
            }
        }
    }

    for &starting_id in index.starting.keys() {
        if index.threads.contains_key(&starting_id) {
            continue;
        }
        let active_coordinators: Vec<ThreadId> = ancestors(starting_id, parent_of)
            .filter(|ancestor| {
                index
                    .threads
                    .get(ancestor)
                    .is_some_and(is_active_coordinator)
            })
            .collect();
        for coordinator_id in active_coordinators {
            if let Some(display) = displays.get_mut(&coordinator_id) {
                display.working_count = display.working_count.saturating_add(1);
            }
        }
    }

    let mut changed = Vec::new();
    for (thread_id, mut display) in displays {
        display
            .child_blockers
            .sort_by_key(|blocker| blocker.thread_id);
        if let Some(listed) = index.threads.get_mut(&thread_id)
            && listed.display != display
        {
            listed.display = display;
            changed.push(thread_id);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::{
        base::board::{Board, Heard},
        bench::summary,
    };
    use meh_link::{
        api::{News, StartThread, Starting, WorkerInfo},
        shared::Where,
    };
    use meh_proto::{
        event::{Archived, Event, EventKind, ModelChoice, SecretRequest, TurnEnd, Usage},
        id::{DeviceId, ProfileId, ProjectId, QuestionId, SecretRequestId},
        thread::Summary,
    };
    use tokio::sync::broadcast;

    fn worker() -> DeviceId {
        DeviceId::made_at(1)
    }

    fn project() -> ProjectId {
        ProjectId::made_at(1)
    }

    fn profile() -> ProfileId {
        ProfileId::made_at(1)
    }

    fn online_worker() -> WorkerInfo {
        WorkerInfo {
            online: true,
            ..WorkerInfo::default()
        }
    }

    fn make_listed(thread_id: ThreadId, change: impl FnOnce(&mut Summary)) -> Listed {
        let mut its = summary(profile());
        change(&mut its);
        let info = online_worker();
        Listed::new(worker(), project(), its).on(thread_id, Some(&info))
    }

    fn apply_event(summary: &mut Summary, kind: EventKind) {
        let event = Event {
            seq: summary.seq + 1,
            at_ms: summary.seq * 10 + 10,
            kind,
        };
        summary.apply(&event).unwrap();
    }

    fn drain(news: &mut broadcast::Receiver<Heard>) -> Vec<News> {
        std::iter::from_fn(|| news.try_recv().ok())
            .map(|(_, item)| item)
            .collect()
    }

    fn make_starting(id: ThreadId, parent: Option<ThreadId>) -> Starting {
        Starting {
            start: StartThread {
                id,
                on: Where::Anywhere,
                project: project(),
                profile: profile(),
                choice: ModelChoice {
                    model: "m".into(),
                    effort: None,
                },
                content: vec![],
                parent,
                sender: None,
                title: None,
                notes: Default::default(),
                message: None,
                may_wait: true,
                habitat: None,
                is_coordinator: false,
            },
            at_ms: 1,
            on: None,
            sent: None,
            has_begun: false,
        }
    }

    #[test]
    fn board_new_sets_flag_and_recomputes_stale_display() {
        let [coord, child, grandchild] = [1, 2, 3].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());

        let mut coord_listed = make_listed(coord, |s| s.is_coordinator = true);
        coord_listed.display = ThreadDisplay {
            layout: ThreadLayout::Full,
            hidden_in_sidebar: true,
            working_count: 99,
            child_blockers: vec![],
        };
        let child_listed = make_listed(child, |s| {
            s.parent = Some(coord);
            apply_event(s, EventKind::TurnStarted);
        });
        let grandchild_listed = make_listed(grandchild, |s| {
            s.parent = Some(child);
            apply_event(s, EventKind::TurnStarted);
        });
        index.threads.insert(coord, coord_listed);
        index.threads.insert(child, child_listed);
        index.threads.insert(grandchild, grandchild_listed);

        let board = Board::new(index);
        assert!(board.supports_coordinator_setting);
        assert_eq!(
            board.threads[&coord].display,
            ThreadDisplay {
                layout: ThreadLayout::Coordinator,
                hidden_in_sidebar: false,
                working_count: 2,
                child_blockers: vec![],
            }
        );
        assert!(board.threads[&child].display.hidden_in_sidebar);
        assert_eq!(board.threads[&child].display.layout, ThreadLayout::Full);
        assert!(board.threads[&grandchild].display.hidden_in_sidebar);
    }

    #[test]
    fn batch_finish_drops_working_count_cleanly_and_counts_starting_descendants() {
        let [coord, child_a, child_b, starting_direct, starting_nested] =
            [1, 2, 3, 4, 5].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);
        let (mut client_index, mut news) = board.follow();

        let coord_listed = make_listed(coord, |s| s.is_coordinator = true);
        let running = |id, parent| {
            make_listed(id, |s| {
                s.parent = Some(parent);
                apply_event(s, EventKind::TurnStarted);
            })
        };
        board.show_all(vec![
            News::Thread {
                thread: coord,
                listed: Box::new(coord_listed),
            },
            News::Thread {
                thread: child_a,
                listed: Box::new(running(child_a, coord)),
            },
            News::Thread {
                thread: child_b,
                listed: Box::new(running(child_b, coord)),
            },
        ]);
        for item in drain(&mut news) {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());
        assert_eq!(board.threads[&coord].display.working_count, 2);
        assert!(board.threads[&child_a].display.hidden_in_sidebar);
        assert!(board.threads[&child_b].display.hidden_in_sidebar);

        let finished = |id, parent| {
            make_listed(id, |s| {
                s.parent = Some(parent);
                apply_event(s, EventKind::TurnStarted);
                apply_event(
                    s,
                    EventKind::turn_finished(TurnEnd::Finished, Usage::default()),
                );
            })
        };
        board.show_all(vec![
            News::Thread {
                thread: child_a,
                listed: Box::new(finished(child_a, coord)),
            },
            News::Thread {
                thread: child_b,
                listed: Box::new(finished(child_b, coord)),
            },
        ]);
        let batch_news = drain(&mut news);
        let coord_updates: Vec<u32> = batch_news
            .iter()
            .filter_map(|item| match item {
                News::Thread { thread, listed } if *thread == coord => {
                    Some(listed.display.working_count)
                }
                _ => None,
            })
            .collect();
        assert_eq!(coord_updates, vec![0]);
        for item in batch_news {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());

        board.show_all(vec![
            News::Starting {
                thread: starting_direct,
                starting: Some(Box::new(make_starting(starting_direct, Some(coord)))),
            },
            News::Starting {
                thread: starting_nested,
                starting: Some(Box::new(make_starting(starting_nested, Some(child_a)))),
            },
        ]);
        for item in drain(&mut news) {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());
        assert_eq!(board.threads[&coord].display.working_count, 2);

        board.show(News::Thread {
            thread: starting_direct,
            listed: Box::new(running(starting_direct, coord)),
        });
        assert_eq!(board.threads[&coord].display.working_count, 2);

        board.show(News::Starting {
            thread: starting_nested,
            starting: None,
        });
        assert_eq!(board.threads[&coord].display.working_count, 1);
    }

    #[test]
    fn archiving_or_deleting_coordinator_resurfaces_descendants() {
        let [coord, child, grandchild] = [1, 2, 3].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);
        let (mut client_index, mut news) = board.follow();

        board.show_all(vec![
            News::Thread {
                thread: coord,
                listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
            },
            News::Thread {
                thread: child,
                listed: Box::new(make_listed(child, |s| s.parent = Some(coord))),
            },
            News::Thread {
                thread: grandchild,
                listed: Box::new(make_listed(grandchild, |s| s.parent = Some(child))),
            },
        ]);
        for item in drain(&mut news) {
            client_index.apply(item);
        }
        assert!(board.threads[&child].display.hidden_in_sidebar);
        assert!(board.threads[&grandchild].display.hidden_in_sidebar);

        board.show(News::Thread {
            thread: coord,
            listed: Box::new(make_listed(coord, |s| {
                s.is_coordinator = true;
                s.archived = Some(Archived::ByHand);
                s.archived_at_ms = Some(100);
            })),
        });
        for item in drain(&mut news) {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());
        assert_eq!(
            board.threads[&coord].display.layout,
            ThreadLayout::Coordinator
        );
        assert!(!board.threads[&child].display.hidden_in_sidebar);
        assert!(!board.threads[&grandchild].display.hidden_in_sidebar);

        board.show(News::Thread {
            thread: coord,
            listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
        });
        assert!(board.threads[&child].display.hidden_in_sidebar);
        assert!(board.threads[&grandchild].display.hidden_in_sidebar);

        board.show(News::ThreadGone { thread: coord });
        for item in drain(&mut news) {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());
        assert!(!board.threads[&child].display.hidden_in_sidebar);
        assert!(!board.threads[&grandchild].display.hidden_in_sidebar);
    }

    #[test]
    fn child_blockers_track_person_only_blockers_and_clear_when_resolved() {
        let [
            coord,
            sign_in_child,
            secret_child,
            approval_child,
            question_child,
        ] = [1, 10, 20, 30, 40].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);

        let sign_in_listed = make_listed(sign_in_child, |s| {
            s.title = "Deploy".into();
            s.parent = Some(coord);
            apply_event(
                s,
                EventKind::SignInNeeded {
                    text: "Sign in to GitHub".into(),
                    told: false,
                },
            );
        });
        let secret_listed = make_listed(secret_child, |s| {
            s.title = "Publish".into();
            s.parent = Some(coord);
            apply_event(
                s,
                EventKind::SecretAsked(SecretRequest {
                    id: SecretRequestId::made_at(1),
                    name: "NPM_TOKEN".into(),
                    why: "publish package".into(),
                    minutes: 60,
                }),
            );
        });
        let approval_listed = make_listed(approval_child, |s| {
            s.title = "Migrate".into();
            s.parent = Some(sign_in_child);
            apply_event(s, EventKind::TurnStarted);
            apply_event(
                s,
                EventKind::Asked {
                    id: QuestionId::made_at(1),
                    question: "Allow running migration?".into(),
                    choices: vec![],
                    pick: None,
                    blocks: true,
                    offer: None,
                },
            );
        });
        let question_listed = make_listed(question_child, |s| {
            s.title = "Clarify".into();
            s.parent = Some(coord);
            apply_event(s, EventKind::TurnStarted);
            apply_event(
                s,
                EventKind::Asked {
                    id: QuestionId::made_at(2),
                    question: "Which port?".into(),
                    choices: vec![],
                    pick: None,
                    blocks: false,
                    offer: None,
                },
            );
            apply_event(
                s,
                EventKind::turn_finished(TurnEnd::Finished, Usage::default()),
            );
        });

        board.show_all(vec![
            News::Thread {
                thread: coord,
                listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
            },
            News::Thread {
                thread: approval_child,
                listed: Box::new(approval_listed),
            },
            News::Thread {
                thread: secret_child,
                listed: Box::new(secret_listed),
            },
            News::Thread {
                thread: sign_in_child,
                listed: Box::new(sign_in_listed),
            },
            News::Thread {
                thread: question_child,
                listed: Box::new(question_listed),
            },
        ]);

        assert_eq!(
            board.threads[&coord].display.child_blockers,
            vec![
                ChildBlocker {
                    thread_id: sign_in_child,
                    title: "Deploy".into(),
                    reason: ChildBlockerReason::SignIn,
                    detail: "Sign in to GitHub".into(),
                },
                ChildBlocker {
                    thread_id: secret_child,
                    title: "Publish".into(),
                    reason: ChildBlockerReason::Secret,
                    detail: "NPM_TOKEN".into(),
                },
                ChildBlocker {
                    thread_id: approval_child,
                    title: "Migrate".into(),
                    reason: ChildBlockerReason::Approval,
                    detail: "Allow running migration?".into(),
                },
            ]
        );

        let cleared = |id, parent| {
            make_listed(id, |s| {
                s.parent = Some(parent);
                apply_event(s, EventKind::TurnStarted);
                apply_event(
                    s,
                    EventKind::turn_finished(TurnEnd::Finished, Usage::default()),
                );
            })
        };
        board.show_all(vec![
            News::Thread {
                thread: sign_in_child,
                listed: Box::new(cleared(sign_in_child, coord)),
            },
            News::Thread {
                thread: secret_child,
                listed: Box::new(cleared(secret_child, coord)),
            },
            News::Thread {
                thread: approval_child,
                listed: Box::new(cleared(approval_child, sign_in_child)),
            },
        ]);
        assert!(board.threads[&coord].display.child_blockers.is_empty());
    }

    #[test]
    fn recompute_handles_cyclic_parents_without_looping() {
        let [a, b] = [1, 2].map(ThreadId::made_at);
        let mut index = Index::default();
        index.threads.insert(
            a,
            make_listed(a, |s| {
                s.is_coordinator = true;
                s.parent = Some(b);
            }),
        );
        index.threads.insert(
            b,
            make_listed(b, |s| {
                s.parent = Some(a);
            }),
        );
        let board = Board::new(index);
        assert_eq!(board.threads[&a].display.layout, ThreadLayout::Coordinator);
        assert!(board.threads[&b].display.hidden_in_sidebar);
    }

    #[test]
    fn blocking_approval_with_background_task_still_surfaces_as_child_blocker() {
        use meh_proto::event::BackgroundTask;

        let [coord, child] = [1, 2].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);

        let child_listed = make_listed(child, |s| {
            s.title = "Deploy".into();
            s.parent = Some(coord);
            apply_event(s, EventKind::TurnStarted);
            apply_event(
                s,
                EventKind::Background {
                    tasks: vec![BackgroundTask {
                        id: "bg1".into(),
                        subject: "cargo watch".into(),
                        since_ms: Some(10),
                        is_left: false,
                        helper: None,
                    }],
                },
            );
            apply_event(
                s,
                EventKind::Asked {
                    id: QuestionId::made_at(1),
                    question: "Allow running deploy script?".into(),
                    choices: vec![],
                    pick: None,
                    blocks: true,
                    offer: None,
                },
            );
        });
        assert_eq!(child_listed.status.does, Does::Turn);
        assert!(child_listed.summary.is_blocked());

        board.show_all(vec![
            News::Thread {
                thread: coord,
                listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
            },
            News::Thread {
                thread: child,
                listed: Box::new(child_listed),
            },
        ]);

        assert_eq!(
            board.threads[&coord].display.child_blockers,
            vec![ChildBlocker {
                thread_id: child,
                title: "Deploy".into(),
                reason: ChildBlockerReason::Approval,
                detail: "Allow running deploy script?".into(),
            }]
        );
    }

    #[test]
    fn hidden_grandchild_question_surfaces_when_direct_parent_is_idle() {
        use meh_proto::{
            event::{Awaited, Wait},
            id::WaitId,
        };

        let [coord, child, grandchild] = [1, 2, 3].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);

        let grandchild_listed = make_listed(grandchild, |s| {
            s.title = "Nested".into();
            s.parent = Some(child);
            apply_event(s, EventKind::TurnStarted);
            apply_event(
                s,
                EventKind::Asked {
                    id: QuestionId::made_at(5),
                    question: "Which endpoint?".into(),
                    choices: vec![],
                    pick: None,
                    blocks: false,
                    offer: None,
                },
            );
            apply_event(
                s,
                EventKind::turn_finished(TurnEnd::Finished, Usage::default()),
            );
        });

        let running_child = make_listed(child, |s| {
            s.parent = Some(coord);
            apply_event(s, EventKind::TurnStarted);
        });

        board.show_all(vec![
            News::Thread {
                thread: coord,
                listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
            },
            News::Thread {
                thread: child,
                listed: Box::new(running_child),
            },
            News::Thread {
                thread: grandchild,
                listed: Box::new(grandchild_listed),
            },
        ]);
        assert!(board.threads[&coord].display.child_blockers.is_empty());

        let waiting_child = make_listed(child, |s| {
            s.parent = Some(coord);
            apply_event(
                s,
                EventKind::Waiting(Wait {
                    id: WaitId::made_at(1),
                    what: Awaited::Threads {
                        threads: vec![grandchild],
                    },
                    text: "Waiting".into(),
                    until_ms: 999999,
                }),
            );
        });
        board.show(News::Thread {
            thread: child,
            listed: Box::new(waiting_child),
        });
        assert!(board.threads[&coord].display.child_blockers.is_empty());

        let idle_child = make_listed(child, |s| {
            s.parent = Some(coord);
            apply_event(s, EventKind::TurnStarted);
            apply_event(
                s,
                EventKind::turn_finished(TurnEnd::Finished, Usage::default()),
            );
        });
        board.show(News::Thread {
            thread: child,
            listed: Box::new(idle_child),
        });
        assert_eq!(
            board.threads[&coord].display.child_blockers,
            vec![ChildBlocker {
                thread_id: grandchild,
                title: "Nested".into(),
                reason: ChildBlockerReason::Approval,
                detail: "Which endpoint?".into(),
            }]
        );
    }

    #[test]
    fn board_show_broadcasts_computed_display_without_default_flash() {
        let [coord, child] = [1, 2].map(ThreadId::made_at);
        let mut index = Index::default();
        index.workers.insert(worker(), online_worker());
        let mut board = Board::new(index);
        let (mut client_index, mut news) = board.follow();

        board.show(News::Thread {
            thread: coord,
            listed: Box::new(make_listed(coord, |s| s.is_coordinator = true)),
        });
        let coord_events = drain(&mut news);
        let coord_displays: Vec<_> = coord_events
            .iter()
            .filter_map(|item| match item {
                News::Thread { thread, listed } if *thread == coord => Some(listed.display.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(coord_displays.len(), 1);
        assert_eq!(coord_displays[0].layout, ThreadLayout::Coordinator);
        for item in coord_events {
            client_index.apply(item);
        }

        board.show(News::Thread {
            thread: child,
            listed: Box::new(make_listed(child, |s| {
                s.parent = Some(coord);
                apply_event(s, EventKind::TurnStarted);
            })),
        });
        let child_events = drain(&mut news);
        let child_displays: Vec<_> = child_events
            .iter()
            .filter_map(|item| match item {
                News::Thread { thread, listed } if *thread == child => Some(listed.display.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(child_displays.len(), 1);
        assert!(child_displays[0].hidden_in_sidebar);
        for item in child_events {
            client_index.apply(item);
        }
        assert_eq!(client_index, board.for_apps());
    }
}
