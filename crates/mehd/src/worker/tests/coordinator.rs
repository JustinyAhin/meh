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
                    waits_for_you: false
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
