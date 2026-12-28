mod asking;
mod carrying_out;
mod changes;
mod delivering;
#[cfg(test)]
mod tests;

pub use asking::ask;
pub use delivering::{delivers_there, follow_threads};

use crate::{
    gateway::{
        Core, Gateway, GatewayError, Keep, Result, Step, View, While,
        components::{
            notifications,
            permissions::{self as requests, opens},
        },
        shared::{
            access::Caller,
            api::Routes,
            permissions::{self, Moot, Prompt, StoredRequest, asker, hash},
            threads::Turned,
        },
    },
    log_error,
};
use carrying_out::carries_out;
use changes::{ActionKind, action_called};
use delivering::delivers;
use meh_link::{
    answer::Failure,
    api::{
        News,
        permissions::{
            ApprovePermission, ChangedPermission, DeclinePermission, GetPermission,
            PermissionQuestion, PermissionState,
        },
    },
    shared::setting::CantSet,
};
use meh_proto::id::{PermissionId, ThreadId};

const NEWER: &str = "This needs a newer meh on your gateway";
const CHANGED: &str = "This changed since you looked at it";
const TOO_OLD_TO_SHOW: &str = "this app can't show all of it. Update meh to answer";
const IS_BEING_DONE: &str = "somebody said yes already, and it's being done";

pub fn routes() -> Routes {
    Routes::default()
        .on(get_permission)
        .on(approve_permission)
        .on(decline_permission)
}

fn refused(why: impl Into<String>) -> GatewayError {
    Failure::from(why.into()).into()
}

fn found(view: &View, id: PermissionId) -> Result<StoredRequest> {
    let request = view.read(|db| permissions::one(db, id))?;
    Ok(request.ok_or(CantSet::Gone("request"))?)
}

fn note(request: &StoredRequest) -> String {
    let outcome = request.outcome();
    outcome.map_or_else(|| IS_BEING_DONE.to_owned(), |its| its.note.clone())
}

fn shown(
    view: &View,
    kind: &ActionKind,
    request: &StoredRequest,
    prompt: &Prompt,
) -> PermissionQuestion {
    let prompt = prompt
        .clone()
        .asked_by(asker(view.index(), request.thread()));
    PermissionQuestion {
        hash: hash(kind.name, kind.scopes, request.values(), &prompt),
        format: prompt.format(),
        question: prompt.question,
    }
}

fn is_told(step: &mut Step, request: &StoredRequest) -> Result<()> {
    let waits = request.state() == PermissionState::Waiting;
    let agent = asker(step.index(), request.thread()).agent;
    let text = waits.then(|| format!("{agent} needs your permission: {}", request.title()));
    notifications::permission_changed(step, request.thread(), request.id(), text)
}

fn save(step: &mut Step, request: &StoredRequest) -> Result<()> {
    request.save(step)?;
    is_told(step, request)
}

fn saves(core: &mut Core, request: &StoredRequest) -> Result<()> {
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        save(step, request)
    })?;
    if request.outcome().is_some() {
        delivers(&mut core.view(), request);
    }
    Ok(())
}

fn is_moot(core: &mut Core, mut request: StoredRequest, moot: &Moot) -> Result<()> {
    request.is_moot(moot);
    saves(core, &request)
}

async fn get_permission(
    gateway: Gateway,
    _: Caller,
    asked: GetPermission,
) -> Result<PermissionQuestion> {
    gateway.with(|core| {
        let view = core.view();
        let request = found(&view, asked.permission)?;
        if request.state() != PermissionState::Waiting {
            return Err(refused(note(&request)));
        }
        let kind = action_called(request.action()).ok_or_else(|| refused(NEWER))?;
        match (kind.prompt)(request.values(), &view)? {
            Ok(prompt) => Ok(shown(&view, kind, &request, &prompt)),
            Err(moot) => {
                let (Moot::Done(why) | Moot::Gone(why)) = &moot;
                let why = refused(permissions::sentence(why));
                is_moot(core, request, &moot)?;
                Err(why)
            }
        }
    })
}

async fn approve_permission(
    gateway: Gateway,
    caller: Caller,
    asked: ApprovePermission,
) -> Result<Option<ChangedPermission>> {
    gateway.with(|core| {
        let view = core.view();
        let request = found(&view, asked.permission)?;
        match request.state() {
            PermissionState::Waiting => {}
            PermissionState::Approved | PermissionState::Done => return Ok(None),
            PermissionState::Declined | PermissionState::Over | PermissionState::Unknown => {
                return Err(refused(note(&request)));
            }
        }
        let kind = action_called(request.action()).ok_or_else(|| refused(NEWER))?;
        view.admits_all(&caller, kind.scopes)?;
        let prompt = match (kind.prompt)(request.values(), &view)? {
            Ok(prompt) => prompt,
            Err(moot) => {
                is_moot(core, request, &moot)?;
                return match moot {
                    Moot::Done(_) => Ok(None),
                    Moot::Gone(why) => Err(refused(permissions::sentence(&why))),
                };
            }
        };
        let now = shown(&view, kind, &request, &prompt);
        if asked.format < now.format {
            return Err(refused(TOO_OLD_TO_SHOW));
        }
        if asked.hash != now.hash {
            let why = CHANGED.to_owned();
            return Ok(Some(ChangedPermission { why, now }));
        }
        let approved = (kind.approve)(&view, &caller, &request, &prompt)?;
        let agent = asker(view.index(), request.thread()).agent;
        core.act(&caller, Keep::ForSure, |step| {
            approved.save(step)?;
            notifications::permission_changed(step, request.thread(), request.id(), None)?;
            step.log_anyway(format!("let {agent} do this: {}", prompt.title));
            Ok(())
        })?;
        carries_out(&mut core.view(), request.id());
        Ok(None)
    })
}

async fn decline_permission(
    gateway: Gateway,
    caller: Caller,
    asked: DeclinePermission,
) -> Result<()> {
    gateway.with(|core| {
        let view = core.view();
        let mut request = found(&view, asked.permission)?;
        match request.state() {
            PermissionState::Waiting => {}
            PermissionState::Approved => return Err(refused(IS_BEING_DONE)),
            _ => return Ok(()),
        }
        let agent = asker(view.index(), request.thread()).agent;
        request.is_declined();
        core.act(&caller, Keep::ForSure, |step| {
            save(step, &request)?;
            step.log_anyway(format!("didn't let {agent} do this: {}", request.title()));
            Ok(())
        })?;
        delivers(&mut core.view(), &request);
        Ok(())
    })
}

fn opened(core: &mut Core, action: &permissions::AnyAction, new: &StoredRequest) -> Result<()> {
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        opens(step, action, new)?;
        is_told(step, new)
    })?;
    follow(&mut core.view());
    Ok(())
}

pub fn may_ask_again(core: &mut Core, thread: ThreadId) -> Result<()> {
    let all = core.view().read(|db| permissions::of_thread(db, thread))?;
    if !all.into_iter().any(|mut its| its.may_be_asked_again()) {
        return Ok(());
    }
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        requests::may_ask_again(step, thread)
    })
}

pub fn threads_changed(step: &mut Step, turned: &[Turned]) -> Result<Option<Vec<Turned>>> {
    let changed = requests::threads_changed(step, turned)?;
    for request in &changed {
        is_told(step, request)?;
    }
    if changed.iter().all(StoredRequest::is_open) {
        return Ok(None);
    }
    let mut turned = turned.to_vec();
    for its in &mut turned {
        let named = its.now.permission.map(|its| its.id);
        let is_settled = |its: &StoredRequest| !its.is_open() && named == Some(its.id());
        if changed.iter().any(is_settled) {
            its.now.asks_permission(None);
        }
    }
    Ok(Some(turned))
}

pub fn show(view: &mut View) {
    let all = match view.read(permissions::open) {
        Ok(all) => all,
        Err(error) => {
            meh_telemetry::report!(error, "couldn't read the permission requests");
            return;
        }
    };
    for its in &all {
        if its.state() == PermissionState::Approved {
            carries_out(view, its.id());
        }
        if !view.index().threads.contains_key(&its.thread()) {
            continue;
        }
        let agent = asker(view.index(), its.thread()).agent;
        let mut request = its.shown(&agent);
        if its.outcome().is_none() && action_called(its.action()).is_none() {
            request.state = PermissionState::Unknown;
            request.trouble = Some(permissions::sentence(NEWER));
        }
        view.show(News::Permission {
            permission: its.id(),
            request: Some(Box::new(request)),
        });
    }
    follow(view);
}

pub fn follow(view: &mut View) {
    let all = view.index().permissions.iter();
    let open: Vec<_> = all.map(|(id, its)| (*id, its.state)).collect();
    if open
        .iter()
        .any(|(_, state)| *state == PermissionState::Waiting)
    {
        carrying_out::looks_again(view);
    }
    delivering::follow(view);
}

fn look_again(core: &mut Core, id: PermissionId) -> Result<()> {
    let view = core.view();
    let Some(mut request) = view.read(|db| permissions::one(db, id))? else {
        return Ok(());
    };
    let kind = action_called(request.action());
    let Some(kind) = kind.filter(|_| request.state() == PermissionState::Waiting) else {
        return Ok(());
    };
    match (kind.prompt)(request.values(), &view)? {
        Err(moot) => is_moot(core, request, &moot),
        Ok(prompt) => {
            let before = request.clone();
            request.is_now(&prompt);
            match request == before {
                true => Ok(()),
                false => saves(core, &request),
            }
        }
    }
}

fn looks_at_all_again(core: &mut Core) {
    let all = core.view().index().permissions.clone();
    for (id, its) in all {
        if its.state == PermissionState::Waiting {
            let looked = look_again(core, id);
            log_error("couldn't look at a permission request again", looked);
        }
    }
}
