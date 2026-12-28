use super::*;
use crate::gateway::{
    Core,
    shared::{access::Moving, permissions::one},
};
use meh_link::api::members::RemoveDevice;

#[tokio::test]
async fn every_state_survives_a_restart() {
    let mut office = Office::new();
    let id = office.asked("1", "Den").await;
    let waiting = office.shown(id);
    office.restarts();
    assert_eq!(office.shown(id), waiting);
    assert_eq!(
        office.listed().status.is,
        meh_proto::thread::State::NeedsYou
    );
    assert!(office.bell().is_some());
    office.says_yes(id);
    let approved = office.shown(id);
    let its = approved.as_ref().unwrap();
    assert_eq!(
        (&*its.title, &*its.says),
        ("Renaming gpu-2 to Den", "You allowed this")
    );
    office.restarts();
    assert_eq!(office.shown(id), approved);
    office.works();
    office.until(id, PermissionState::Done).await;
    assert_eq!(office.name(), "Den");

    let mut office = Office::new();
    let id = office.asked("1", "Den").await;
    office.says_no(id).unwrap();
    let declined = office.shown(id);
    office.restarts();
    assert_eq!(office.shown(id), declined);
    office.works();
    let (_, over) = office.hears_outcome().await;
    assert_eq!(over.outcome.end, PermissionEnd::Declined);
}

#[tokio::test]
async fn whats_done_before_a_restart_isnt_done_again() {
    let mut office = Office::that_works();
    let id = office.asked("1", "Den").await;
    office.is_off();
    office.says_yes(id);
    office.until(id, PermissionState::Done).await;
    office.renames("Shed");
    office.restarts();
    office.works();
    let (_, over) = office.hears_outcome().await;
    assert_eq!(over.outcome.end, PermissionEnd::Done);
    assert_eq!(office.name(), "Shed");
    assert_eq!(PREPARED.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn what_fails_asks_again_and_says_why() {
    let office = Office::that_works();
    let id = office.asked("1", "broken").await;
    office.says_yes(id);
    office.until_trouble(id).await;
    let shown = office.shown(id).unwrap();
    assert_eq!(shown.state, PermissionState::Waiting);
    assert_eq!(shown.trouble.as_deref(), Some("The disk is full."));
    assert!(office.bell().is_some(), "it needs you again");
    assert_eq!(office.name(), "gpu-2");
    office.says_yes(id);
    office.until_trouble(id).await;
    assert_eq!(PREPARED.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn what_changes_while_its_prepared_asks_again() {
    let office = Office::that_works();
    let id = office.asked("1", "slow").await;
    office.says_yes(id);
    office.until_prepared().await;
    office.tags("fast");
    MAY_PREPARE.add_permits(1);
    office.until_trouble(id).await;
    assert_eq!(office.name(), "gpu-2");
    assert_eq!(office.state(id), Some(PermissionState::Waiting));
}

#[tokio::test]
async fn whats_done_by_hand_while_its_prepared_counts_as_done() {
    let office = Office::that_works();
    let id = office.asked("1", "slow").await;
    office.says_yes(id);
    office.until_prepared().await;
    office.renames("slow");
    MAY_PREPARE.add_permits(1);
    office.until(id, PermissionState::Done).await;
}

#[tokio::test]
async fn whoever_said_yes_can_be_gone_when_its_done() {
    for goes in [true, false] {
        let office = Office::that_works();
        let id = office.asked("1", "slow").await;
        let before = PREPARED.load(Ordering::SeqCst);
        office.says_yes(id);
        office.until_prepared_after(before).await;
        let device = office.laptop;
        match goes {
            true => office.gateway.set(RemoveDevice { device }).unwrap(),
            false => office.edits(|state| {
                let its = state.devices.get_mut(&device).unwrap();
                its.suspended = Some(its.suspended_at(1));
            }),
        }
        MAY_PREPARE.add_permits(1);
        office.until(id, PermissionState::Done).await;
        assert_eq!(office.name(), "slow");
    }
}

#[tokio::test]
async fn a_move_leaves_it_for_the_next_gateway() {
    let mut office = Office::that_works();
    let id = office.asked("1", "slow").await;
    office.says_yes(id);
    office.until_prepared().await;
    let still = office.gateway.holds_what_cant_go_back();
    office.gateway.core().moves(Moving::To("desk".into()));
    MAY_PREPARE.add_permits(1);
    soon(still.stands()).await;
    assert_eq!(office.state(id), Some(PermissionState::Approved));
    assert_eq!(office.name(), "gpu-2");
    MAY_PREPARE.add_permits(1);
    office.restarts();
    office.works();
    office.until(id, PermissionState::Done).await;
    assert_eq!(office.name(), "slow");
}

#[tokio::test]
async fn nothing_is_done_while_an_update_can_be_taken_back() {
    let office = Office::that_works();
    let held = office.gateway.holds_what_cant_go_back();
    let id = office.asked("1", "Den").await;
    office.says_yes(id);
    meh_testing::comes_to_rest().await;
    assert_eq!(PREPARED.load(Ordering::SeqCst), 0);
    drop(held);
    office.until(id, PermissionState::Done).await;
}

#[tokio::test]
async fn its_still_done_once_its_thread_is_gone_and_leaves_nothing() {
    let office = Office::that_works();
    let id = office.asked("1", "slow").await;
    office.says_yes(id);
    office.until_prepared().await;
    let gone = Report::ThreadGone {
        thread: office.thread,
    };
    office.worker.reports(&office.gateway, gone);
    MAY_PREPARE.add_permits(1);
    let row = async || {
        let read = |core: &mut Core| core.view().read(|db| one(db, id));
        office.gateway.with(read).unwrap()
    };
    meh_testing::until(row, Option::is_none).await;
    assert_eq!(office.name(), "slow");
    assert_eq!(office.shown(id), None);
}

impl Office {
    async fn until_trouble(&self, id: PermissionId) {
        self.until_shown(id, |its| its.trouble.is_some()).await;
    }

    async fn until_prepared(&self) {
        self.until_prepared_after(0).await;
    }

    async fn until_prepared_after(&self, before: usize) {
        let prepared = async || PREPARED.load(Ordering::SeqCst);
        meh_testing::until(prepared, |its| *its > before).await;
    }
}
