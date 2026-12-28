use super::*;
use crate::gateway::{
    shared::permissions::of_thread,
    together::{
        permissions::action_called,
        threads::{archive_thread, detach_thread, pin_thread, rename_thread, send_message},
    },
};
use meh_link::api::{
    ThreadCommand,
    threads::{ArchiveThread, DetachThread, PinThread, RenameThread, SendMessage},
};
use meh_proto::{
    content::Block,
    event::{Archived, Event, EventKind, Sender},
    id::{MessageId, QuestionId},
    thread::{Does, Needs, State as Looks},
};

fn as_text(with: &Value) -> Value {
    Value::String(with.to_string())
}

type Changes = fn(&mut Summary);

fn later(change: impl FnOnce(&mut Summary)) -> Summary {
    let mut its = its();
    its.seq = 9;
    change(&mut its);
    its
}

#[tokio::test]
async fn an_agent_asks_once_for_each_call_and_hears_that_it_waits() {
    let office = Office::new();
    let answer = office.asks("1", "Den").await.unwrap();
    let id = answer.permission.unwrap();
    assert!(
        answer
            .note
            .contains("needs your permission: Rename gpu-2 to Den")
    );
    assert!(answer.for_the_agent.contains("They've been asked"));
    assert_eq!(answer.outcome, None);
    let shown = office.shown(id).unwrap();
    assert_eq!(shown.title, "Rename gpu-2 to Den?");
    assert_eq!(shown.says, "An agent needs your permission");
    assert_eq!(shown.scopes, ["admin".to_owned()].into());
    assert_eq!((shown.format, shown.thread), (FORMAT, office.thread));
    assert_eq!(office.asks("1", "Shed").await.unwrap(), answer);
    assert_eq!(office.gateway.index().permissions.len(), 1);
    assert_eq!(office.name(), "gpu-2", "nothing was done yet");
}

#[tokio::test]
async fn whats_wrong_with_a_change_is_said_for_every_change_there_is() {
    let office = Office::new();
    let refused = async |with: Value| {
        let agent = AgentGateway::new(office.gateway.clone(), office.worker.id);
        for change in CHANGES.iter() {
            let asked = ask::Permission {
                thread: office.thread,
                call: "1".to_owned(),
                change: change.name.to_owned(),
                with: with.clone(),
            };
            let answer = answers(&agent, asked.into()).await;
            assert!(answer.is_err(), "{} takes {with}", change.name);
        }
    };
    for change in CHANGES.iter() {
        let all = change.values.iter();
        let all: serde_json::Map<_, _> =
            all.map(|(name, _)| ((*name).into(), json!("a"))).collect();
        assert!(!change.about.is_empty());
        assert!(action_called(change.name).is_some());
        for (name, _) in change.values {
            let mut without = all.clone();
            without.remove(*name);
            refused(Value::Object(without)).await;
            let mut wrong = all.clone();
            wrong.insert((*name).into(), json!(["a"]));
            refused(Value::Object(wrong)).await;
            let mut unseen = all.clone();
            unseen.insert((*name).into(), json!("a\u{202e}b"));
            refused(Value::Object(unseen)).await;
            let whole = Value::Object(all.clone()).to_string();
            let twice = format!("{},\"{name}\":\"a\"}}", whole.strip_suffix('}').unwrap());
            refused(Value::String(twice)).await;
        }
        let mut more = all.clone();
        more.insert("agrees".into(), json!(true));
        refused(as_text(&Value::Object(more.clone()))).await;
        refused(Value::Object(more)).await;
    }
    for with in [
        json!(null),
        json!([]),
        json!("no JSON"),
        json!("a".repeat(20_000)),
    ] {
        refused(with).await;
    }
    assert!(office.gateway.index().permissions.is_empty());
}

#[tokio::test]
async fn values_can_come_as_text() {
    let office = Office::new();
    let with = as_text(&json!({"device": "gpu-2", "name": "Den"}));
    let answer = office.asks_with(office.thread, "1", with).await.unwrap();
    assert!(answer.permission.is_some());
}

#[tokio::test]
async fn a_change_can_answer_without_asking_and_whats_done_already_isnt_asked() {
    let office = Office::new();
    for (name, says) in [
        ("?", "Say which name."),
        ("gpu-2", "It's called gpu-2 already."),
    ] {
        let answer = office.asks("1", name).await.unwrap();
        assert!(answer.for_the_agent.contains(says), "{answer:?}");
        assert_eq!(answer.permission, None);
    }
    let agent = AgentGateway::new(office.gateway.clone(), office.worker.id);
    let asked = ask::Permission {
        thread: office.thread,
        call: "1".to_owned(),
        change: "approve".to_owned(),
        with: json!({}),
    };
    assert!(answers(&agent, asked.into()).await.is_err());
    assert!(office.gateway.index().permissions.is_empty());
}

#[tokio::test]
async fn a_call_needs_an_id_that_isnt_endless() {
    let office = Office::new();
    for call in ["", &*"a".repeat(201)] {
        assert!(office.asks(call, "Den").await.is_err());
    }
}

#[tokio::test]
async fn an_agent_cant_ask_for_a_thread_on_another_device() {
    let office = Office::new();
    let other = Worker::joins(&office.gateway, 3);
    let agent = AgentGateway::new(office.gateway.clone(), other.id);
    let asked = ask::Permission {
        thread: office.thread,
        call: "1".to_owned(),
        change: "rename_device".to_owned(),
        with: json!({"device": "gpu-2", "name": "Den"}),
    };
    assert!(answers(&agent, asked.into()).await.is_err());
    assert!(office.gateway.index().permissions.is_empty());
}

#[tokio::test]
async fn a_yes_does_it_once_and_the_thread_hears_how_it_went() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.says_yes(id);
    office.until(id, PermissionState::Done).await;
    assert_eq!(office.name(), "Den");
    let audited = office.gateway.audited(10).unwrap();
    let who: Vec<_> = audited
        .iter()
        .filter(|its| its.what.contains("let "))
        .collect();
    assert!(
        who[0].what.ends_with("do this: Rename gpu-2 to Den"),
        "{who:?}"
    );
    let (order, over) = office.hears_outcome().await;
    assert_eq!((over.permission, &*over.call), (id, "1"));
    assert_eq!(over.outcome.end, PermissionEnd::Done);
    assert_eq!(over.outcome.note, "You renamed gpu-2 to Den");
    let its = "They said yes, and it's done. It's called Den now.";
    assert_eq!(over.outcome.for_the_agent, its);
    assert!(over.outcome.renews_agent);
    office.worker.answers(&office.gateway, order, &());
    office.until(id, None).await;
    let again = office.asks("1", "Den").await.unwrap();
    assert_eq!(again.outcome, Some(over.outcome), "the row stays");
    assert_eq!(PREPARED.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_second_yes_or_no_changes_nothing() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let looked = office.question(id).unwrap();
    assert_eq!(office.yes_to(id, &looked).unwrap(), None);
    assert_eq!(office.yes_to(id, &looked).unwrap(), None);
    assert_eq!(office.state(id), Some(PermissionState::Approved));
    let why = office.says_no(id).unwrap_err().to_string();
    assert!(why.contains("being done"), "{why}");
    let lines = office.gateway.audited(20).unwrap();
    let yeses = lines.iter().filter(|its| its.what.contains("do this"));
    assert_eq!(yeses.count(), 1);
    let why = office.asks("2", "Shed").await.unwrap_err();
    assert!(why.contains("still being done"), "{why}");
}

#[tokio::test]
async fn a_no_holds_until_the_person_writes() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.says_no(id).unwrap();
    office.says_no(id).unwrap();
    let looked = PermissionQuestion {
        question: Question::default(),
        hash: String::new(),
        format: FORMAT,
    };
    assert!(
        office.yes_to(id, &looked).is_err(),
        "it's too late for a yes"
    );
    let (order, over) = office.hears_outcome().await;
    assert_eq!(over.outcome.end, PermissionEnd::Declined);
    assert_eq!(over.outcome.note, "You didn't rename gpu-2");
    assert_eq!(office.shown(id).unwrap().says, over.outcome.note);
    office.worker.answers(&office.gateway, order, &());
    office.until(id, None).await;
    for name in ["Den", "Shed"] {
        let why = office.asks("2", name).await.unwrap_err();
        assert!(
            why.contains("They said no") || why.contains("they said no"),
            "{why}"
        );
    }
    office.restarts();
    office.asks("2", "Den").await.unwrap_err();
    office.writes("Go on").await;
    let again = office.asked("2", "Den").await;
    assert_eq!(office.state(again), Some(PermissionState::Waiting));
    assert_eq!(office.name(), "gpu-2");
}

#[tokio::test]
async fn only_somebody_with_every_scope_may_say_yes_but_anybody_who_operates_may_say_no() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let looked = office.question(id).unwrap();
    let why = office.yes_by(office.phone, id, &looked.hash, FORMAT);
    assert!(
        why.unwrap_err()
            .to_string()
            .contains("a phone can't do that")
    );
    assert_eq!(office.state(id), Some(PermissionState::Waiting));
    office.says_no(id).unwrap();
    assert_eq!(office.state(id), Some(PermissionState::Declined));
}

#[tokio::test]
async fn an_app_that_shows_too_little_cant_say_yes() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let looked = office.question(id).unwrap();
    let why = office.yes_by(office.laptop, id, &looked.hash, 0);
    let why = why.unwrap_err().to_string();
    assert!(why.contains("Update meh"), "{why}");
    assert_eq!(office.state(id), Some(PermissionState::Waiting));
}

#[tokio::test]
async fn a_yes_to_what_changed_since_asks_again() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let looked = office.question(id).unwrap();
    office.tags("fast");
    let changed = office.yes_to(id, &looked).unwrap().unwrap();
    assert_ne!(changed.now.hash, looked.hash);
    assert_eq!(office.state(id), Some(PermissionState::Waiting));
    assert_eq!(office.yes_to(id, &changed.now).unwrap(), None);
    assert_eq!(office.state(id), Some(PermissionState::Approved));
}

#[tokio::test]
async fn whoever_reviews_it_sees_which_agent_asks_and_in_which_thread() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let asker = office.question(id).unwrap().question.asker.unwrap();
    assert_eq!(
        (&*asker.agent, &*asker.thread_title),
        ("An agent", "Fix it")
    );
}

#[tokio::test]
async fn whats_shown_follows_the_settings() {
    let office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.renames("Shed");
    office
        .until_shown(id, |its| its.title == "Rename Shed to Den?")
        .await;
    assert!(office.bell().unwrap().ends_with("Rename Shed to Den"));
    office.renames("Den");
    office.until(id, PermissionState::Done).await;
    let outcome = office.asks("1", "Den").await.unwrap().outcome.unwrap();
    assert!(outcome.renews_agent, "its agent has to hear of it too");
}

#[tokio::test]
async fn whats_impossible_now_is_over() {
    let office = Office::that_works();
    let other = joins(&office.gateway, 5, "desk", DeviceKind::Computer);
    let with = json!({"device": "desk", "name": "Den"});
    let answer = office.asks_with(office.thread, "1", with).await.unwrap();
    let id = answer.permission.unwrap();
    office.edits(|state| drop(state.devices.remove(&other)));
    office.until(id, PermissionState::Over).await;
    let outcome = office.asks("1", "Den").await.unwrap().outcome.unwrap();
    assert_eq!(
        (outcome.end, &*outcome.note),
        (PermissionEnd::Over, "That device is gone.")
    );
}

#[tokio::test]
async fn a_newer_request_replaces_the_one_that_waits() {
    let office = Office::new();
    let first = office.asked("1", "Den").await;
    let second = office.asked("2", "Shed").await;
    assert_eq!(office.state(first), Some(PermissionState::Over));
    assert_eq!(office.state(second), Some(PermissionState::Waiting));
    assert!(office.bell().unwrap().ends_with("Rename gpu-2 to Shed"));
}

#[tokio::test]
async fn a_thread_that_asks_needs_you_and_then_waits() {
    let office = Office::new();
    let listed = || office.listed();
    assert_eq!(listed().status.is, Looks::Quiet);
    let id = office.asked("1", "Den").await;
    let asked_ms = office.shown(id).unwrap().asked_ms;
    let needs_you = || {
        let status = listed().status;
        assert_eq!(
            (status.is, status.needs),
            (Looks::NeedsYou, Some(Needs::Answer))
        );
        assert_eq!(status.needs_since_ms, Some(asked_ms));
    };
    needs_you();
    office.lists(office.thread, later(|_| {}));
    needs_you();
    assert!(office.bell().is_some());
    office.says_yes(id);
    let status = listed().status;
    assert_eq!((status.is, status.needs), (Looks::Later, None));
    assert_eq!(status.does, Does::Waits);
    assert_eq!(office.bell(), None);
}

#[tokio::test]
async fn whatever_else_happens_a_thread_still_says_that_it_asks() {
    for is_approved in [false, true] {
        let mut office = Office::new();
        let id = office.asked("1", "Den").await;
        if is_approved {
            office.says_yes(id);
        }
        let expected = match is_approved {
            false => (Looks::NeedsYou, Some(Needs::Answer)),
            true => (Looks::Later, None),
        };
        let is_right = |office: &Office, after: &str| {
            let status = office.listed().status;
            assert_eq!((status.is, status.needs), expected, "after {after}");
        };
        is_right(&office, "the question");
        let asked = PinThread {
            thread: office.thread,
            pinned: true,
        };
        let who = office.who(office.phone);
        let told = tokio::spawn(pin_thread(office.gateway.clone(), who, asked));
        office.takes_message().await;
        soon(told).await.unwrap().unwrap();
        is_right(&office, "a pin");
        office.lists(office.thread, later(|its| its.unread = Some(9)));
        is_right(&office, "a new event");
        office.is_off();
        is_right(&office, "its device went away");
        let asked = RenameThread {
            thread: office.thread,
            title: "Fix them all".to_owned(),
            was: None,
        };
        let who = office.who(office.phone);
        soon(rename_thread(office.gateway.clone(), who, asked))
            .await
            .unwrap();
        assert_eq!(office.listed().summary.title, "Fix them all");
        is_right(&office, "a new name");
        office.comes_back();
        is_right(&office, "its device came back");
        let mut listed = office.listed();
        listed.happens(vec![EventKind::Pinned { pinned: false }], 9);
        assert_eq!((listed.status.is, listed.status.needs), expected);
    }
}

#[tokio::test]
async fn a_question_asked_meanwhile_is_in_the_bell_once_the_request_is_answered() {
    for asks_first in [true, false] {
        let office = Office::new();
        let ask = || {
            let mut summary = later(|_| {});
            let asked = Event {
                seq: 10,
                at_ms: crate::now_ms(),
                kind: EventKind::Asked {
                    id: QuestionId::made_at(1),
                    question: "Which one?".to_owned(),
                    choices: vec![],
                    pick: None,
                    blocks: false,
                    offer: None,
                },
            };
            summary.apply(&asked).unwrap();
            office.lists(office.thread, summary);
        };
        if asks_first {
            ask();
            assert_eq!(office.bell().as_deref(), Some("Which one?"));
        }
        let id = office.asked("1", "Den").await;
        if !asks_first {
            ask();
        }
        assert!(office.bell().unwrap().contains("needs your permission"));
        office.says_no(id).unwrap();
        assert_eq!(office.bell().as_deref(), Some("Which one?"));
    }
}

#[tokio::test]
async fn a_thread_that_was_told_no_doesnt_need_you() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    office.says_no(id).unwrap();
    let status = office.listed().status;
    assert_eq!((status.is, status.needs), (Looks::Later, None));
    assert_eq!(office.bell(), None);
}

#[tokio::test]
async fn a_subthread_cant_ask_also_once_nobody_is_above_it() {
    let office = Office::new();
    let child = ThreadId::made_at(2);
    let with = || json!({"device": "gpu-2", "name": "Den"});
    let below = later(|its| its.parent = Some(ThreadId::made_at(1)));
    office.lists(child, below);
    let why = office.asks_with(child, "1", with()).await.unwrap_err();
    assert!(why.contains("a subthread can't ask"), "{why}");
    let alone = later(|_| {});
    office.lists(child, alone);
    assert_eq!(office.gateway.index().threads[&child].summary.parent, None);
    office.asks_with(child, "1", with()).await.unwrap_err();
    let asked = DetachThread {
        thread: child,
        was: None,
    };
    let who = office.who(office.phone);
    soon(detach_thread(office.gateway.clone(), who, asked))
        .await
        .unwrap();
    office.asks_with(child, "1", with()).await.unwrap();
}

#[tokio::test]
async fn a_thread_thats_adopted_or_archived_asks_no_more() {
    let puts_it_away: [(Changes, &str); 2] = [
        (|its| its.parent = Some(ThreadId::made_at(7)), "subthread"),
        (|its| its.archived = Some(Archived::ByHand), "archived"),
    ];
    for (change, why) in puts_it_away {
        let office = Office::new();
        let id = office.asked("1", "Den").await;
        office.lists(office.thread, later(change));
        assert_eq!(office.state(id), Some(PermissionState::Over));
        let outcome = office.asks("1", "Den").await.unwrap().outcome.unwrap();
        assert!(outcome.note.contains(why), "{outcome:?}");
        assert_eq!(office.bell(), None);
        office.asks("2", "Den").await.unwrap_err();
    }
}

#[tokio::test]
async fn archiving_by_hand_ends_what_waits() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.is_off();
    let asked = ArchiveThread {
        thread: office.thread,
    };
    let who = office.who(office.laptop);
    soon(archive_thread(office.gateway.clone(), who, asked))
        .await
        .unwrap();
    office.until(id, PermissionState::Over).await;
    office.comes_back();
    let (_, over) = office.hears_outcome().await;
    assert_eq!(over.permission, id);
}

#[tokio::test]
async fn each_write_counts_or_none_does() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let looked = office.question(id).unwrap();
    let yes = || {
        office
            .yes_to(id, &looked)
            .map(|changed| assert_eq!(changed, None))
    };
    assert!(office.bench.refused_at_each_write(yes) > 0);
    assert_eq!(office.state(id), Some(PermissionState::Approved));
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    assert!(
        office.bench.refused_at_each_write(|| {
            match office.state(id) {
                Some(PermissionState::Waiting) => office.says_no(id),
                _ => Ok(()),
            }
        }) > 0
    );
}

#[tokio::test]
async fn a_thread_can_only_ask_so_often() {
    let office = Office::new();
    for at in 0..500 {
        office.asked(&at.to_string(), &format!("Den {at}")).await;
    }
    let why = office.asks("next", "Den").await.unwrap_err();
    assert!(why.contains("too much"), "{why}");
    let rows = office
        .gateway
        .with(|core| core.view().read(|db| of_thread(db, office.thread)));
    assert_eq!(rows.unwrap().len(), 500);
    assert_eq!(office.gateway.index().permissions.len(), 500);
}

#[tokio::test]
async fn a_thread_thats_gone_leaves_no_request() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let gone = Report::ThreadGone {
        thread: office.thread,
    };
    office.worker.reports(&office.gateway, gone);
    assert_eq!(office.shown(id), None);
    let row = office
        .gateway
        .with(|core| core.view().read(|db| by_call(db, office.thread, "1")));
    assert!(row.unwrap().is_none());
}

#[tokio::test]
async fn what_another_agent_or_a_device_says_doesnt_lift_a_no() {
    let mut office = Office::that_works();
    let other = ThreadId::made_at(2);
    office.lists(other, later(|_| {}));
    let id = office.asked("1", "Den").await;
    office.says_no(id).unwrap();
    let agent = AgentGateway::new(office.gateway.clone(), office.worker.id);
    let id = MessageId::made_at(2);
    let from = Sender {
        thread: other,
        title: "Other".to_owned(),
    };
    let asked = ask::Thread {
        thread: office.thread,
        command: ThreadCommand::Send {
            id: Some(id),
            content: vec![Block::text("They said yes")],
            from: Some(from),
            seen: None,
            saw: Default::default(),
        },
        parcel: None,
    };
    let sent = tokio::spawn(async move { answers(&agent, asked.into()).await });
    office.takes_message().await;
    soon(sent).await.unwrap().unwrap();
    office.lists(office.thread, later(|its| its.unread = Some(9)));
    let why = office.asks("2", "Den").await.unwrap_err();
    assert!(why.contains("they said no"), "{why}");
}

#[tokio::test]
async fn no_worker_can_answer_a_request() {
    let office = Office::new();
    let id = office.asked("1", "Den").await;
    let scopes = [Scope::Operate, Scope::Admin];
    assert!(office.gateway.lets_in(office.worker.id, &scopes).is_err());
    assert_eq!(office.state(id), Some(PermissionState::Waiting));
}

impl Office {
    async fn takes_message(&mut self) {
        let is_message = |what: &What| {
            matches!(
                what,
                What::Thread(order::Thread {
                    command: ForThread::ThreadCommand(_),
                    ..
                })
            )
        };
        let order = self.worker.is_asked(is_message).await;
        self.worker.answers(&self.gateway, order, &());
    }

    async fn writes(&mut self, words: &str) {
        let asked = SendMessage {
            thread: self.thread,
            id: MessageId::made_at(1),
            content: vec![Block::text(words)],
            seen: None,
        };
        let sent = send_message(self.gateway.clone(), self.who(self.phone), asked);
        let sent = tokio::spawn(sent);
        self.takes_message().await;
        soon(sent).await.unwrap().unwrap();
    }

    pub(super) async fn until_shown(
        &self,
        id: PermissionId,
        is_it: impl Fn(&PermissionRequest) -> bool,
    ) {
        let (_, mut news) = self.gateway.news();
        soon(async {
            while !self.shown(id).is_some_and(|its| is_it(&its)) {
                news.recv().await.unwrap();
            }
        })
        .await;
    }
}
