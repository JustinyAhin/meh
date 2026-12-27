use super::*;

#[test]
fn finished_thread_alerts_only_when_user_was_away_before_arrival() {
    let came = 60 * MINUTE_MS;
    let status = |used: u64, now: u64| FinishedStatus::of(came, used * MINUTE_MS, now * MINUTE_MS);
    assert_eq!(status(61, 61), FinishedStatus::AlreadySeen);
    assert_eq!(
        status(61, 90),
        FinishedStatus::AlreadySeen,
        "you left later"
    );
    assert_eq!(
        status(58, 60),
        FinishedStatus::PendingRead,
        "you may just be reading"
    );
    assert_eq!(status(58, 63), FinishedStatus::ReadyToAlert);
    assert_eq!(status(20, 60), FinishedStatus::ReadyToAlert);
}
