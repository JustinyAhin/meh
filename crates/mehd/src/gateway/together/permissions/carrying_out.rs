use super::{
    changes::action_called, delivering, found, is_moot, look_again, looks_at_all_again, saves,
};
use crate::gateway::{
    Gateway, Result, View,
    base::work::{Did, Next},
    components::threads::schedule_job,
    shared::permissions::{Applied, GuardedAction, Look, Moot, approved, one},
};
use meh_link::{
    answer::Failure,
    api::work::{Key, Kind},
};
use meh_proto::id::PermissionId;
use std::time::Duration;
use tokio::time::timeout;

const ALL_THAT_WAIT: &str = "waiting";
const PREPARES_WITHIN: Duration = Duration::from_secs(5 * 60);
const TOOK_TOO_LONG: &str = "it took too long";
const CHANGED_SINCE: &str = "something it depends on changed since you said yes";

pub enum CarriedOut {
    Done,
    IsMoot(Moot),
    WaitsAgain(String),
}

pub async fn carry_out<A: GuardedAction>(gateway: Gateway, id: PermissionId) -> Result<CarriedOut> {
    let Some(approval) = gateway.with(|core| approved::<A>(&core.view(), id))? else {
        return Ok(CarriedOut::Done);
    };
    let look = Look::new(gateway.clone());
    let prepared = timeout(PREPARES_WITHIN, A::prepare(&look, &approval)).await;
    let prepared = prepared.unwrap_or_else(|_| Err(Failure::from(TOOK_TOO_LONG).into()));
    gateway.with(|core| {
        core.view().still_works()?;
        let applied = prepared.and_then(|its| core.apply_approved(approval, its));
        Ok(match applied {
            Ok(Applied::Done(_)) => CarriedOut::Done,
            Ok(Applied::Moot(moot)) => CarriedOut::IsMoot(moot),
            Ok(Applied::Changed) => CarriedOut::WaitsAgain(CHANGED_SINCE.to_owned()),
            Err(error) => CarriedOut::WaitsAgain(error.to_string()),
        })
    })
}

pub fn carries_out(view: &mut View, id: PermissionId) {
    let key = Key::new(Kind::Permissions, id.to_string());
    schedule_job(view, key, move |gateway| does(gateway, id));
}

pub fn looks_again(view: &mut View) {
    let key = Key::new(Kind::Permissions, ALL_THAT_WAIT);
    schedule_job(view, key, async |gateway: Gateway| {
        gateway.with(looks_at_all_again);
        Ok(Next::Never)
    });
}

async fn does(gateway: Gateway, id: PermissionId) -> Did {
    let request = gateway.with(|core| core.view().read(|db| one(db, id)))?;
    let Some(kind) = request.and_then(|its| action_called(its.action())) else {
        return Ok(Next::Never);
    };
    let did = (kind.carry_out)(gateway.clone(), id).await?;
    gateway.with(|core| {
        let mut request = found(&core.view(), id)?;
        match did {
            CarriedOut::Done => {}
            CarriedOut::IsMoot(moot) => is_moot(core, request, &moot)?,
            CarriedOut::WaitsAgain(why) => {
                request.waits_again(&why);
                saves(core, &request)?;
                look_again(core, id)?;
            }
        }
        delivering::after_the_yes(core, id)?;
        Ok(Next::Never)
    })
}
