#[cfg(test)]
mod tests;

use super::access::Caller;
use crate::gateway::{Gateway, Part, Result, Step, View};
use meh_link::{
    api::{Scope, permissions::Question},
    shared::State,
};
use meh_proto::id::{DeviceId, PermissionId};
use serde::{Serialize, de::DeserializeOwned};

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

fn approve<A: GuardedAction>(
    view: &View,
    caller: &Caller,
    action: A,
    request: PermissionId,
) -> Result<Approval<A>> {
    checked(view, caller, action, Some(request))
}

pub fn approve_by_hand<A: GuardedAction>(
    view: &View,
    caller: &Caller,
    action: A,
) -> Result<Approval<A>> {
    checked(view, caller, action, None)
}

pub fn apply<A: GuardedAction>(
    step: &mut Step,
    approval: Approval<A>,
    prepared: A::Prepared,
) -> Result<Outcome> {
    A::apply(step, approval, prepared)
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
