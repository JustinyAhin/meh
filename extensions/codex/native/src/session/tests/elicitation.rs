use super::*;

type Outputs = mpsc::UnboundedReceiver<Output>;

fn form(id: impl Into<Value>, properties: Value) -> Value {
    json!({
        "id": id.into(), "method": "mcpServer/elicitation/request",
        "params": {
            "threadId": "main", "turnId": "t1", "serverName": "docs", "mode": "form",
            "message": "Publish?", "_meta": {"private": true},
            "requestedSchema": {"type": "object", "properties": properties}
        }
    })
}

fn publish(id: impl Into<Value>) -> Value {
    form(id, json!({"publish": {"type": "boolean"}}))
}

fn two_fields(id: impl Into<Value>) -> Value {
    form(
        id,
        json!({"a": {"type": "string"}, "b": {"type": "boolean"}}),
    )
}

fn native(id: &str) -> Value {
    json!({"id": id, "method": "item/tool/requestUserInput", "params": {
        "threadId": "main", "turnId": "t1", "questions": [{"id": "why", "question": id}]
    }})
}

fn resolved(thread: &str, id: impl Into<Value>) -> Value {
    json!({"method": "serverRequest/resolved", "params": {"threadId": thread, "requestId": id.into()}})
}

async fn running() -> (Session, Outputs, Fake) {
    let (session, mut outputs, mut fake, _) = start(None).await;
    fake.say(turn("turn/started", "inProgress")).await;
    assert_eq!(
        outputs.recv().await,
        Some(Output::Event(EventKind::TurnStarted))
    );
    (session, outputs, fake)
}

async fn asked(outputs: &mut Outputs, expected: &str) -> QuestionId {
    let next = match outputs.recv().await {
        Some(Output::FormQuestion(event) | Output::Event(event)) => event,
        other => panic!("expected {expected}, got {other:?}"),
    };
    let EventKind::Asked {
        id,
        question,
        blocks: true,
        ..
    } = next
    else {
        panic!("expected {expected}, got {next:?}")
    };
    assert_eq!(question, expected);
    id
}

async fn reply(fake: &mut Fake, id: impl Into<Value>, action: &str, content: Value) {
    assert_eq!(
        fake.next().await,
        json!({
            "jsonrpc": "2.0", "id": id.into(),
            "result": {"action": action, "content": content, "_meta": null}
        })
    );
}

async fn heard(outputs: &mut Outputs, question: QuestionId) {
    assert_eq!(
        outputs.recv().await,
        Some(Output::Heard {
            handover: question.to_string(),
            is_saved: true
        })
    );
}

async fn dropped(outputs: &mut Outputs, question: QuestionId) {
    assert_eq!(
        outputs.recv().await,
        Some(Output::Dropped(question.to_string()))
    );
}

async fn withdrawn(outputs: &mut Outputs, expected: QuestionId) {
    assert!(matches!(outputs.recv().await,
        Some(Output::Event(EventKind::QuestionWithdrawn { id, dismissed: false, .. })) if id == expected
    ));
}

async fn finished(outputs: &mut Outputs) {
    assert!(matches!(
        outputs.recv().await,
        Some(Output::Event(EventKind::TurnFinished { .. }))
    ));
    assert!(outputs.try_recv().is_err());
}

#[tokio::test]
async fn validates_in_order_and_keeps_typed_answers_across_retries() {
    let (session, mut outputs, mut fake) = running().await;
    let mut request = form(
        17,
        json!({
            "q10": {"type": "string", "title": "Notes"},
            "q3": {"type": "array", "title": "Colors", "items": {"enum": ["red", "blue"]}},
            "q3_other": {"type": "string"},
            "q2": {"type": "integer", "minimum": 2, "title": "Copies"},
            "q1": {"type": "string", "title": "Format", "oneOf": [
                {"const": "pdf", "title": "Document"}, {"const": "html", "title": "Web"}
            ], "default": "html"}
        }),
    );
    request["params"]["requestedSchema"]["required"] = json!(["q1", "q2"]);
    fake.say(request).await;
    let Some(Output::FormQuestion(EventKind::Asked {
        id: first,
        question,
        choices,
        pick,
        blocks: true,
        ..
    })) = outputs.recv().await
    else {
        panic!("expected format")
    };
    assert_eq!(question, "Format");
    assert_eq!(choices, ["Document", "Web"]);
    assert_eq!(pick, Some(1));
    assert!(outputs.try_recv().is_err());
    session.answer(first, "Web").unwrap();
    let second = asked(&mut outputs, "Copies").await;
    assert!(matches!(
        session.dismiss(first, "dismissed"),
        Err(SessionError::NoQuestion)
    ));
    session.answer(second, "1").unwrap();
    heard(&mut outputs, second).await;
    let retry = asked(&mut outputs, "Copies (answer must be at least 2)").await;
    assert!(retry.created_ms() > second.created_ms());
    assert!(matches!(
        session.answer(second, "3"),
        Err(SessionError::NoQuestion)
    ));
    session.answer(retry, "3").unwrap();
    let colors = asked(
        &mut outputs,
        "Colors (pick one, or reply with comma-separated choices)",
    )
    .await;
    session.answer(colors, "red, green").unwrap();
    let last = asked(&mut outputs, "Notes").await;
    session.answer(last, "Skip").unwrap();
    reply(
        &mut fake,
        17,
        "accept",
        json!({"q1": "html", "q2": 3, "q3": ["red"], "q3_other": "green"}),
    )
    .await;
    assert!(outputs.try_recv().is_err());
    fake.say(resolved("main", 17)).await;
    for id in [first, retry, colors, last] {
        heard(&mut outputs, id).await;
    }
    fake.say(resolved("main", 17)).await;
    fake.say(turn("turn/completed", "completed")).await;
    finished(&mut outputs).await;
}

#[tokio::test]
async fn declines_other_modes_and_empty_schemas_without_blocking_the_queue() {
    let (_session, mut outputs, mut fake) = running().await;
    for mode in ["url", "openai/form", "openaiForm", "future"] {
        let mut request = publish(mode);
        request["params"]["mode"] = json!(mode);
        fake.say(request).await;
        reply(&mut fake, mode, "decline", Value::Null).await;
    }
    fake.say(form("empty", json!({}))).await;
    reply(&mut fake, "empty", "decline", Value::Null).await;
    assert!(outputs.try_recv().is_err());
}

#[tokio::test]
async fn cancels_outside_the_active_thread_and_turn_but_allows_null_turn_id() {
    let (session, mut outputs, mut fake, _) = start(None).await;
    fake.say(publish("early")).await;
    reply(&mut fake, "early", "cancel", Value::Null).await;
    fake.say(turn("turn/started", "inProgress")).await;
    assert_eq!(
        outputs.recv().await,
        Some(Output::Event(EventKind::TurnStarted))
    );
    for field in ["threadId", "turnId"] {
        let mut request = publish(field);
        request["params"][field] = json!("other");
        fake.say(request).await;
        reply(&mut fake, field, "cancel", Value::Null).await;
    }
    let mut request = publish("ok");
    request["params"]["turnId"] = Value::Null;
    fake.say(request).await;
    let question = asked(&mut outputs, "Publish?").await;
    session.answer(question, "no").unwrap();
    reply(&mut fake, "ok", "accept", json!({"publish": false})).await;
    fake.say(turn("turn/completed", "completed")).await;
    heard(&mut outputs, question).await;
    finished(&mut outputs).await;
    fake.say(publish("late")).await;
    reply(&mut fake, "late", "cancel", Value::Null).await;
    assert!(session.can_rest());
}

#[tokio::test]
async fn native_input_and_forms_queue_together_and_dismiss_differently() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(native("before")).await;
    fake.say(two_fields("form")).await;
    fake.say(native("after")).await;
    let before = asked(&mut outputs, "before").await;
    session.dismiss(before, "No answer").unwrap();
    assert_eq!(
        fake.next().await["result"],
        json!({"answers": {"why": {"answers": ["No answer"]}}})
    );
    let first = asked(&mut outputs, "a").await;
    session.answer(first, "draft").unwrap();
    let second = asked(&mut outputs, "b").await;
    session.dismiss(second, "No").unwrap();
    reply(&mut fake, "form", "decline", Value::Null).await;
    dropped(&mut outputs, first).await;
    let after = asked(&mut outputs, "after").await;
    assert!(matches!(
        session.dismiss(second, "again"),
        Err(SessionError::NoQuestion)
    ));
    session.answer(after, "ok").unwrap();
    assert_eq!(
        fake.next().await["result"],
        json!({"answers": {"why": {"answers": ["ok"]}}})
    );
    fake.say(json!({"method":"item/started", "params":{"threadId":"main","item":{"id":"u","type":"userMessage"}}})).await;
    heard(&mut outputs, before).await;
    heard(&mut outputs, after).await;
    fake.say(resolved("main", "form")).await;
    heard(&mut outputs, second).await;
    fake.say(turn("turn/completed", "completed")).await;
    finished(&mut outputs).await;
}

#[tokio::test]
async fn settles_only_the_matching_request_and_drops_unconfirmed_answers_on_failure() {
    let (session, mut outputs, mut fake) = running().await;
    let mut ids = vec![];
    for request in [json!(7), json!("7")] {
        fake.say(publish(request.clone())).await;
        let id = asked(&mut outputs, "Publish?").await;
        session.answer(id, "yes").unwrap();
        reply(&mut fake, request, "accept", json!({"publish": true})).await;
        ids.push(id);
    }
    fake.say(resolved("helper", 7)).await;
    fake.say(resolved("main", "unrelated")).await;
    fake.say(json!({"method":"item/completed", "params":{"threadId":"main","item":{"type":"userMessage","id":"7"}}})).await;
    fake.say(resolved("main", "7")).await;
    heard(&mut outputs, ids[1]).await;
    fake.say(turn("turn/completed", "failed")).await;
    dropped(&mut outputs, ids[0]).await;
    assert!(matches!(
        outputs.recv().await,
        Some(Output::Event(EventKind::Responded(response))) if response.cut_off
    ));
    finished(&mut outputs).await;
}

#[tokio::test]
async fn failed_interrupt_preserves_native_input_and_allows_new_forms() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(native("open")).await;
    let id = asked(&mut outputs, "open").await;
    let refuse = async {
        let request = fake.next().await;
        assert_eq!(request["method"], "turn/interrupt");
        fake.say(native("during")).await;
        fake.say(json!({"id":request["id"],"error":{"code":-32000,"message":"busy"}}))
            .await;
    };
    let (result, ()) = tokio::join!(session.interrupt(), refuse);
    assert!(result.is_err());
    session.answer(id, "yes").unwrap();
    assert_eq!(fake.next().await["id"], "open");
    let during = asked(&mut outputs, "during").await;
    session.answer(during, "yes").unwrap();
    assert_eq!(fake.next().await["id"], "during");
    fake.say(publish("new")).await;
    let question = asked(&mut outputs, "Publish?").await;
    session.dismiss(question, "").unwrap();
    reply(&mut fake, "new", "decline", Value::Null).await;
}

#[tokio::test]
async fn interruption_cancels_pending_and_queued_forms_and_ignores_late_confirmations() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(publish("sent")).await;
    let sent = asked(&mut outputs, "Publish?").await;
    session.dismiss(sent, "No").unwrap();
    reply(&mut fake, "sent", "decline", Value::Null).await;
    fake.say(two_fields("open")).await;
    fake.say(publish("queued")).await;
    fake.say(form("barrier", json!({}))).await;
    reply(&mut fake, "barrier", "decline", Value::Null).await;
    let first = asked(&mut outputs, "a").await;
    session.answer(first, "draft").unwrap();
    let second = asked(&mut outputs, "b").await;
    let serve = async {
        reply(&mut fake, "open", "cancel", Value::Null).await;
        reply(&mut fake, "queued", "cancel", Value::Null).await;
        fake.serve("turn/interrupt", json!({})).await;
    };
    let (result, ()) = tokio::join!(session.interrupt(), serve);
    result.unwrap();
    withdrawn(&mut outputs, second).await;
    dropped(&mut outputs, first).await;
    dropped(&mut outputs, sent).await;
    assert!(matches!(
        session.answer(second, "yes"),
        Err(SessionError::NoQuestion)
    ));
    fake.say(resolved("main", "sent")).await;
    fake.say(publish("late")).await;
    reply(&mut fake, "late", "cancel", Value::Null).await;
    fake.say(turn("turn/completed", "completed")).await;
    finished(&mut outputs).await;
    assert!(session.can_rest());
}

#[tokio::test]
async fn clean_turn_end_confirms_only_submitted_forms_and_cancels_unfinished_ones() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(publish(1)).await;
    let sent = asked(&mut outputs, "Publish?").await;
    session.answer(sent, "yes").unwrap();
    reply(&mut fake, 1, "accept", json!({"publish": true})).await;
    fake.say(two_fields(2)).await;
    let first = asked(&mut outputs, "a").await;
    session.answer(first, "draft").unwrap();
    let second = asked(&mut outputs, "b").await;
    fake.say(turn("turn/completed", "completed")).await;
    reply(&mut fake, 2, "cancel", Value::Null).await;
    withdrawn(&mut outputs, second).await;
    dropped(&mut outputs, first).await;
    heard(&mut outputs, sent).await;
    finished(&mut outputs).await;
    assert!(matches!(
        session.dismiss(second, "No"),
        Err(SessionError::NoQuestion)
    ));
}

#[tokio::test]
async fn disconnect_drops_partial_and_submitted_answers_before_cutoff() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(publish(1)).await;
    let sent = asked(&mut outputs, "Publish?").await;
    session.answer(sent, "yes").unwrap();
    reply(&mut fake, 1, "accept", json!({"publish": true})).await;
    fake.say(two_fields(2)).await;
    let first = asked(&mut outputs, "a").await;
    session.answer(first, "draft").unwrap();
    let second = asked(&mut outputs, "b").await;
    fake.writer.shutdown().await.unwrap();
    reply(&mut fake, 2, "cancel", Value::Null).await;
    withdrawn(&mut outputs, second).await;
    dropped(&mut outputs, first).await;
    dropped(&mut outputs, sent).await;
    assert!(matches!(outputs.recv().await, Some(Output::CutOff(_))));
    assert_eq!(outputs.recv().await, None);
    assert!(matches!(
        session.answer(second, "yes"),
        Err(SessionError::NotRunning)
    ));
}

#[tokio::test]
async fn server_withdrawal_discards_partial_input_and_skips_withdrawn_queued_forms() {
    let (session, mut outputs, mut fake) = running().await;
    fake.say(two_fields(1)).await;
    fake.say(publish(2)).await;
    fake.say(native("next")).await;
    let first = asked(&mut outputs, "a").await;
    session.answer(first, "draft").unwrap();
    let second = asked(&mut outputs, "b").await;
    fake.say(resolved("main", 2)).await;
    fake.say(resolved("main", 1)).await;
    dropped(&mut outputs, first).await;
    withdrawn(&mut outputs, second).await;
    let next = asked(&mut outputs, "next").await;
    assert!(matches!(
        session.answer(second, "yes"),
        Err(SessionError::NoQuestion)
    ));
    session.answer(next, "answer").unwrap();
    assert_eq!(fake.next().await["id"], "next");
    fake.say(turn("turn/completed", "completed")).await;
    heard(&mut outputs, next).await;
    finished(&mut outputs).await;
}
