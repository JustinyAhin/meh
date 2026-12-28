use super::*;
use meh_link::answer::FailureKind;

impl Office {
    pub(super) async fn hears_outcome(&mut self) -> (u64, for_thread::PermissionOver) {
        loop {
            let its = self.worker.next_order().await;
            if let What::Thread(order::Thread {
                command: ForThread::PermissionOver(over),
                ..
            }) = its.what
            {
                return (its.id, over);
            }
        }
    }

    pub(super) fn has_noted(&self, order: u64, is_noted: bool) {
        let receipt = OutcomeReceipt { is_noted };
        self.worker.answers(&self.gateway, order, &receipt);
    }

    fn kept(&self) -> bool {
        let row = |db: &_| by_call(db, self.thread, "1");
        self.gateway
            .with(|core| core.view().read(row))
            .unwrap()
            .is_some()
    }
}

async fn declined(office: &Office) -> PermissionId {
    let id = office.asked("1", "Den").await;
    office.says_no(id).unwrap();
    id
}

#[tokio::test]
async fn an_outcome_waits_for_a_device_thats_away() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.is_off();
    office.says_no(id).unwrap();
    assert_eq!(office.state(id), Some(PermissionState::Declined));
    office.comes_back();
    let (order, over) = office.hears_outcome().await;
    assert_eq!(over.permission, id);
    office.has_noted(order, true);
    office.until(id, None).await;
}

#[tokio::test]
async fn an_outcome_nobody_answered_goes_again() {
    let mut office = Office::that_works();
    let id = declined(&office).await;
    let (_, first) = office.hears_outcome().await;
    office.is_off();
    office.comes_back();
    let (order, second) = office.hears_outcome().await;
    assert_eq!(first, second);
    office.has_noted(order, true);
    office.until(id, None).await;
    assert!(office.kept());
}

#[tokio::test]
async fn an_older_device_hears_it_once_its_updated() {
    let mut office = Office::that_works();
    let id = declined(&office).await;
    let (order, _) = office.hears_outcome().await;
    let too_old = Failure::new(FailureKind::TooOld, "Update meh.");
    office.worker.refuses(&office.gateway, order, too_old);
    office.is_off();
    office.comes_back();
    let (order, _) = office.hears_outcome().await;
    office.has_noted(order, true);
    office.until(id, None).await;
}

#[tokio::test]
async fn a_thread_that_isnt_there_is_forgotten_with_its_request() {
    let mut office = Office::that_works();
    let id = declined(&office).await;
    let (order, _) = office.hears_outcome().await;
    let missing = Failure::new(FailureKind::NoThread, "No such thread.");
    office.worker.refuses(&office.gateway, order, missing);
    office.until(id, None).await;
    assert!(!office.kept());
}

#[tokio::test]
async fn a_device_knows_the_new_settings_before_its_agent_starts_anew() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.says_yes(id);
    let mut is_renamed = false;
    loop {
        match office.worker.next_order().await.what {
            What::State(order::State { state }) => {
                is_renamed |= state.devices[&office.worker.id].name == "Den";
            }
            What::Thread(order::Thread {
                command: ForThread::PermissionOver(over),
                ..
            }) => {
                assert!(over.outcome.renews_agent);
                assert!(is_renamed, "the settings come first");
                return;
            }
            _ => {}
        }
    }
}

impl Office {
    fn names(&self, id: PermissionId, seq: u64) {
        let mut summary = its();
        (summary.seq, summary.permission) = (seq, Some(id));
        self.lists(self.thread, summary);
    }

    fn says_done(&self, seq: u64) {
        let mut summary = its();
        (summary.seq, summary.unread) = (seq, Some(seq));
        summary.unread_because = Some("It ended.".to_owned());
        self.lists(self.thread, summary);
    }

    async fn is_told(&mut self) -> PermissionId {
        let id = self.asked("1", "Den").await;
        self.names(id, 8);
        self.says_no(id).unwrap();
        let (order, _) = self.hears_outcome().await;
        self.has_noted(order, false);
        let told = async || {
            let row = |db: &_| by_call(db, self.thread, "1");
            let row = self.gateway.with(|core| core.view().read(row)).unwrap();
            row.unwrap().told_ms()
        };
        meh_testing::until(told, Option::is_some).await;
        id
    }
}

#[tokio::test]
async fn a_request_stays_until_its_thread_has_the_outcomes_note() {
    let mut office = Office::that_works();
    let id = office.is_told().await;
    let mut named = its();
    (named.seq, named.permission, named.unread) = (9, Some(id), Some(9));
    named.unread_because = Some("It ended.".to_owned());
    office.lists(office.thread, named);
    assert_eq!(office.state(id), Some(PermissionState::Declined));
    let status = office.listed().status;
    assert_eq!(status.is, meh_proto::thread::State::Later);
    assert!(!status.is_unread);
    let unread = || office.gateway.index().notifications.unread;
    assert!(
        !unread().contains_key(&office.thread),
        "nothing rings meanwhile"
    );
    office.says_done(10);
    assert_eq!(office.state(id), None);
    assert_eq!(office.listed().status.is, meh_proto::thread::State::Unread);
    assert!(unread().contains_key(&office.thread));
}

#[tokio::test]
async fn an_archived_thread_waits_for_no_note() {
    let mut office = Office::that_works();
    let id = office.is_told().await;
    let mut away = its();
    (away.seq, away.archived) = (9, Some(meh_proto::event::Archived::ByHand));
    office.lists(office.thread, away);
    assert_eq!(office.state(id), None);
}

#[tokio::test]
async fn a_note_that_never_comes_is_waited_for_only_while_its_device_is_there() {
    let mut office = Office::that_works();
    let id = office.is_told().await;
    office.changes_row(id, |row| row["progress"]["delivery"]["at_ms"] = json!(1));
    office.is_off();
    office.worker.comes_back(&office.gateway);
    let mut summary = its();
    (summary.seq, summary.permission) = (8, Some(id));
    office.says_hello(&[(office.thread, summary)]);
    meh_testing::comes_to_rest().await;
    assert_eq!(office.state(id), Some(PermissionState::Declined));
    office.gateway.with(|core| {
        core.links.get_mut(office.worker.id).unwrap().said_hello_ms = Some(1);
    });
    office.renames("Shed");
    office.until(id, None).await;
}

#[tokio::test]
async fn an_outcome_stays_until_its_noted_also_if_the_thread_never_named_it() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.says_yes(id);
    let (order, _) = office.hears_outcome().await;
    office.has_noted(order, false);
    meh_testing::comes_to_rest().await;
    assert_eq!(office.state(id), Some(PermissionState::Done));
    office.says_done(9);
    let (order, _) = office.hears_outcome().await;
    office.has_noted(order, true);
    office.until(id, None).await;
}

#[tokio::test]
async fn an_outcome_isnt_told_while_an_update_can_be_taken_back() {
    let mut office = Office::that_works();
    let held = office.gateway.holds_what_cant_go_back();
    let id = declined(&office).await;
    let again = office.asks("1", "Den").await.unwrap();
    assert_eq!((again.permission, again.outcome), (Some(id), None));
    assert!(again.for_the_agent.contains("They've been asked"));
    meh_testing::comes_to_rest().await;
    let is_outcome = |what: &What| matches!(what, What::Thread(its) if matches!(its.command, ForThread::PermissionOver(_)));
    assert!(office.worker.wasnt_asked(is_outcome));
    drop(held);
    let (order, over) = office.hears_outcome().await;
    assert_eq!(over.outcome.end, PermissionEnd::Declined);
    office.has_noted(order, true);
    office.until(id, None).await;
    let held = office.gateway.holds_what_cant_go_back();
    let again = office.asks("1", "Den").await.unwrap();
    assert_eq!(again.outcome, Some(over.outcome), "its device has it");
    drop(held);
}
