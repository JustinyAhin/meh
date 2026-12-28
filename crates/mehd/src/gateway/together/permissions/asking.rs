use super::{
    changes::{action_called, change_called},
    opened, refused,
};
use crate::{
    gateway::{
        Core, Gateway, GatewayError, Result, View,
        components::permissions::is_subthread,
        shared::permissions::{
            AnyAction, Asked, Leads, Look, Moot, StoredRequest, asker, by_call, sentence,
        },
    },
    now_ms,
};
use meh_link::api::{
    ask,
    permissions::{PermissionAnswer, PermissionState},
};
use meh_proto::id::{ProjectId, ThreadId};

const LONGEST_CALL: usize = 200;
const NO_CALL: &str = "a request needs the ID of its tool call";
const FROM_A_SUBTHREAD: &str = "a subthread can't ask for permission. Say in your result what's needed, and the thread above can ask";
const IS_ARCHIVED: &str = "this thread is archived";
const THEY_WERE_ASKED: &str = "They've been asked, and may answer much later. You'll hear how it went, so do something else or end your turn.";
const ITS_BEING_DONE: &str = "They said yes, and it's being done. You'll hear how it went.";

fn answer(view: &View, request: &StoredRequest) -> PermissionAnswer {
    let title = request.title();
    let agent = asker(view.index(), request.thread()).agent;
    let outcome = request.outcome().cloned();
    let for_the_agent = match request.state() {
        PermissionState::Waiting => format!("{THEY_WERE_ASKED} What for: {title}."),
        PermissionState::Approved => ITS_BEING_DONE.to_owned(),
        _ => outcome
            .as_ref()
            .map(|its| its.for_the_agent.clone())
            .unwrap_or_default(),
    };
    PermissionAnswer {
        permission: Some(request.id()),
        note: format!(
            "{agent} needs your permission: {title}. Update meh to answer, or do it in Settings."
        ),
        for_the_agent,
        outcome,
    }
}

fn answered(for_the_agent: String) -> PermissionAnswer {
    PermissionAnswer {
        for_the_agent,
        ..PermissionAnswer::default()
    }
}

fn known(view: &View, thread: ThreadId, call: &str) -> Result<Option<PermissionAnswer>> {
    let request = view.read(|db| by_call(db, thread, call))?;
    Ok(request.map(|its| answer(view, &its)))
}

fn may_ask(view: &View, thread: ThreadId) -> Result<ProjectId> {
    view.still_works()?;
    let listed = view.index().threads.get(&thread);
    let listed = listed.ok_or(GatewayError::NoThread)?;
    if listed.summary.archived.is_some() {
        return Err(refused(IS_ARCHIVED));
    }
    if is_subthread(view, thread)? {
        return Err(refused(FROM_A_SUBTHREAD));
    }
    Ok(listed.project)
}

pub async fn ask(gateway: &Gateway, asked: ask::Permission) -> Result<PermissionAnswer> {
    let ask::Permission {
        thread,
        call,
        change,
        with,
    } = asked;
    if call.is_empty() || call.len() > LONGEST_CALL {
        return Err(refused(NO_CALL));
    }
    let project = gateway.with(|core| {
        let view = core.view();
        match known(&view, thread, &call)? {
            Some(answer) => Ok(Err(answer)),
            None => may_ask(&view, thread).map(Ok),
        }
    })?;
    let project = match project {
        Ok(project) => project,
        Err(answer) => return Ok(answer),
    };
    let change = change_called(&change).ok_or_else(|| refused("there's no change of that name"))?;
    let look = Look::new(gateway.clone());
    match change.leads(look, project, with).await? {
        Leads::Answers(text) => Ok(answered(text)),
        Leads::Asks(action) => gateway.with(|core| asks(core, (thread, call), action)),
    }
}

fn asks(
    core: &mut Core,
    (thread, call): (ThreadId, String),
    action: AnyAction,
) -> Result<PermissionAnswer> {
    let view = core.view();
    if let Some(answer) = known(&view, thread, &call)? {
        return Ok(answer);
    }
    may_ask(&view, thread)?;
    let kind = action_called(action.name()).ok_or_else(|| refused("nothing does that"))?;
    let prompt = match (kind.prompt)(action.values(), &view)? {
        Ok(prompt) => prompt,
        Err(Moot::Done(why)) => {
            return Ok(answered(format!(
                "There's nothing to ask. {}",
                sentence(&why)
            )));
        }
        Err(Moot::Gone(why)) => return Err(refused(why)),
    };
    let asked = Asked {
        thread,
        call,
        asked_ms: now_ms(),
    };
    let request = StoredRequest::new(asked, action.clone(), &prompt);
    opened(core, &action, &request)?;
    Ok(answer(&core.view(), &request))
}
