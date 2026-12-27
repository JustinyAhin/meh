use crate::gateway::{
    Gateway, GatewayError, Result,
    shared::{access::Caller, api::Routes},
};
use meh_link::{
    api::permissions::{
        ApprovePermission, ChangedPermission, DeclinePermission, GetPermission, PermissionQuestion,
    },
    shared::setting::CantSet,
};

pub fn routes() -> Routes {
    Routes::default()
        .on(get_permission)
        .on(approve_permission)
        .on(decline_permission)
}

fn is_gone() -> GatewayError {
    CantSet::Gone("request").into()
}

async fn get_permission(_: Gateway, _: Caller, _: GetPermission) -> Result<PermissionQuestion> {
    Err(is_gone())
}

async fn approve_permission(
    _: Gateway,
    _: Caller,
    _: ApprovePermission,
) -> Result<Option<ChangedPermission>> {
    Err(is_gone())
}

async fn decline_permission(_: Gateway, _: Caller, _: DeclinePermission) -> Result<()> {
    Err(is_gone())
}
