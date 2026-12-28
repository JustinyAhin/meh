use crate::gateway::{
    GatewayError, Result, Step, View,
    shared::{
        permissions::{self, AnyAction, StoredRequest},
        threads::Turned,
    },
};
use meh_link::{
    answer::Failure,
    api::{News, permissions::PermissionState},
};
use meh_proto::{
    id::{PermissionId, ThreadId},
    thread::Summary,
};

const MOST_FOR_A_THREAD: usize = 500;
const REPLACED: &str = "a newer request replaced it";
const PUT_AWAY: &str = "the thread was archived first";
const A_SUBTHREAD: &str = "it became a subthread, and those can't ask";
const TOO_MANY: &str = "this thread asked for too much already";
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
    let mut all = step.index().permissions.iter();
    let its = all.find(|(_, its)| its.thread == thread && its.state == PermissionState::Waiting);
    let Some((id, _)) = its else {
        return Ok(None);
    };
    Ok(permissions::one(step.tx(), *id)?)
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
    for mut its in all {
        if its.state() == PermissionState::Waiting {
            its.is_over(REPLACED);
            its.save(step)?;
        }
    }
    new.save(step)
}

pub fn may_ask_again(step: &mut Step, thread: ThreadId) -> Result<()> {
    for mut its in permissions::of_thread(step.tx(), thread)? {
        if its.may_be_asked_again() {
            its.save(step)?;
        }
    }
    Ok(())
}

pub fn threads_changed(step: &mut Step, turned: &[Turned]) -> Result<Vec<StoredRequest>> {
    let mut changed = vec![];
    for Turned { thread, now, .. } in turned {
        let is_below = now.summary.parent.is_some();
        if is_below && !permissions::is_subthread(step.tx(), *thread)? {
            set_subthread(step, *thread, true)?;
        }
        for id in settled_by(step, *thread, &now.summary) {
            changed.extend(is_settled(step, id)?);
        }
        let why = match now.summary.archived {
            Some(_) => PUT_AWAY,
            None if is_below => A_SUBTHREAD,
            None => continue,
        };
        if let Some(mut its) = waiting_in(step, *thread)? {
            its.is_over(why);
            its.save(step)?;
            changed.push(its);
        }
    }
    Ok(changed)
}

fn settled_by(step: &Step, thread: ThreadId, summary: &Summary) -> Vec<PermissionId> {
    let all = step.index().permissions.iter();
    let its = all.filter(|(id, its)| {
        let has_ended = !matches!(
            its.state,
            PermissionState::Waiting | PermissionState::Approved
        );
        its.thread == thread && has_ended && summary.permission != Some(**id)
    });
    its.map(|(id, _)| *id).collect()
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
            permissions::forget(step.tx(), its.id())?;
        }
    }
    Ok(())
}

pub fn is_delivered(step: &mut Step, id: PermissionId) -> Result<Option<StoredRequest>> {
    let its = permissions::one(step.tx(), id)?;
    let Some(mut its) = its.filter(|its| its.outcome().is_some()) else {
        return Ok(None);
    };
    let listed = step.index().threads.get(&its.thread());
    let still_names_it = listed.is_some_and(|its| its.summary.permission == Some(id));
    match still_names_it {
        true => its.is_told(step.now_ms()),
        false => its.is_settled(),
    }
    its.save(step)?;
    Ok(Some(its))
}

pub fn gives_up(step: &mut Step, id: PermissionId) -> Result<Option<StoredRequest>> {
    is_settled(step, id)
}

pub fn is_forgotten(step: &mut Step, id: PermissionId) -> Result<()> {
    permissions::forget(step.tx(), id)?;
    step.show(News::Permission {
        permission: id,
        request: None,
    });
    Ok(())
}
