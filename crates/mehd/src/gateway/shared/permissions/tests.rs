use super::*;
use crate::gateway::{
    GatewayError,
    bench::{Bench, joins},
    components::notifications,
    shared::access::Moving,
};
use meh_link::{api::members::RemoveDevice, pairing::DeviceKind};
use serde::Deserialize;
use std::collections::BTreeSet;

const ASKS: &str = "Rename the gateway?";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Rename {
    name: String,
}

impl GuardedAction for Rename {
    const NAME: &'static str = "rename";
    const SCOPES: &'static [Scope] = &[Scope::Manage, Scope::Admin];
    type Prepared = String;

    fn subject(&self) -> String {
        self.name.to_lowercase()
    }

    fn prompt(&self, _: &View) -> std::result::Result<Prompt, Moot> {
        Err(Moot::Gone(ASKS.to_owned()))
    }

    async fn prepare(look: &Look, approval: &Approval<Self>) -> Result<String> {
        let by = approval.by();
        let who = look.settings(|settings| settings.device_name(by));
        Ok(format!("{who} says {}", approval.action().name))
    }

    fn apply(step: &mut Step, approval: Approval<Self>, ready: String) -> Result<Outcome> {
        let by = approval.by();
        step.edit(|state| {
            state.devices.get_mut(&by).unwrap().name = approval.into_action().name;
            Ok(())
        })?;
        Ok(Outcome {
            says: ready,
            renews_agent: false,
        })
    }
}

fn rename() -> Rename {
    Rename {
        name: "Desk".into(),
    }
}

#[test]
fn only_scopes_of_clients_can_guard_an_action() {
    use Scope::{Admin, App, Manage, Operate, Work};
    for scopes in [&[Operate][..], &[Manage, Admin], &[App]] {
        assert!(can_guard(scopes), "{scopes:?}");
    }
    assert!(!can_guard(&[]));
    assert!(!can_guard(&[Admin, Work]));
    let others = Scope::ALL
        .iter()
        .filter(|its| ![Operate, Manage, Admin, App].contains(its));
    for scope in others {
        assert!(!can_guard(&[*scope]), "{scope:?}");
    }
}

#[test]
fn a_yes_needs_every_scope_of_its_action() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let request = PermissionId::made_at(1);
    let phone = joins(gateway, 8, "phone", DeviceKind::Phone);
    let laptop = joins(gateway, 9, "laptop", DeviceKind::App);
    let approvals = |device| {
        let caller = gateway.lets_in(device, &[Scope::Manage]).unwrap();
        gateway.with(|core| {
            let view = core.view();
            [
                approve_by_hand(&view, &caller, rename()),
                approve(&view, &caller, rename(), request),
            ]
        })
    };
    for refused in approvals(phone) {
        let why = refused.unwrap_err().to_string();
        assert!(why.contains("a phone can't do that"), "{why}");
    }
    let [by_hand, approved] = approvals(laptop).map(Result::unwrap);
    assert_eq!((by_hand.by(), by_hand.request()), (laptop, None));
    assert_eq!((approved.by(), approved.request()), (laptop, Some(request)));
    assert_eq!(approved.action(), &rename());
}

#[tokio::test]
async fn whats_approved_is_done_in_the_name_of_who_said_yes() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let laptop = joins(gateway, 9, "laptop", DeviceKind::App);
    let caller = gateway.lets_in(laptop, &[Scope::Admin]).unwrap();
    let approval = gateway.with(|core| {
        let view = core.view();
        assert_eq!(rename().prompt(&view), Err(Moot::Gone(ASKS.to_owned())));
        approve_by_hand(&view, &caller, rename()).unwrap()
    });
    let look = Look::new(gateway.clone());
    let ready = Rename::prepare(&look, &approval).await.unwrap();
    assert_eq!(gateway.index().state.devices[&laptop].name, "laptop");
    let outcome = gateway.with(|core| core.apply_approved(approval, ready));
    assert_eq!(outcome.unwrap().says, "laptop says Desk");
    assert_eq!(gateway.index().state.devices[&laptop].name, "Desk");
    assert_eq!(
        (Rename::NAME, rename().subject()),
        ("rename", "desk".into())
    );
}

#[test]
fn a_yes_isnt_taken_from_who_is_out_or_lacks_a_scope_or_during_a_move() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let script = joins(gateway, 8, "script", DeviceKind::Script);
    let caller = gateway.lets_in(script, &[Scope::Manage]).unwrap();
    let says_yes = || {
        gateway.with(|core| {
            let view = core.view();
            let approved = approve(&view, &caller, rename(), PermissionId::made_at(1));
            let by_hand = approve_by_hand(&view, &caller, rename());
            assert_eq!(approved.is_ok(), by_hand.is_ok());
            approved.map(drop)
        })
    };
    let edits = |edit: fn(&mut meh_link::shared::Device)| {
        let edits = |state: &mut State| edit(state.devices.get_mut(&script).unwrap());
        bench.edits(edits).unwrap();
    };
    says_yes().unwrap();

    edits(|its| its.may = Some(["read", "operate", "manage"].map(str::to_owned).into()));
    let why = says_yes().unwrap_err().to_string();
    assert!(why.contains("turned off for this device"), "{why}");
    edits(|its| its.may = None);
    says_yes().unwrap();

    edits(|its| its.suspended = Some(its.suspended_at(1)));
    assert!(matches!(says_yes(), Err(GatewayError::Suspended)));
    edits(|its| its.suspended = None);
    says_yes().unwrap();

    let moves = |moving| gateway.core().moves(moving);
    for moving in [
        Moving::Taking,
        Moving::From(script),
        Moving::To("desk".into()),
    ] {
        moves(moving);
        assert!(matches!(says_yes(), Err(GatewayError::Moving(_))));
    }
    moves(Moving::No);
    says_yes().unwrap();

    let nothing_named = gateway.with(|core| core.view().admits_all(&caller, &[]));
    nothing_named.unwrap_err();
    gateway.set(RemoveDevice { device: script }).unwrap();
    assert!(matches!(says_yes(), Err(GatewayError::NotPaired)));
}

#[test]
fn what_a_device_can_never_do_is_said_before_whats_turned_off() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let phone = joins(gateway, 8, "phone", DeviceKind::Phone);
    let turns_off_manage = |state: &mut State| {
        let its = state.devices.get_mut(&phone).unwrap();
        its.may = Some(BTreeSet::from(["read", "operate"].map(str::to_owned)));
    };
    let caller = gateway.lets_in(phone, &[Scope::Operate]).unwrap();
    bench.edits(turns_off_manage).unwrap();
    let whys = [[Scope::Manage, Scope::Admin], [Scope::Admin, Scope::Manage]].map(|scopes| {
        let why = gateway.with(|core| core.view().admits_all(&caller, &scopes));
        why.unwrap_err().to_string()
    });
    assert_eq!(whys[0], whys[1]);
    assert!(whys[0].contains("a phone can't do that"), "{}", whys[0]);
}

#[test]
fn only_a_yes_by_hand_counts_as_using_the_device_when_its_done() {
    for request in [None, Some(PermissionId::made_at(1))] {
        let bench = Bench::new();
        let gateway = &bench.gateway;
        let laptop = joins(gateway, 9, "laptop", DeviceKind::App);
        let caller = gateway.lets_in(laptop, &[Scope::Admin]).unwrap();
        gateway.with(|core| {
            let approval = checked(&core.view(), &caller, rename(), request).unwrap();
            core.apply_approved(approval, String::new()).unwrap();
            let was_used = core
                .view()
                .mine::<notifications::State>()
                .has_heard_of(laptop);
            assert_eq!(was_used, request.is_none());
        });
    }
}
