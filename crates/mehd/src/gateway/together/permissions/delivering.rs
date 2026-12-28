use crate::{
    gateway::{
        Core, Gateway, GatewayError, Keep, Result, Step, View, While,
        base::work::{Did, Next},
        components::{
            notifications,
            permissions::{gives_up, is_delivered, is_forgotten},
            threads::{is_thread_missing, schedule_job_after_hello},
        },
        shared::{
            api::{Reached, where_it_runs},
            permissions::{StoredRequest, one},
            threads::Turned,
        },
        together::threads::GIVES_UP_AFTER,
    },
    now_ms,
};
use meh_link::{
    answer::FailureKind,
    api::{
        What, for_thread, order,
        permissions::PermissionState,
        work::{Key, Kind},
    },
};
use meh_proto::id::{DeviceId, PermissionId, ThreadId};
use std::time::Duration;

const NOTED_WITHIN: Duration = Duration::from_secs(11 * 60);

fn over(view: &View, is_it: impl Fn(ThreadId) -> bool) -> Vec<(PermissionId, ThreadId)> {
    let all = view.index().permissions.iter();
    let over = all.filter(|(_, its)| {
        let is_over = matches!(
            its.state,
            PermissionState::Done | PermissionState::Declined | PermissionState::Over
        );
        is_over && is_it(its.thread)
    });
    over.map(|(id, its)| (*id, its.thread)).collect()
}

pub fn follow(view: &mut View) {
    for (id, thread) in over(view, |_| true) {
        schedule(view, id, thread);
    }
}

pub fn follow_threads(view: &mut View, turned: &[Turned]) {
    let is_it = |thread| turned.iter().any(|its| its.thread == thread);
    for (id, thread) in over(view, is_it) {
        schedule(view, id, thread);
    }
}

pub fn delivers_there(view: &mut View, device: DeviceId) {
    let is_there = |thread| where_it_runs(view, thread).is_ok_and(|its| its == device);
    for (id, thread) in over(view, is_there) {
        schedule(view, id, thread);
    }
}

pub fn delivers(view: &mut View, request: &StoredRequest) {
    schedule(view, request.id(), request.thread());
}

fn schedule(view: &mut View, id: PermissionId, thread: ThreadId) {
    if let Ok(device) = where_it_runs(view, thread) {
        let key = Key::new(Kind::PermissionOutcomes, id.to_string());
        schedule_job_after_hello(view, key, device, move |gateway| deliver(gateway, id));
    }
}

pub fn after_the_yes(core: &mut Core, id: PermissionId) -> Result<()> {
    let view = core.view();
    let Some(request) = view.read(|db| one(db, id))? else {
        return Ok(());
    };
    if view.index().threads.contains_key(&request.thread()) {
        if request.outcome().is_some() {
            delivers(&mut core.view(), &request);
        }
        return Ok(());
    }
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        is_forgotten(step, id)
    })
}

fn outcome(gateway: &Gateway, id: PermissionId) -> Result<Option<(DeviceId, What)>> {
    gateway.with(|core| {
        let view = core.view();
        let request = view.read(|db| one(db, id))?;
        let Some(request) = request.filter(StoredRequest::is_open) else {
            return Ok(None);
        };
        let Some(outcome) = request.outcome().cloned() else {
            return Ok(None);
        };
        let device = where_it_runs(&view, request.thread())?;
        let command = for_thread::PermissionOver {
            permission: id,
            call: request.call().to_owned(),
            outcome,
        };
        let what = order::Thread::new(request.thread(), command).into();
        Ok(Some((device, what)))
    })
}

fn settles(
    core: &mut Core,
    id: PermissionId,
    change: fn(&mut Step, PermissionId) -> Result<Option<StoredRequest>>,
) -> Result<()> {
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        let Some(its) = change(step, id)?.filter(|its| !its.is_open()) else {
            return Ok(());
        };
        let Some(before) = step.index().threads.get(&its.thread()).cloned() else {
            return Ok(());
        };
        let mut now = before.clone();
        now.asks_permission(None);
        let turned = Turned {
            thread: its.thread(),
            before: Some(before),
            now,
        };
        notifications::threads_changed(step, &[turned])
    })
}

fn waits_for_its_note(gateway: &Gateway, id: PermissionId) -> Result<Option<Next>> {
    gateway.with(|core| {
        let view = core.view();
        let Some(request) = view.read(|db| one(db, id))? else {
            return Ok(Some(Next::Never));
        };
        let Some(told_ms) = request.told_ms() else {
            return Ok(None);
        };
        let device = where_it_runs(&view, request.thread())?;
        let Some(hello_ms) = view.said_hello_ms(device) else {
            return Ok(Some(Next::Never));
        };
        let until_ms = told_ms.max(hello_ms) + NOTED_WITHIN.as_millis() as u64;
        if now_ms() < until_ms {
            return Ok(Some(Next::At(until_ms)));
        }
        settles(core, id, gives_up)?;
        Ok(Some(Next::Never))
    })
}

fn is_missing(gateway: &Gateway, id: PermissionId, device: DeviceId) -> Result<()> {
    gateway.with(|core| {
        let view = core.view();
        let Some(request) = view.read(|db| one(db, id))? else {
            return Ok(());
        };
        let has_moved = where_it_runs(&view, request.thread()).is_ok_and(|its| its != device);
        if has_moved {
            delivers(&mut core.view(), &request);
            return Ok(());
        }
        core.save(While::ItsTheGateway, Keep::ForSure, |step| {
            is_forgotten(step, id)
        })
    })
}

fn is_too_old(error: &GatewayError) -> bool {
    matches!(error, GatewayError::Worker(why) if why.kind == FailureKind::TooOld)
}

async fn deliver(gateway: Gateway, id: PermissionId) -> Did {
    if let Some(next) = waits_for_its_note(&gateway, id)? {
        return Ok(next);
    }
    let Some((device, what)) = outcome(&gateway, id)? else {
        return Ok(Next::Never);
    };
    match gateway.reaches(None, device, what, GIVES_UP_AFTER).await {
        Reached::Not | Reached::Lost => {}
        Reached::Answered(Err(error)) if is_too_old(&error) => {}
        Reached::Answered(Err(error)) if is_thread_missing(&error) => {
            is_missing(&gateway, id, device)?
        }
        Reached::Answered(Err(error)) => return Err(error.into()),
        Reached::Answered(Ok(_)) => {
            gateway.with(|core| settles(core, id, is_delivered))?;
            return Ok(waits_for_its_note(&gateway, id)?.unwrap_or(Next::Never));
        }
    }
    Ok(Next::Never)
}
