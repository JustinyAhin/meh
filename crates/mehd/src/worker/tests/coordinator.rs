use super::*;
use meh_link::api::Finished;
use meh_proto::event::ReplyTarget;
use meh_thread::{ANSWER_RETRY_PROMPT, SubthreadSummary};

impl Bench {
    async fn coordinator_thread(&self, text: &str) -> ThreadId {
        let new = NewThread {
            is_coordinator: true,
            device: Some(DeviceId::made_at(1)),
            ..self.new_thread(text)
        };
        self.worker.create(new).await.unwrap()
    }

    fn turn_finished_events(&self, thread: ThreadId) -> Vec<(bool, bool)> {
        self.worker
            .after(thread, 0, 1000)
            .unwrap()
            .into_iter()
            .filter_map(|event| match event.kind {
                EventKind::TurnFinished {
                    nothing_for_you,
                    answer_pending,
                    ..
                } => Some((nothing_for_you, answer_pending)),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn coordinator_creation_persists_is_coordinator_across_restart() {
    let mut bench = Bench::new();
    let thread = bench.coordinator_thread("Help me coordinate").await;
    bench.started().await;
    assert!(bench.worker.summary(thread).unwrap().is_coordinator);
    assert!(bench.worker.is_coordinator(thread));

    let created = bench
        .worker
        .after(thread, 0, 10)
        .unwrap()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::Created { is_coordinator, .. } => Some(is_coordinator),
            _ => None,
        });
    assert_eq!(created, Some(true));

    bench.finish().await;
    bench.restart();
    assert!(bench.worker.summary(thread).unwrap().is_coordinator);
}

#[tokio::test]
async fn subthread_completion_wakes_idle_coordinator_and_emits_answering() {
    let mut bench = Bench::new();
    let req_id = MessageId::made_at(100);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_id),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Fix auth token refresh")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let req_seq = bench
        .worker
        .after(coordinator, 0, 100)
        .unwrap()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::UserMessage { id, .. } if id == req_id => Some(event.seq),
            _ => None,
        })
        .unwrap();

    let child = ThreadId::made_at(500);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child,
                title: "Auth fix".into(),
                files: vec![],
                prompt: Some("Investigate token refresh".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(101),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(bench.turn_finished_events(coordinator), [(false, true)]);
    assert!(!bench.worker.summary(coordinator).unwrap().is_unread());
    assert_eq!(bench.fake.heard().len(), 1);

    bench
        .worker
        .put_news(
            Finished {
                thread: child,
                parent: coordinator,
                title: "Auth fix".into(),
                summary: "Fixed refresh race.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(5),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    bench.started().await;

    let answer_id = MessageId::made_at(102);
    bench.fake.say(EventKind::AgentMessage {
        id: answer_id,
        content: vec![Block::text("The auth refresh race is fixed.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    let answering_pos = log
        .iter()
        .position(|event| matches!(event.kind, EventKind::Answering { .. }))
        .expect("Answering event should be emitted");
    let answer_pos = log
        .iter()
        .position(|event| {
            matches!(
                &event.kind,
                EventKind::AgentMessage { id, .. } if *id == answer_id
            )
        })
        .unwrap();
    assert!(answering_pos < answer_pos);

    let EventKind::Answering { messages } = &log[answering_pos].kind else {
        unreachable!()
    };
    assert_eq!(
        messages,
        &[ReplyTarget {
            message_id: req_id,
            message_seq: req_seq,
            excerpt: "Fix auth token refresh".into(),
        }]
    );
    assert_eq!(
        bench.turn_finished_events(coordinator),
        [(false, true), (false, false)]
    );
    assert!(bench.worker.summary(coordinator).unwrap().is_unread());
}

#[tokio::test]
async fn silence_enforcement_allows_dispatched_and_retries_once_then_falls_back() {
    let mut bench = Bench::new();
    let req_a = MessageId::made_at(200);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_a),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Investigate billing latency")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let child_a = ThreadId::made_at(501);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child_a,
                title: "Billing latency".into(),
                files: vec![],
                prompt: Some("Profile billing queries".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(201),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(bench.turn_finished_events(coordinator), [(false, true)]);
    assert!(!bench.worker.summary(coordinator).unwrap().is_unread());

    bench
        .say_as_a_person(coordinator, "What version of Rust do we use?")
        .await;
    bench.started().await;

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(202),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.started().await;

    let heard = bench.fake.heard();
    let retry_prompt = heard.last().unwrap();
    assert!(retry_prompt.contains(ANSWER_RETRY_PROMPT), "{retry_prompt}");
    assert!(!retry_prompt.contains(NOBODY_ASKED), "{retry_prompt}");
    assert_eq!(bench.worker.local(coordinator).unwrap().wakes, 0);

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(203),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    let fallback_notes: Vec<_> = log
        .iter()
        .filter(|event| {
            matches!(
                &event.kind,
                EventKind::Note {
                    text,
                    waits_for_you: false,
                    is_failure: true,
                } if text == "The coordinator ended without answering."
            )
        })
        .collect();
    assert_eq!(fallback_notes.len(), 1);
    assert_eq!(
        bench.turn_finished_events(coordinator),
        [(false, true), (false, true), (false, false)]
    );
    assert!(bench.worker.summary(coordinator).unwrap().is_unread());
    assert_eq!(bench.fake.heard().len(), 3);
    assert_eq!(
        bench.worker.local(coordinator).unwrap().active_request,
        None
    );
}

#[tokio::test]
async fn subthread_context_injection_and_fallback_when_lookup_unavailable() {
    let mut bench = Bench::new();
    let child_id = ThreadId::made_at(601);
    let lookup_enabled = Arc::new(AtomicBool::new(true));
    let flag = lookup_enabled.clone();
    bench
        .worker
        .set_subthread_lookup(Arc::new(move |_thread, _project| {
            let enabled = flag.load(Ordering::SeqCst);
            Box::pin(async move {
                if !enabled {
                    return None;
                }
                Some(SubthreadLookupResult {
                    summaries: vec![SubthreadSummary {
                        thread_id: child_id,
                        title: "Add caching".into(),
                        state: "running".into(),
                        pr: Some("#42 open".into()),
                        last_prompt: None,
                        is_active: true,
                        has_open_pr: true,
                        last_active_ms: 500,
                    }],
                    is_complete: true,
                })
            })
        }));

    let coordinator = bench.coordinator_thread("Start caching work").await;
    bench.started().await;
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child_id,
                title: "Add caching".into(),
                files: vec![],
                prompt: Some("Cache API responses in memory".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(301),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench
        .say_as_a_person(coordinator, "Also invalidate on write")
        .await;
    bench.started().await;
    let heard_live = bench.fake.heard().pop().unwrap();
    assert!(heard_live.contains("Your threads:"), "{heard_live}");
    assert!(heard_live.contains("Add caching"), "{heard_live}");
    assert!(heard_live.contains("#42 open"), "{heard_live}");
    assert!(
        heard_live.contains("Cache API responses in memory"),
        "{heard_live}"
    );

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(302),
        content: vec![Block::text("Noted.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    lookup_enabled.store(false, Ordering::SeqCst);
    bench.say_as_a_person(coordinator, "Any updates?").await;
    bench.started().await;
    let heard_fallback = bench.fake.heard().pop().unwrap();
    assert!(heard_fallback.contains("Your threads:"), "{heard_fallback}");
    assert!(
        heard_fallback.contains("live status temporarily unavailable"),
        "{heard_fallback}"
    );
    assert!(
        heard_fallback.contains("Cache API responses in memory"),
        "{heard_fallback}"
    );
}

#[tokio::test]
async fn note_dispatched_and_wait_allow_silent_coordinator_turn() {
    let mut bench = Bench::new();
    let coordinator = bench.coordinator_thread("Answer subthread").await;
    bench.started().await;

    bench
        .worker
        .note_dispatched(coordinator, None)
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(401),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(bench.turn_finished_events(coordinator), [(false, true)]);
    assert_eq!(bench.fake.heard().len(), 1);

    bench.say_as_a_person(coordinator, "Wait for CI").await;
    bench.started().await;
    bench
        .worker
        .wait(
            coordinator,
            Wait {
                id: WaitId::made_at(402),
                what: Awaited::Time,
                text: "5 minutes".into(),
                until_ms: u64::MAX,
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(403),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(
        bench.turn_finished_events(coordinator),
        [(false, true), (false, true)]
    );
    assert_eq!(bench.fake.heard().len(), 2);
}

#[tokio::test]
async fn subthread_wakeup_never_appends_nobody_asked_and_retries_silence() {
    let mut bench = Bench::new();
    let req_id = MessageId::made_at(500);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_id),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Run integration suite")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let child = ThreadId::made_at(501);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child,
                title: "Suite".into(),
                files: vec![],
                prompt: Some("Run tests".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(502),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench
        .worker
        .put_news(
            Finished {
                thread: child,
                parent: coordinator,
                title: "Suite".into(),
                summary: "All 12 tests passed.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(3),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    bench.started().await;

    let wakeup_prompt = bench.fake.heard().pop().unwrap();
    assert!(!wakeup_prompt.contains(NOBODY_ASKED), "{wakeup_prompt}");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(503),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.started().await;

    let retry_prompt = bench.fake.heard().pop().unwrap();
    assert!(retry_prompt.contains(ANSWER_RETRY_PROMPT), "{retry_prompt}");
    assert!(!retry_prompt.contains(NOBODY_ASKED), "{retry_prompt}");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(504),
        content: vec![Block::text("All 12 integration tests passed.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(
        bench.turn_finished_events(coordinator),
        [(false, true), (false, true), (false, false)]
    );
    assert_eq!(
        bench.worker.local(coordinator).unwrap().active_request,
        None
    );
    assert!(bench.worker.summary(coordinator).unwrap().is_unread());
}

#[tokio::test]
async fn allowed_pending_clears_retry_count_and_answered_clears_active_request() {
    let mut bench = Bench::new();
    let req_id = MessageId::made_at(510);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_id),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Refactor parser")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(511),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.started().await;
    assert_eq!(
        bench
            .worker
            .local(coordinator)
            .unwrap()
            .coordinator
            .retry_count(req_id),
        1
    );

    let child = ThreadId::made_at(512);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child,
                title: "Parser".into(),
                files: vec![],
                prompt: Some("Refactor parser".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(513),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(
        bench
            .worker
            .local(coordinator)
            .unwrap()
            .coordinator
            .retry_count(req_id),
        0
    );

    bench
        .worker
        .put_news(
            Finished {
                thread: child,
                parent: coordinator,
                title: "Parser".into(),
                summary: "Refactored cleanly.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(4),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    bench.started().await;

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(514),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.started().await;

    let retry_prompt = bench.fake.heard().pop().unwrap();
    assert!(retry_prompt.contains(ANSWER_RETRY_PROMPT), "{retry_prompt}");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(515),
        content: vec![Block::text("Parser refactor is complete.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(
        bench.worker.local(coordinator).unwrap().active_request,
        None
    );
    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    assert!(!log.iter().any(|event| matches!(
        event.kind,
        EventKind::Note {
            is_failure: true,
            ..
        }
    )));
}

#[tokio::test]
async fn thread_told_to_unrelated_thread_does_not_allow_silence() {
    let mut bench = Bench::new();
    let coordinator = bench.coordinator_thread("Ping another thread").await;
    bench.started().await;

    let unrelated = ThreadId::made_at(520);
    bench
        .worker
        .record_tool_dispatch(
            coordinator,
            EventKind::ThreadTold {
                thread: unrelated,
                title: "Unrelated".into(),
                message: "FYI".into(),
                files: vec![],
            },
            None,
            false,
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(521),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.started().await;

    let retry_prompt = bench.fake.heard().pop().unwrap();
    assert!(retry_prompt.contains(ANSWER_RETRY_PROMPT), "{retry_prompt}");

    let own_child = ThreadId::made_at(522);
    bench
        .worker
        .record_tool_dispatch(
            coordinator,
            EventKind::ThreadTold {
                thread: own_child,
                title: "Own subthread".into(),
                message: "Handle this".into(),
                files: vec![],
            },
            None,
            true,
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(523),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    assert_eq!(
        bench.turn_finished_events(coordinator),
        [(false, true), (false, true)]
    );
    assert_eq!(bench.fake.heard().len(), 2);
}

#[tokio::test]
async fn explicit_wait_over_emits_answering_for_covered_subthread() {
    let mut bench = Bench::new();
    let req_id = MessageId::made_at(530);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_id),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Run database migration")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let req_seq = bench
        .worker
        .after(coordinator, 0, 100)
        .unwrap()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::UserMessage { id, .. } if id == req_id => Some(event.seq),
            _ => None,
        })
        .unwrap();

    let child = ThreadId::made_at(531);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child,
                title: "Migration".into(),
                files: vec![],
                prompt: Some("Run migration".into()),
            },
        )
        .await
        .unwrap();
    let wait_id = WaitId::made_at(532);
    bench
        .worker
        .wait(
            coordinator,
            Wait {
                id: wait_id,
                what: Awaited::Threads {
                    threads: vec![child],
                },
                text: "Waiting for migration".into(),
                until_ms: u64::MAX,
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(533),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench
        .worker
        .know(
            coordinator,
            Fact::Others {
                waits: vec![wait_id],
                are: [(child, other("Migration", 7))].into(),
            },
        )
        .await
        .unwrap();
    bench.started().await;

    let wakeup_prompt = bench.fake.heard().pop().unwrap();
    assert!(!wakeup_prompt.contains(NOBODY_ASKED), "{wakeup_prompt}");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(534),
        content: vec![Block::text("Database migration succeeded.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    let answering = log.iter().find_map(|event| match &event.kind {
        EventKind::Answering { messages } => Some(messages.clone()),
        _ => None,
    });
    assert_eq!(
        answering,
        Some(vec![ReplyTarget {
            message_id: req_id,
            message_seq: req_seq,
            excerpt: "Run database migration".into(),
        }])
    );
}

#[tokio::test]
async fn mixed_person_message_and_finished_subthread_keeps_person_request_and_emits_answering() {
    let mut bench = Bench::new();
    let req_a = MessageId::made_at(540);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_a),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Build release binary")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let req_a_seq = bench
        .worker
        .after(coordinator, 0, 100)
        .unwrap()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::UserMessage { id, .. } if id == req_a => Some(event.seq),
            _ => None,
        })
        .unwrap();

    let child_a = ThreadId::made_at(541);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child_a,
                title: "Build".into(),
                files: vec![],
                prompt: Some("Build binary".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(542),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench.worker.hold_turns();
    bench
        .worker
        .put_news(
            Finished {
                thread: child_a,
                parent: coordinator,
                title: "Build".into(),
                summary: "Binary built.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(8),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    let req_b = MessageId::made_at(543);
    bench
        .worker
        .hear(
            coordinator,
            Said {
                id: Some(req_b),
                ..Said::new(
                    vec![Block::text("Also check changelog")],
                    Some(DeviceId::made_at(1)),
                )
            },
        )
        .await
        .unwrap();
    bench.worker.let_turns();
    bench.started().await;

    let active = bench
        .worker
        .local(coordinator)
        .unwrap()
        .active_request
        .expect("active_request should be set to newer person message");
    assert_eq!(active.message_id, req_b);
    assert_eq!(active.excerpt, "Also check changelog");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(544),
        content: vec![Block::text("Build is done and changelog looks good.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    let answering = log.iter().find_map(|event| match &event.kind {
        EventKind::Answering { messages } => Some(messages.clone()),
        _ => None,
    });
    assert_eq!(
        answering,
        Some(vec![ReplyTarget {
            message_id: req_a,
            message_seq: req_a_seq,
            excerpt: "Build release binary".into(),
        }])
    );
}

#[tokio::test]
async fn mid_turn_steer_subthread_finish_does_not_overwrite_active_person_request() {
    let mut bench = Bench::new();
    {
        let mut script = bench.fake.0.lock().unwrap();
        script.steerable = true;
        script.steers_at_once = true;
    }
    let req_a = MessageId::made_at(550);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_a),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("First task")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let child_a = ThreadId::made_at(551);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child_a,
                title: "First worker".into(),
                files: vec![],
                prompt: Some("Work on first task".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(552),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let req_b = MessageId::made_at(553);
    bench
        .worker
        .hear(
            coordinator,
            Said {
                id: Some(req_b),
                ..Said::new(vec![Block::text("Second task")], Some(DeviceId::made_at(1)))
            },
        )
        .await
        .unwrap();
    bench.started().await;

    bench
        .worker
        .put_news(
            Finished {
                thread: child_a,
                parent: coordinator,
                title: "First worker".into(),
                summary: "First task done.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(9),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    bench.worker.settled().await;

    let active = bench
        .worker
        .local(coordinator)
        .unwrap()
        .active_request
        .expect("active_request should still be req_b");
    assert_eq!(active.message_id, req_b);
    assert_eq!(active.excerpt, "Second task");

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    assert!(
        !log.iter()
            .any(|event| matches!(event.kind, EventKind::Answering { .. }))
    );

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(554),
        content: vec![Block::text("Handled both.")],
    });
    bench.finish().await;
    bench.worker.settled().await;
}

#[tokio::test]
async fn verdict_has_it_crash_recovery_emits_answering() {
    let mut bench = Bench::new();
    let req_id = MessageId::made_at(560);
    let new = NewThread {
        is_coordinator: true,
        message: Some(req_id),
        device: Some(DeviceId::made_at(1)),
        ..bench.new_thread("Audit dependencies")
    };
    let coordinator = bench.worker.create(new).await.unwrap();
    bench.started().await;

    let req_seq = bench
        .worker
        .after(coordinator, 0, 100)
        .unwrap()
        .into_iter()
        .find_map(|event| match event.kind {
            EventKind::UserMessage { id, .. } if id == req_id => Some(event.seq),
            _ => None,
        })
        .unwrap();

    let child = ThreadId::made_at(561);
    bench
        .worker
        .record(
            coordinator,
            EventKind::SubthreadStarted {
                thread: child,
                title: "Audit".into(),
                files: vec![],
                prompt: Some("Run cargo audit".into()),
            },
        )
        .await
        .unwrap();
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(562),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench.fake.0.lock().unwrap().wont_listen = Some(NotSent::Unsure);
    bench
        .worker
        .put_news(
            Finished {
                thread: child,
                parent: coordinator,
                title: "Audit".into(),
                summary: "No vulnerabilities found.".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                line: Some(10),
                question: None,
                from_project: None,
                shown: None,
            },
            None,
        )
        .unwrap();
    bench.started().await;

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(563),
        content: vec![Block::text("Dependency audit is clean.")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    let log = bench.worker.after(coordinator, 0, 1000).unwrap();
    let answering: Vec<_> = log
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Answering { messages } => Some(messages.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        answering,
        vec![vec![ReplyTarget {
            message_id: req_id,
            message_seq: req_seq,
            excerpt: "Audit dependencies".into(),
        }]]
    );
}

#[tokio::test]
async fn offline_fallback_skips_archived_and_detached_subthreads() {
    let mut bench = Bench::new();
    let coordinator = bench.coordinator_thread("Coordinate three jobs").await;
    bench.started().await;

    let create_child = |bench: &Bench, title: &str| {
        let mut new = bench.new_thread("work");
        new.parent = Some(coordinator);
        new.title = Some(title.into());
        new
    };
    let active_child = bench
        .worker
        .create(create_child(&bench, "Active child"))
        .await
        .unwrap();
    let archived_child = bench
        .worker
        .create(create_child(&bench, "Archived child"))
        .await
        .unwrap();
    let detached_child = bench
        .worker
        .create(create_child(&bench, "Detached child"))
        .await
        .unwrap();

    for (child, title) in [
        (active_child, "Active child"),
        (archived_child, "Archived child"),
        (detached_child, "Detached child"),
    ] {
        bench
            .worker
            .record(
                coordinator,
                EventKind::SubthreadStarted {
                    thread: child,
                    title: title.into(),
                    files: vec![],
                    prompt: Some(format!("Work on {title}")),
                },
            )
            .await
            .unwrap();
    }
    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(570),
        content: vec![Block::text(NOTHING_FOR_YOU)],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench
        .worker
        .archive(archived_child, Archived::ByHand)
        .await
        .unwrap();
    bench.worker.set_parent(detached_child, None).await.unwrap();

    bench.say_as_a_person(coordinator, "Status check").await;
    bench.started().await;

    let prompt = bench.fake.heard().pop().unwrap();
    let threads_section = prompt
        .split("Your threads:")
        .nth(1)
        .expect("fallback context should include Your threads section");
    assert!(
        threads_section.contains("Active child"),
        "{threads_section}"
    );
    assert!(
        !threads_section.contains("Archived child"),
        "{threads_section}"
    );
    assert!(
        !threads_section.contains("Detached child"),
        "{threads_section}"
    );
}

#[tokio::test]
async fn coordinator_sends_session_note_only_on_new_session() {
    let mut bench = Bench::new();
    let coordinator = bench.coordinator_thread("What is in greet.py?").await;
    bench.started().await;

    let first_prompt = bench.fake.heard().pop().unwrap();
    assert!(
        first_prompt.contains(meh_thread::coordinator::INSTRUCTIONS),
        "{first_prompt}"
    );

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(580),
        content: vec![Block::text("greet.py defines greet().")],
    });
    bench.finish().await;
    bench.worker.settled().await;

    bench.say_as_a_person(coordinator, "And calc.py?").await;
    bench.started().await;

    let second_prompt = bench.fake.heard().pop().unwrap();
    assert!(
        !second_prompt.contains(meh_thread::coordinator::INSTRUCTIONS),
        "{second_prompt}"
    );
    assert!(second_prompt.contains("And calc.py?"), "{second_prompt}");

    bench.fake.say(EventKind::AgentMessage {
        id: MessageId::made_at(581),
        content: vec![Block::text("calc.py defines add().")],
    });
    bench.finish().await;
    bench.worker.settled().await;
}
