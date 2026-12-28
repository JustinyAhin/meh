use super::Asked;
use crate::{
    linux::mock_shell::{draws, runs_in_a_window, until},
    over::Over,
    shell::Shell,
};
use gpui_kit::*;
use meh_client::{
    mock::Scenario,
    permissions::{PermissionRow, PermissionStage},
};
use meh_link::api::{News, permissions::PermissionState};
use meh_proto::id::{PermissionId, ThreadId};
use std::{prelude::v1::test, time::Duration};

const YES: &str = "over::permission::tests::only_a_second_look_says_yes_to_a_changed_request";
const PAGE: &str = "over::permission::tests::a_page_opens_the_dialog_and_answers_nothing";
const ELSEWHERE: &str = "over::permission::tests::an_answer_from_elsewhere_takes_the_yes_away";
const NEWER: &str = "over::permission::tests::what_it_cant_draw_gets_no_yes";
const READ: Duration = Duration::from_millis(700);

fn title_of(shell: &Shell) -> Option<&str> {
    match &shell.over {
        Some(Over::Dialog(dialog)) => dialog.question.as_ref().map(|it| it.title.as_str()),
        _ => None,
    }
}

fn can_approve(shell: &Shell) -> bool {
    matches!(&shell.over, Some(Over::Dialog(dialog)) if dialog.is_ready())
}

struct Its {
    shell: Entity<Shell>,
    window: AnyWindowHandle,
}

impl Its {
    fn does<T>(
        &self,
        cx: &mut AsyncApp,
        does: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> T,
    ) -> T {
        let shell = self.shell.clone();
        let done = self.window.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| does(shell, window, cx))
        });
        done.unwrap()
    }

    fn request(&self, name: &str, cx: &mut AsyncApp) -> (ThreadId, PermissionId) {
        self.does(cx, |shell, _, cx| {
            let index = &shell.hub.read(cx).index;
            let mut all = index.permissions.iter();
            let found = all.find(|(_, its)| its.title.contains(name));
            found
                .map(|(id, its)| (its.thread, *id))
                .expect("it's there")
        })
    }

    async fn reviews(&self, name: &str, cx: &mut AsyncApp) -> PermissionId {
        let (thread, permission) = self.request(name, cx);
        self.does(cx, |shell, window, cx| {
            shell.review_permission(thread, permission, window, cx);
        });
        permission
    }

    fn row(&self, permission: PermissionId, cx: &mut AsyncApp) -> Option<PermissionRow> {
        self.does(cx, |shell, _, cx| {
            shell.hub.read(cx).board.permission(permission)
        })
    }

    async fn waits(&self, what: &str, cx: &mut AsyncApp, is: impl Fn(&Shell, &App) -> bool) {
        let shell = self.shell.clone();
        until(cx, what, |cx| is(shell.read(cx), cx).then_some(())).await;
        draws(2, self.window, cx).await;
    }

    async fn shows(&self, title: &str, cx: &mut AsyncApp) {
        self.waits(title, cx, |shell, _| title_of(shell) == Some(title))
            .await;
    }

    fn title(&self, cx: &mut AsyncApp) -> Option<String> {
        self.does(cx, |shell, _, _| title_of(shell).map(str::to_owned))
    }

    async fn has_read_it(&self, cx: &mut AsyncApp) {
        cx.background_executor().timer(READ).await;
    }

    async fn presses(&self, key: &'static str, cx: &mut AsyncApp) {
        let pressed = Keystroke::parse(key).unwrap();
        self.does(cx, |shell, _, _| {
            shell
                .prompt_enter_guard
                .release_enter(std::time::Instant::now() - READ);
        });
        self.window
            .update(cx, |_, window, cx| window.dispatch_keystroke(pressed, cx))
            .unwrap();
        draws(2, self.window, cx).await;
    }

    fn is_asking(&self, cx: &mut AsyncApp) -> bool {
        self.does(cx, |shell, _, _| shell.over.is_some())
    }

    fn can_approve(&self, cx: &mut AsyncApp) -> bool {
        self.does(cx, |shell, _, _| can_approve(shell))
    }
}

#[test]
fn only_a_second_look_says_yes_to_a_changed_request() {
    runs_in_a_window(YES, Scenario::Permissions, async |shell, window, cx| {
        let its = Its { shell, window };
        draws(2, window, cx).await;
        let permission = its.reviews("Warehouse", cx).await;
        assert!(!its.can_approve(cx), "it isn't loaded");
        its.shows("Add Warehouse?", cx).await;
        its.presses("enter", cx).await;
        let stage = |cx: &mut AsyncApp| its.row(permission, cx).map(|row| row.stage);
        assert_eq!(stage(cx), Some(PermissionStage::Waiting), "it's too soon");

        its.has_read_it(cx).await;
        its.presses("enter", cx).await;
        its.shows("Replace Warehouse?", cx).await;
        its.presses("enter", cx).await;
        assert_eq!(stage(cx), Some(PermissionStage::Waiting), "it's new");
        assert!(its.is_asking(cx));

        its.has_read_it(cx).await;
        its.presses("enter", cx).await;
        its.waits("it closes", cx, |shell, _| shell.over.is_none())
            .await;
        assert_ne!(stage(cx), Some(PermissionStage::Waiting));
    });
}

#[test]
fn a_page_opens_the_dialog_and_answers_nothing() {
    runs_in_a_window(PAGE, Scenario::Permissions, async |shell, window, cx| {
        let its = Its { shell, window };
        draws(2, window, cx).await;
        let permission = its.reviews("Postgres", cx).await;
        its.shows("Add Postgres?", cx).await;
        its.has_read_it(cx).await;
        let (thread, other) = its.request("Calendar", cx);
        for key in ["Enter", " ", "Escape"] {
            its.does(cx, |shell, window, cx| {
                let source = crate::page_keys::KeySource::Conversation(thread);
                shell.key_from_page(source, key, Modifiers::default(), window, cx);
                shell.review_permission(thread, other, window, cx);
            });
            draws(3, window, cx).await;
            assert_eq!(its.title(cx).as_deref(), Some("Add Postgres?"), "{key}");
        }
        let row = its.row(permission, cx).unwrap();
        assert_eq!(row.stage, PermissionStage::Waiting);
        its.presses("escape", cx).await;
        assert!(!its.is_asking(cx));
        assert!(
            its.row(permission, cx).unwrap().can_review,
            "it still waits"
        );
    });
}

#[test]
fn an_answer_from_elsewhere_takes_the_yes_away() {
    runs_in_a_window(
        ELSEWHERE,
        Scenario::Permissions,
        async |shell, window, cx| {
            let its = Its { shell, window };
            draws(2, window, cx).await;
            let permission = its.reviews("Postgres", cx).await;
            its.shows("Add Postgres?", cx).await;
            its.has_read_it(cx).await;
            let says = |state: Option<PermissionState>, cx: &mut AsyncApp| {
                its.does(cx, |shell, _, cx| {
                    shell.hub.update(cx, |hub, cx| {
                        let mut request = hub.index.permissions.get(&permission).cloned();
                        request = state.zip(request).map(|(state, request)| {
                            meh_link::api::permissions::PermissionRequest { state, ..request }
                        });
                        let request = request.map(Box::new);
                        let news = News::Permission {
                            permission,
                            request,
                        };
                        hub.board.index.beneath(|index| index.apply(news));
                        cx.notify();
                    });
                });
            };
            says(Some(PermissionState::Approved), cx);
            draws(3, window, cx).await;
            assert!(its.is_asking(cx), "it stays, so you see why");
            assert!(!its.can_approve(cx));
            its.presses("enter", cx).await;
            let stage = its.row(permission, cx).unwrap().stage;
            assert_eq!(stage, PermissionStage::Approved);

            says(Some(PermissionState::Waiting), cx);
            its.shows("Add Postgres?", cx).await;
            its.waits("it can be read", cx, |shell, _| can_approve(shell))
                .await;
            says(None, cx);
            draws(3, window, cx).await;
            let is_over = its.does(cx, |shell, _, _| match &shell.over {
                Some(Over::Dialog(dialog)) => {
                    let review = dialog.review.as_ref().unwrap();
                    matches!(&review.asked, Asked::Over(words) if words == super::IS_ANSWERED)
                }
                _ => false,
            });
            assert!(is_over);
        },
    );
}

#[test]
fn what_it_cant_draw_gets_no_yes() {
    runs_in_a_window(NEWER, Scenario::Permissions, async |shell, window, cx| {
        let its = Its { shell, window };
        draws(2, window, cx).await;
        let _ = its.reviews("Mail", cx).await;
        assert!(!its.is_asking(cx), "the row has no Review");
        let permission = its.reviews("Postgres", cx).await;
        its.shows("Add Postgres?", cx).await;
        its.does(cx, |shell, _, _| {
            let Some(Over::Dialog(dialog)) = &mut shell.over else {
                panic!("it's open");
            };
            let review = dialog.review.as_mut().unwrap();
            if let Asked::Shown(asked) = &mut review.asked {
                asked.format += 1;
            }
        });
        its.has_read_it(cx).await;
        assert!(!its.can_approve(cx));
        its.presses("enter", cx).await;
        let row = its.row(permission, cx).unwrap();
        assert_eq!(row.stage, PermissionStage::Waiting);
    });
}
