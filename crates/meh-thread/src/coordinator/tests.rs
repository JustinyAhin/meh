use super::*;
use meh_proto::{
    content::Data,
    event::{Sender, SubthreadEnd},
    id::{DeviceId, QuestionId},
};

fn event(seq: u64, kind: EventKind) -> Event {
    Event {
        seq,
        at_ms: seq * 10,
        kind,
    }
}

fn person_message(seq: u64, id: MessageId, text: &str) -> Event {
    event(
        seq,
        EventKind::UserMessage {
            id,
            content: vec![Block::text(text)],
            device: Some(DeviceId::made_at(1)),
            queued: false,
            from: None,
        },
    )
}

fn thread_message(seq: u64, id: MessageId, text: &str) -> Event {
    event(
        seq,
        EventKind::UserMessage {
            id,
            content: vec![Block::text(text)],
            device: None,
            queued: false,
            from: Some(Sender {
                thread: ThreadId::made_at(9),
                title: "Worker".into(),
            }),
        },
    )
}

fn agent_message(seq: u64, text: &str) -> Event {
    event(
        seq,
        EventKind::AgentMessage {
            id: MessageId::made_at(seq),
            content: vec![Block::text(text)],
        },
    )
}

#[test]
fn first_paragraph_fits_codex_limit() {
    let first_paragraph = INSTRUCTIONS.split("\n\n").next().unwrap();
    assert!(
        first_paragraph.len() <= 512,
        "first paragraph was {} bytes",
        first_paragraph.len()
    );
    assert!(INSTRUCTIONS.contains("Nothing for you."));
    assert!(ANSWER_RETRY_PROMPT.contains("Nothing for you."));
    assert_eq!(session_note(true), Some(INSTRUCTIONS));
    assert_eq!(session_note(false), None);
    assert!(!THREAD_START_DESCRIPTION.is_empty());
}

#[test]
fn tool_allowlist_only_blocks_thread_offer_for_coordinators() {
    assert!(!is_tool_allowed(true, "thread_offer"));
    assert!(is_tool_allowed(false, "thread_offer"));
    assert!(is_tool_allowed(true, "thread_start"));
    assert!(is_tool_allowed(true, "thread_send"));
    assert!(is_tool_allowed(true, "thread_answer"));
    assert!(is_tool_allowed(true, "user_ask"));
}

#[test]
fn applies_to_new_thread_requires_enabled_top_level_repository_project() {
    assert!(applies_to_new_thread(true, false, false, false));
    assert!(!applies_to_new_thread(false, false, false, false));
    assert!(!applies_to_new_thread(true, true, false, false));
    assert!(!applies_to_new_thread(true, false, true, false));
    assert!(!applies_to_new_thread(true, false, false, true));
}

#[test]
fn should_branch_from_default_only_when_proven_clean_in_same_project() {
    assert!(should_branch_from_default(true, true, Some(false)));
    assert!(!should_branch_from_default(true, true, Some(true)));
    assert!(!should_branch_from_default(true, true, None));
    assert!(!should_branch_from_default(true, false, Some(false)));
    assert!(!should_branch_from_default(false, true, Some(false)));
}

#[test]
fn truncate_excerpt_collapses_whitespace_and_respects_char_boundaries() {
    assert_eq!(truncate_excerpt("  hello\n\t world  ", 20), "hello world");
    assert_eq!(truncate_excerpt("hello world", 5), "hell…");
    assert_eq!(truncate_excerpt("héllo wörld", 6), "héllo…");
    assert_eq!(truncate_excerpt("😀😁😂😃😄", 3), "😀😁…");
    assert_eq!(truncate_excerpt("abc", 1), "…");
    assert_eq!(truncate_excerpt("abc", 0), "");
}

#[test]
fn format_subthread_context_orders_caps_and_bounds_output() {
    assert_eq!(format_subthread_context(&[]), None);

    let active_old = SubthreadSummary {
        thread_id: ThreadId::made_at(1),
        title: "Active".into(),
        state: "working".into(),
        pr: None,
        last_prompt: Some("Fix   tests\nnow".into()),
        is_active: true,
        has_open_pr: false,
        last_active_ms: 100,
    };
    let open_pr = SubthreadSummary {
        thread_id: ThreadId::made_at(2),
        title: "Open PR".into(),
        state: "quiet".into(),
        pr: Some("#42 open".into()),
        last_prompt: Some("Update API".into()),
        is_active: false,
        has_open_pr: true,
        last_active_ms: 500,
    };
    let idle_recent = SubthreadSummary {
        thread_id: ThreadId::made_at(3),
        title: "Recent".into(),
        state: "done".into(),
        pr: Some("#10 merged".into()),
        last_prompt: None,
        is_active: false,
        has_open_pr: false,
        last_active_ms: 900,
    };
    let formatted =
        format_subthread_context(&[idle_recent.clone(), open_pr.clone(), active_old.clone()])
            .unwrap();
    let lines: Vec<_> = formatted.lines().collect();
    assert_eq!(lines[0], "Your threads:");
    assert!(lines[1].contains(&active_old.thread_id.to_string()));
    assert!(lines[1].contains("Fix tests now"));
    assert!(lines[2].contains(&open_pr.thread_id.to_string()));
    assert!(lines[2].contains("(PR: #42 open)"));
    assert!(lines[3].contains(&idle_recent.thread_id.to_string()));

    let many: Vec<_> = (1..=30)
        .map(|index| SubthreadSummary {
            thread_id: ThreadId::made_at(index),
            title: format!("Task {index} {}", "é".repeat(200)),
            state: "working".into(),
            pr: Some(format!("#{index}")),
            last_prompt: Some("x".repeat(500)),
            is_active: index <= 25,
            has_open_pr: false,
            last_active_ms: index * 10,
        })
        .collect();
    let bounded = format_subthread_context(&many).unwrap();
    assert!(bounded.chars().count() <= MAX_CONTEXT_CHARS);
    assert!(bounded.lines().count() <= MAX_CONTEXT_SUBTHREADS + 1);
}

#[test]
fn evaluate_turn_silence_handles_answers_questions_and_replies() {
    let msg_id = MessageId::made_at(1);
    let answered = vec![
        person_message(1, msg_id, "What changed?"),
        event(2, EventKind::TurnStarted),
        agent_message(3, "The cache timeout was lowered to 30s."),
    ];
    assert_eq!(
        evaluate_turn_silence(&answered, false, false, 0),
        TurnSilence::Answered
    );

    let asked = vec![
        person_message(1, msg_id, "Deploy it"),
        event(2, EventKind::TurnStarted),
        event(
            3,
            EventKind::Asked {
                id: QuestionId::made_at(1),
                question: "Staging or production?".into(),
                choices: vec![],
                pick: None,
                blocks: true,
                offer: None,
            },
        ),
        agent_message(4, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&asked, false, false, 0),
        TurnSilence::Answered
    );

    let replied = vec![
        person_message(1, msg_id, "Ping"),
        event(2, EventKind::TurnStarted),
        event(
            3,
            EventKind::Replied {
                id: MessageId::made_at(2),
                content: vec![Block::text("Pong")],
            },
        ),
    ];
    assert_eq!(
        evaluate_turn_silence(&replied, false, false, 0),
        TurnSilence::Answered
    );

    let image_only = vec![
        person_message(1, msg_id, "Chart please"),
        event(2, EventKind::TurnStarted),
        event(
            3,
            EventKind::AgentMessage {
                id: MessageId::made_at(2),
                content: vec![Block::Image {
                    mime: "image/png".into(),
                    data: Data::Base64("AA==".into()),
                    name: None,
                    looks: Default::default(),
                }],
            },
        ),
    ];
    assert_eq!(
        evaluate_turn_silence(&image_only, false, false, 0),
        TurnSilence::Answered
    );
}

#[test]
fn evaluate_turn_silence_handles_pending_retry_and_fallback() {
    let msg_id = MessageId::made_at(1);
    let silent_person_turn = vec![
        person_message(1, msg_id, "Fix login"),
        event(2, EventKind::TurnStarted),
        agent_message(3, "**nothing for you**"),
    ];
    assert_eq!(
        evaluate_turn_silence(&silent_person_turn, true, false, 0),
        TurnSilence::AllowedPending
    );
    assert_eq!(
        evaluate_turn_silence(&silent_person_turn, false, true, 0),
        TurnSilence::AllowedPending
    );
    assert_eq!(
        evaluate_turn_silence(&silent_person_turn, false, false, 0),
        TurnSilence::RetryNeeded
    );
    assert_eq!(
        evaluate_turn_silence(&silent_person_turn, false, false, 1),
        TurnSilence::FallbackFailure
    );

    let no_message_turn = vec![
        person_message(1, msg_id, "Fix login"),
        event(2, EventKind::TurnStarted),
    ];
    assert_eq!(
        evaluate_turn_silence(&no_message_turn, false, false, 0),
        TurnSilence::RetryNeeded
    );
    assert_eq!(
        evaluate_turn_silence(&no_message_turn, false, false, 1),
        TurnSilence::FallbackFailure
    );

    let retry_turn_silent = vec![
        event(4, EventKind::TurnStarted),
        agent_message(5, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&retry_turn_silent, false, false, 1),
        TurnSilence::FallbackFailure
    );
}

#[test]
fn evaluate_turn_silence_distinguishes_person_and_thread_messages() {
    let thread_only = vec![
        thread_message(1, MessageId::made_at(1), "Status update"),
        event(2, EventKind::TurnStarted),
        agent_message(3, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&thread_only, false, false, 0),
        TurnSilence::AllowedPending
    );

    let subthread_finished_only = vec![
        event(
            1,
            EventKind::SubthreadFinished {
                thread: ThreadId::made_at(1),
                title: "Checks".into(),
                summary: "All good".into(),
                end: SubthreadEnd::Finished,
                waits_for_you: false,
                shown: None,
            },
        ),
        event(2, EventKind::TurnStarted),
        agent_message(3, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&subthread_finished_only, false, false, 0),
        TurnSilence::RetryNeeded
    );
    assert_eq!(
        evaluate_turn_silence(&subthread_finished_only, false, false, 1),
        TurnSilence::FallbackFailure
    );
    assert_eq!(
        evaluate_turn_silence(&subthread_finished_only, true, false, 0),
        TurnSilence::AllowedPending
    );

    let answering_only = vec![
        event(
            1,
            EventKind::WaitOver {
                id: meh_proto::id::WaitId::made_at(1),
                end: WaitEnd::Happened,
                note: "Done".into(),
            },
        ),
        event(
            2,
            EventKind::Answering {
                messages: vec![ReplyTarget {
                    message_id: MessageId::made_at(5),
                    message_seq: 1,
                    excerpt: "Run checks".into(),
                }],
            },
        ),
        event(3, EventKind::TurnStarted),
        agent_message(4, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&answering_only, false, false, 0),
        TurnSilence::RetryNeeded
    );
    assert_eq!(
        evaluate_turn_silence(&answering_only, false, false, 1),
        TurnSilence::FallbackFailure
    );
    assert_eq!(
        evaluate_turn_silence(&answering_only, true, false, 0),
        TurnSilence::AllowedPending
    );

    let mixed_person_and_thread = vec![
        thread_message(1, MessageId::made_at(1), "Status update"),
        person_message(2, MessageId::made_at(2), "Where is it?"),
        event(3, EventKind::TurnStarted),
        agent_message(4, NOTHING_FOR_YOU),
    ];
    assert_eq!(
        evaluate_turn_silence(&mixed_person_and_thread, false, false, 0),
        TurnSilence::RetryNeeded
    );
}

#[test]
fn tracker_records_deduplicates_retries_prunes_and_round_trips() {
    let mut tracker = CoordinatorTracker::default();
    assert!(tracker.is_empty());

    let req1 = MessageId::made_at(10);
    let req2 = MessageId::made_at(20);
    let t1 = ThreadId::made_at(100);
    let t2 = ThreadId::made_at(200);
    let t3 = ThreadId::made_at(300);
    let unknown = ThreadId::made_at(999);

    tracker.record_dispatch(t1, req1, 2, "Fix   auth\nbug", "Investigate auth bug");
    tracker.record_dispatch(t2, req1, 2, "Fix auth bug", "Add tests for auth");
    tracker.record_dispatch(t3, req2, 5, "Update docs", "Update API docs");
    assert!(!tracker.is_empty());

    let targets = tracker.resolve_reply_targets(&[t1, t2, unknown, t3]);
    assert_eq!(
        targets,
        vec![
            ReplyTarget {
                message_id: req1,
                message_seq: 2,
                excerpt: "Fix auth bug".into(),
            },
            ReplyTarget {
                message_id: req2,
                message_seq: 5,
                excerpt: "Update docs".into(),
            },
        ]
    );

    assert_eq!(tracker.retry_count(req1), 0);
    assert_eq!(tracker.increment_retry(req1), 1);
    assert_eq!(tracker.retry_count(req1), 1);
    tracker.clear_retry(req1);
    assert_eq!(tracker.retry_count(req1), 0);

    let json = serde_json::to_string(&tracker).unwrap();
    let restored: CoordinatorTracker = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, tracker);

    let empty_restored: CoordinatorTracker = serde_json::from_str("{}").unwrap();
    assert!(empty_restored.is_empty());

    tracker.prune_old(2);
    assert_eq!(tracker.dispatches.len(), 2);
    assert!(tracker.dispatches.contains_key(&t3));

    for i in 1..=60 {
        tracker.increment_retry(MessageId::made_at(i));
    }
    assert_eq!(tracker.retries.len(), MAX_TRACKED_ENTRIES);
}
