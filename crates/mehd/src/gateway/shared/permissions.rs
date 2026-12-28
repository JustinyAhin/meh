mod prompted;
mod stored;
#[cfg(test)]
mod tests;

pub use prompted::{asker, hash, sentence};
pub use stored::{
    ApprovedRequest, Asked, StoredRequest, TABLES, by_call, forget, is_subthread, of_thread, one,
    open, set_subthread,
};

use super::access::Caller;
use crate::gateway::{Gateway, Part, Result, Step, View};
use meh_link::{
    api::{
        Scope,
        permissions::{PermissionState, Question},
    },
    shared::{State, setting::CantSet},
};
use meh_proto::id::{DeviceId, PermissionId};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

pub trait GuardedAction: Serialize + DeserializeOwned + Send + Sync + 'static {
    const NAME: &'static str;
    const SCOPES: &'static [Scope];
    type Prepared: Send;

    fn subject(&self) -> String;

    fn prompt(&self, view: &View) -> std::result::Result<Prompt, Moot>;

    fn prepare(
        look: &Look,
        approval: &Approval<Self>,
    ) -> impl Future<Output = Result<Self::Prepared>> + Send;

    fn apply(step: &mut Step, approval: Approval<Self>, ready: Self::Prepared) -> Result<Outcome>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub title: String,
    pub doing: String,
    pub done: String,
    pub declined: String,
    pub question: Question,
    pub basis: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moot {
    Done(String),
    Gone(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub says: String,
    pub renews_agent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    Done(Outcome),
    Moot(Moot),
    Changed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnyAction {
    name: &'static str,
    values: Value,
    subject: String,
    scopes: &'static [Scope],
}

impl AnyAction {
    pub fn new<A: GuardedAction>(action: &A) -> Self {
        Self {
            name: A::NAME,
            values: serde_json::json!(action),
            subject: action.subject(),
            scopes: A::SCOPES,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn values(&self) -> &Value {
        &self.values
    }
}

pub enum Leads {
    Asks(AnyAction),
    Answers(String),
}

#[derive(Debug)]
pub struct Approval<A> {
    action: A,
    by: DeviceId,
    request: Option<PermissionId>,
}

impl<A> Approval<A> {
    pub fn action(&self) -> &A {
        &self.action
    }

    pub fn into_action(self) -> A {
        self.action
    }

    pub fn by(&self) -> DeviceId {
        self.by
    }

    pub fn request(&self) -> Option<PermissionId> {
        self.request
    }
}

const fn can_guard(scopes: &[Scope]) -> bool {
    let mut at = 0;
    while at < scopes.len() {
        let is_for_a_client = matches!(
            scopes[at],
            Scope::Operate | Scope::Manage | Scope::Admin | Scope::App
        );
        if !is_for_a_client {
            return false;
        }
        at += 1;
    }
    !scopes.is_empty()
}

fn checked<A: GuardedAction>(
    view: &View,
    caller: &Caller,
    action: A,
    request: Option<PermissionId>,
) -> Result<Approval<A>> {
    const {
        assert!(
            can_guard(A::SCOPES),
            "SCOPES needs at least one of operate, manage, admin and app, and nothing else"
        )
    };
    view.admits_all(caller, A::SCOPES)?;
    Ok(Approval {
        action,
        by: caller.device(),
        request,
    })
}

pub fn approve<A: GuardedAction>(
    view: &View,
    caller: &Caller,
    request: &StoredRequest,
    prompt: &Prompt,
) -> Result<ApprovedRequest> {
    let is_it = request.action() == A::NAME && request.state() == PermissionState::Waiting;
    let action = serde_json::from_value(request.values().clone()).ok();
    let action: A = action.filter(|_| is_it).ok_or(CantSet::Gone("request"))?;
    let approval = checked(view, caller, action, Some(request.id()))?;
    let hash = prompted::hash_of::<A>(request.values(), prompt);
    Ok(request.clone().with_approval(&approval, hash))
}

pub fn approved<A: GuardedAction>(view: &View, id: PermissionId) -> Result<Option<Approval<A>>> {
    let request = view.read(|db| one(db, id))?;
    Ok(request.and_then(|its| its.approved_as()))
}

pub fn approve_by_hand<A: GuardedAction>(
    view: &View,
    caller: &Caller,
    action: A,
) -> Result<Approval<A>> {
    checked(view, caller, action, None)
}

pub fn no_longer_applies<A: GuardedAction>(
    view: &View,
    approval: &Approval<A>,
) -> Result<Option<Applied>> {
    let Some(id) = approval.request else {
        return Ok(None);
    };
    let request = view.read(|db| one(db, id))?;
    let approved = request.as_ref().and_then(StoredRequest::approved_hash);
    Ok(match approval.action.prompt(view) {
        Err(moot) => Some(Applied::Moot(moot)),
        Ok(now) => {
            let now = prompted::hash_of::<A>(&serde_json::json!(approval.action), &now);
            (approved != Some(&*now)).then_some(Applied::Changed)
        }
    })
}

pub fn apply<A: GuardedAction>(
    step: &mut Step,
    approval: Approval<A>,
    prepared: A::Prepared,
) -> Result<Outcome> {
    let request = approval.request;
    let outcome = A::apply(step, approval, prepared)?;
    if let Some(request) = request {
        stored::is_done(step, request, &outcome)?;
    }
    Ok(outcome)
}

pub trait Readable: Part {
    type Data;

    fn data(&self) -> &Self::Data;
}

pub struct Look {
    gateway: Gateway,
}

impl Look {
    pub fn new(gateway: Gateway) -> Self {
        Self { gateway }
    }

    pub fn settings<T>(&self, reads: impl FnOnce(&State) -> T) -> T {
        let Self { gateway } = self;
        gateway.with(|core| reads(&core.view().index().state))
    }

    pub fn data<P: Readable, T>(&self, reads: impl FnOnce(&P::Data) -> T) -> T {
        let Self { gateway } = self;
        gateway.with(|core| reads(core.view().mine::<P>().data()))
    }
}
