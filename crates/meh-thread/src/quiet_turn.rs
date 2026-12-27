use meh_proto::event::{Event, EventKind, WaitEnd};

pub const WAKE_QUIET_HINT: &str = "The person didn't ask for this turn. If there's nothing in it \
     for them, call stay_quiet and end your turn.";

#[must_use]
pub fn can_stay_quiet(turn: &[Event]) -> bool {
    !turn.iter().any(|event| {
        matches!(
            event.kind,
            EventKind::UserMessage { queued: false, .. }
                | EventKind::Delivered { .. }
                | EventKind::Asked { .. }
                | EventKind::Answered {
                    queued: false,
                    from: None,
                    ..
                }
                | EventKind::SecretAsked(_)
                | EventKind::SecretGiven { .. }
                | EventKind::SecretDeclined { .. }
                | EventKind::GoalEdited { .. }
                | EventKind::GoalResumed { .. }
                | EventKind::GoalStuck { .. }
                | EventKind::GoalOver { .. }
                | EventKind::Replied { .. }
        )
    })
}

#[must_use]
pub fn is_quiet_turn(turn: &[Event], stayed_quiet: bool) -> bool {
    if !can_stay_quiet(turn) {
        return false;
    }
    if stayed_quiet {
        return true;
    }
    let (mut has_answer, mut has_begun, mut has_news) = (false, false, false);
    for event in turn {
        match &event.kind {
            EventKind::AgentMessage { .. } => has_answer = true,
            EventKind::TurnStarted => has_begun = true,
            kind => has_news |= !has_begun && is_news(kind),
        }
    }
    !has_answer && has_news
}

fn is_news(kind: &EventKind) -> bool {
    match kind {
        EventKind::WaitOver { end, .. } => *end != WaitEnd::Cancelled,
        EventKind::PrChanged { note, .. } => !note.is_empty(),
        EventKind::SubthreadFinished { .. } => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
