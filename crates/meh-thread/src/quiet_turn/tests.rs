use super::*;
use meh_proto::event::TurnEnd;
use serde_json::{Value, json};

fn turn(kinds: &[Value]) -> Vec<Event> {
    let events = kinds.iter().enumerate().map(|(seq, kind)| {
        let mut event = json!({"seq": seq, "at_ms": seq});
        let fields = kind.as_object().unwrap().clone();
        event.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(event).unwrap()
    });
    events.collect()
}

fn id() -> String {
    "0".repeat(26)
}

fn text(said: &str) -> Value {
    json!([{"type": "text", "text": said}])
}

fn says(said: &str) -> Value {
    json!({"kind": "agent_message", "id": id(), "content": text(said)})
}

fn over(end: &str) -> Value {
    json!({"kind": "wait_over", "id": id(), "end": end, "note": "60 minutes passed."})
}

fn message(is_queued: bool) -> Value {
    json!({"kind": "user_message", "id": id(), "content": text("Go on"), "device": null, "queued": is_queued})
}

fn starts() -> Value {
    json!({"kind": "turn_started"})
}

#[test]
fn a_turn_that_news_began_stays_quiet_when_told_or_silent() {
    let picture = json!([{"type": "image", "mime": "image/png", "data": {"base64": ""}}]);
    let shows = json!({"kind": "agent_message", "id": id(), "content": picture});
    let replies = json!({"kind": "replied", "id": id(), "content": text("Done.")});
    let asks =
        json!({"kind": "asked", "id": id(), "question": "Which?", "choices": [], "pick": null});
    let answers = json!({"kind": "answered", "id": id(), "answer": "A", "device": id()});
    let thread_answers = json!({"kind": "answered", "id": id(), "answer": "A", "device": id(), "from": {"thread": id(), "title": "Parent"}});
    let delivered = json!({"kind": "delivered", "messages": [id()]});
    let goal_edited = json!({"kind": "goal_edited", "id": id(), "text": "Ship it"});
    let goal_resumed = json!({"kind": "goal_resumed", "id": id()});
    let compacts = json!({"kind": "compacted"});
    let timer = over("happened");
    #[rustfmt::skip]
    let cases = [
        ("stays quiet with filler text", vec![timer.clone(), starts(), says("Still waiting.")], true, true),
        ("stays quiet with no text", vec![timer.clone(), starts()], true, true),
        ("says no word on news", vec![timer.clone(), starts()], false, true),
        ("text sentinel alone does not silence", vec![timer.clone(), starts(), says("Nothing for you.")], false, false),
        ("it says something without staying quiet", vec![timer.clone(), starts(), says("It's merged.")], false, false),
        ("it shows something without staying quiet", vec![timer.clone(), starts(), shows], false, false),
        ("it replies", vec![timer.clone(), starts(), replies], true, false),
        ("it asks", vec![timer.clone(), starts(), asks], true, false),
        ("the person answered", vec![timer.clone(), starts(), answers], true, false),
        ("a thread answered and it stays quiet", vec![thread_answers, starts(), says("Ok.")], true, true),
        ("someone asked", vec![message(false), starts()], true, false),
        ("someone joins in", vec![timer.clone(), starts(), message(false)], true, false),
        ("a queued message comes", vec![timer.clone(), starts(), delivered], true, false),
        ("the person edited the goal", vec![timer.clone(), starts(), goal_edited], true, false),
        ("the person resumed the goal", vec![timer.clone(), starts(), goal_resumed], true, false),
        ("a message waits for the next turn", vec![timer.clone(), starts(), message(true)], true, true),
        ("it began by itself and stays quiet", vec![starts(), says("Done.")], true, true),
        ("it began by itself and says no word", vec![starts()], false, false),
        ("it was called off", vec![over("cancelled"), starts()], false, false),
        ("it only made room", vec![starts(), compacts], false, false),
    ];
    for (case, kinds, stayed_quiet, expected) in cases {
        assert_eq!(
            is_quiet_turn(&turn(&kinds), stayed_quiet),
            expected,
            "{case}"
        );
    }
}

#[test]
fn wake_hint_names_stay_quiet() {
    assert!(WAKE_QUIET_HINT.contains("stay_quiet"));
    assert!(!WAKE_QUIET_HINT.contains("Nothing for you"));
}

#[test]
fn an_end_from_before_this_was_saved_can_still_be_read() {
    let old = json!({"kind": "turn_finished", "outcome": "finished", "usage": {"input": 0, "output": 0, "cache_read": 0, "cache_write": 0}});
    let [event] = turn(&[old]).try_into().unwrap();
    let EventKind::TurnFinished {
        end,
        nothing_for_you,
        ..
    } = event.kind
    else {
        panic!("{event:?}");
    };
    assert_eq!((end, nothing_for_you), (TurnEnd::Finished, false));
}
