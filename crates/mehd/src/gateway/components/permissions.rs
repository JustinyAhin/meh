use crate::gateway::{
    GatewayError, Result, Step, View,
    shared::{
        permissions::{self, AnyAction, StoredRequest},
        threads::Turned,
    },
};
use meh_link::{
    answer::Failure,
    api::permissions::{OutcomeReceipt, PermissionState},
};
use meh_proto::{
    id::{MessageId, PermissionId, ThreadId},
    thread::Summary,
};

const MOST_FOR_A_THREAD: usize = 500;
const MOST_UNANSWERED: usize = 5;
const PUT_AWAY: &str = "the thread was archived first";
const IS_GONE: &str = "the thread is gone";
const A_SUBTHREAD: &str = "it became a subthread, and those can't ask";
const TOO_MANY: &str = "this thread asked for too much already";
const NO_ANSWER_YET: &str = "you asked for several things, and they haven't answered yet. Don't ask for anything else until they answer or write to you: do something else or end your turn";
const IS_BEING_DONE: &str = "they said yes to your last request, and it's still being done. Ask again once you hear how it went";

fn refused(why: impl Into<String>) -> GatewayError {
    Failure::from(why.into()).into()
}

pub fn is_subthread(view: &View, thread: ThreadId) -> Result<bool> {
    let listed = view.index().threads.get(&thread);
    let has_a_parent = listed.is_some_and(|its| its.summary.parent.is_some());
    Ok(has_a_parent || view.read(|db| permissions::is_subthread(db, thread))?)
}

pub fn set_subthread(step: &mut Step, thread: ThreadId, is_one: bool) -> Result<()> {
    Ok(permissions::set_subthread(step.tx(), thread, is_one)?)
}

fn waiting_in(step: &Step, thread: ThreadId) -> Result<Option<StoredRequest>> {
    let all = step.index().permissions.iter();
    let may_wait = [PermissionState::Waiting, PermissionState::Unknown];
    let its = all.filter(|(_, its)| its.thread == thread && may_wait.contains(&its.state));
    for (id, _) in its {
        let its = permissions::one(step.tx(), *id)?;
        if let Some(its) = its.filter(|its| its.state() == PermissionState::Waiting) {
            return Ok(Some(its));
        }
    }
    Ok(None)
}

pub fn opens(step: &mut Step, action: &AnyAction, new: &StoredRequest) -> Result<()> {
    let all = permissions::of_thread(step.tx(), new.thread())?;
    if all.len() >= MOST_FOR_A_THREAD {
        return Err(refused(TOO_MANY));
    }
    if all
        .iter()
        .any(|its| its.state() == PermissionState::Approved)
    {
        return Err(refused(IS_BEING_DONE));
    }
    if let Some(no) = all.iter().find(|its| its.is_refusal_of(action)) {
        return Err(refused(format!(
            "they said no to this: {}. You can't ask for it again until they write to you",
            no.title()
        )));
    }
    if all.iter().filter(|its| its.is_unanswered()).count() >= MOST_UNANSWERED {
        return Err(refused(NO_ANSWER_YET));
    }
    for mut its in all {
        if its.state() == PermissionState::Waiting {
            its.is_replaced();
            its.save(step)?;
        }
    }
    new.save(step)
}

fn changes_each(step: &mut Step, thread: ThreadId, change: fn(&mut StoredRequest)) -> Result<()> {
    for before in permissions::of_thread(step.tx(), thread)? {
        let mut its = before.clone();
        change(&mut its);
        if its != before {
            its.save(step)?;
        }
    }
    Ok(())
}

pub fn is_answered(step: &mut Step, thread: ThreadId) -> Result<()> {
    changes_each(step, thread, StoredRequest::is_answered)
}

pub fn is_refused(step: &mut Step, thread: ThreadId) -> Result<()> {
    is_answered(step, thread)?;
    Ok(permissions::refuse_messages(step.tx(), thread)?)
}

pub fn has_to_mark(view: &View, thread: ThreadId, message: MessageId) -> Result<bool> {
    view.read(|db| {
        Ok(permissions::has_asked(db, thread)?
            && permissions::can_lift(db, thread, message)?.is_none())
    })
}

pub fn message_arrives(step: &mut Step, thread: ThreadId, message: MessageId) -> Result<()> {
    Ok(permissions::add_message(step.tx(), thread, message)?)
}

pub fn message_is_accepted(step: &mut Step, thread: ThreadId, message: MessageId) -> Result<()> {
    if permissions::can_lift(step.tx(), thread, message)? != Some(true) {
        return Ok(());
    }
    changes_each(step, thread, StoredRequest::may_be_asked_again)?;
    Ok(permissions::has_lifted(step.tx(), thread, message)?)
}

pub fn asks_the_same_again(step: &mut Step, request: &StoredRequest, call: &str) -> Result<()> {
    Ok(permissions::add_call(step.tx(), request, call)?)
}

pub fn waits_again(step: &mut Step, request: &mut StoredRequest, why: &str) -> Result<()> {
    request.waits_again(why);
    let thread = request.thread();
    let is_below = permissions::is_subthread(step.tx(), thread)?;
    let ends = match step.index().threads.get(&thread) {
        Some(listed) => cant_ask(&listed.summary, is_below),
        None => Some(IS_GONE),
    };
    if let Some(why) = ends {
        request.is_over(why);
    }
    Ok(())
}

fn cant_ask(summary: &Summary, is_below: bool) -> Option<&'static str> {
    match summary.archived {
        Some(_) => Some(PUT_AWAY),
        None if is_below || summary.parent.is_some() => Some(A_SUBTHREAD),
        None => None,
    }
}

pub fn threads_changed(step: &mut Step, turned: &[Turned]) -> Result<Vec<StoredRequest>> {
    let mut changed = vec![];
    for Turned {
        thread,
        before,
        now,
    } in turned
    {
        let is_below = now.summary.parent.is_some();
        if is_below && !permissions::is_subthread(step.tx(), *thread)? {
            set_subthread(step, *thread, true)?;
        }
        let named = before.as_ref().and_then(|its| its.summary.permission);
        if let Some(id) = named.filter(|_| now.summary.permission != named) {
            changed.extend(is_settled(step, id)?);
        }
        let was_archived = before
            .as_ref()
            .is_some_and(|its| its.summary.archived.is_some());
        if now.summary.archived.is_some() && !was_archived {
            for its in permissions::of_thread(step.tx(), *thread)? {
                changed.extend(is_settled(step, its.id())?);
            }
        }
        let Some(why) = cant_ask(&now.summary, is_below) else {
            continue;
        };
        if let Some(mut its) = waiting_in(step, *thread)? {
            its.is_over(why);
            its.save(step)?;
            changed.push(its);
        }
    }
    Ok(changed)
}

fn is_settled(step: &mut Step, id: PermissionId) -> Result<Option<StoredRequest>> {
    let its = permissions::one(step.tx(), id)?;
    let Some(mut its) = its.filter(|its| its.told_ms().is_some()) else {
        return Ok(None);
    };
    its.is_settled();
    its.save(step)?;
    Ok(Some(its))
}

pub fn thread_is_gone(step: &mut Step, thread: ThreadId) -> Result<()> {
    for its in permissions::of_thread(step.tx(), thread)? {
        if its.state() != PermissionState::Approved {
            its.goes(step)?;
        }
    }
    Ok(permissions::forget_messages(step.tx(), thread)?)
}

pub fn is_delivered(
    step: &mut Step,
    id: PermissionId,
    receipt: OutcomeReceipt,
) -> Result<Option<StoredRequest>> {
    let its = permissions::one(step.tx(), id)?;
    let Some(mut its) = its.filter(|its| its.outcome().is_some()) else {
        return Ok(None);
    };
    let listed = step.index().threads.get(&its.thread());
    let is_archived = listed.is_some_and(|its| its.summary.archived.is_some());
    match receipt.is_noted || is_archived {
        true => its.is_settled(),
        false => its.is_told(step.now_ms()),
    }
    its.save(step)?;
    Ok(Some(its))
}

pub fn gives_up(step: &mut Step, id: PermissionId) -> Result<Option<StoredRequest>> {
    is_settled(step, id)
}

pub fn is_forgotten(step: &mut Step, id: PermissionId) -> Result<()> {
    match permissions::one(step.tx(), id)? {
        Some(its) => its.goes(step),
        None => Ok(()),
    }
}
