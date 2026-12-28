use super::{
    super::super::{
        installing::{CheckedPackage, InstallExtension},
        repositories::offers,
        requests::{approve_install, install_approved},
    },
    *,
};
use crate::gateway::shared::permissions::{
    Applied, Approval, GuardedAction, Look, Moot, Outcome, Prompt, approve_by_hand,
};
use crate::gateway::{GatewayError, shared::access::Moving};
use meh_link::api::{extensions::AddFromRepository, members::RemoveDevice};

impl Home {
    fn wants(&self, name: &str) -> InstallExtension {
        let core = &mut *self.gateway().core();
        let view = core.view();
        let all = offers(view.mine(), &view.index().state);
        let its = all.into_iter().find(|its| its.id == own_id(name));
        let its = its.unwrap();
        InstallExtension {
            extension: its.id,
            package: its.mark,
            source: its.source.unwrap(),
        }
    }

    fn prompts(&self, action: &InstallExtension) -> std::result::Result<Prompt, Moot> {
        self.gateway().with(|core| action.prompt(&core.view()))
    }

    fn approves(&self, by: &Caller, action: InstallExtension) -> Approval<InstallExtension> {
        self.gateway()
            .with(|core| approve_by_hand(&core.view(), by, action).unwrap())
    }

    async fn prepares(&self, approval: &Approval<InstallExtension>) -> Result<CheckedPackage> {
        InstallExtension::prepare(&Look::new(self.gateway().clone()), approval).await
    }

    fn applies(
        &self,
        approval: Approval<InstallExtension>,
        checked: CheckedPackage,
    ) -> Result<Outcome> {
        let applied = self
            .gateway()
            .with(|core| core.apply_approved(approval, checked))?;
        match applied {
            Applied::Done(outcome) => Ok(outcome),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn it_asks_with_the_words_of_settings() {
    let home = Home::with(Folder::new().program("toy", "1")).await;
    let action = home.wants("toy");
    let prompt = home.prompts(&action).unwrap();
    assert_eq!(home.button("TOY").await.asks, Some(prompt.question));
    let from = &action.source.repository;
    assert_eq!(prompt.title, format!("Add TOY from {from}"));
    assert_eq!(prompt.done, format!("You added TOY from {from}"));
    let short = (&*prompt.doing, &*prompt.declined);
    assert_eq!(short, ("Adding TOY", "You didn't add TOY"));

    home.gateway().keeps(TOY, toy(&json!({}), "mine"));
    let prompt = home.prompts(&action).unwrap();
    assert_eq!(home.button("TOY").await.asks, Some(prompt.question));
    let short = (&*prompt.doing, &*prompt.declined);
    assert_eq!(short, ("Replacing TOY", "You didn't replace TOY"));

    home.adds("TOY").await;
    let have_it = Moot::Done(Outcome {
        says: "you have it already".to_owned(),
        renews_agent: true,
    });
    assert_eq!(home.prompts(&action), Err(have_it.clone()));

    home.pushes(Folder::new().program("toy", "2")).await;
    assert_eq!(home.prompts(&action), Err(have_it));
    let newer = home.wants("toy");
    let prompt = home.prompts(&newer).unwrap();
    let review = home.page(TOY).await.buttons.remove(0);
    assert_eq!(review.asks, Some(prompt.question));
    assert_eq!(prompt.doing, "Updating TOY");
    home.pushes(Folder::new().program("toy", "3")).await;
    assert!(matches!(home.prompts(&newer), Err(Moot::Gone(_))));
}

#[tokio::test]
async fn an_update_that_wants_nothing_more_has_a_question_too() {
    let home = Home::with(Folder::new().panel("toy", "1")).await;
    home.adds("TOY").await;
    let turns_off = Change::AutomaticUpdates { on: false };
    home.gateway().set(turns_off).unwrap();
    home.pushes(Folder::new().panel("toy", "2")).await;
    let question = home.prompts(&home.wants("toy")).unwrap().question;
    assert_eq!(question.title, "Update TOY?");
    assert!(question.text.contains("nothing new"), "{}", question.text);
}

#[tokio::test]
async fn a_replacement_that_wants_nothing_new_comes_with_its_question() {
    let home = Home::with(Folder::new().panel("toy", "1")).await;
    home.adds("TOY").await;
    let turns_off = Change::AutomaticUpdates { on: false };
    home.gateway().set(turns_off).unwrap();
    let wants_more = Folder::new().asking("toy", "2", &json!({"changes": true}));
    home.pushes(wants_more).await;
    let review = home.page(TOY).await.buttons.remove(0);
    assert_eq!(review.label, "Review");
    home.pushes(Folder::new().panel("toy", "3")).await;
    let update = home.page(TOY).await.buttons.remove(0);
    assert_eq!((&*update.label, update.asks), ("Update", None));
    let now = home.presses(&review).await.unwrap().unwrap().now;
    let asks = now.asks.as_ref().unwrap();
    assert!(asks.text.contains("nothing new"), "{}", asks.text);
    assert_eq!(home.presses(&now).await.unwrap(), None);
}

#[tokio::test]
async fn what_it_rests_on_changes_with_what_you_have_and_list() {
    let home = Home::with(Folder::new().panel("toy", "1").skill("ship")).await;
    let action = home.wants("toy");
    home.gateway()
        .set(Change::AddSkills {
            repository: ITS.to_owned(),
            group: None,
        })
        .unwrap();
    let basis = || home.prompts(&action).unwrap().basis;
    let first = basis();
    let removes = Change::RemoveSkills {
        repository: ITS.to_owned(),
    };
    home.gateway().set(removes).unwrap();
    assert_eq!(basis(), first, "it does the same without its skills");
    home.gateway()
        .set(Change::AddSkills {
            repository: ITS.to_owned(),
            group: None,
        })
        .unwrap();
    home.bench
        .edits(|state| state.extension_repositories.clear())
        .unwrap();
    assert_ne!(basis(), first, "it would list the repository");
    home.adds_the_repository();
    assert_eq!(basis(), first);
    home.gateway().keeps(TOY, toy(&json!({}), "mine"));
    assert_ne!(basis(), first);
}

#[tokio::test]
async fn an_extension_without_tools_that_is_there_already_starts_no_agent_anew() {
    let home = Home::with(Folder::new().panel("toy", "1")).await;
    let action = home.wants("toy");
    home.adds("TOY").await;
    let its = home.prompts(&action).unwrap_err();
    assert!(matches!(its, Moot::Done(its) if !its.renews_agent));
}

#[tokio::test]
async fn its_the_same_thing_whatever_case_the_repository_is_written_in() {
    let home = Home::with(Folder::new().panel("toy", "1")).await;
    let action = home.wants("toy");
    let mut lower = action.clone();
    lower.source.repository = lower.source.repository.to_lowercase();
    assert_ne!(action, lower);
    assert_eq!(action.subject(), lower.subject());

    let mut said = json!(action);
    let read = serde_json::from_value::<InstallExtension>(said.clone());
    assert_eq!(read.unwrap(), action);
    said["trusted"] = json!(true);
    serde_json::from_value::<InstallExtension>(said).unwrap_err();
}

#[tokio::test]
async fn it_installs_for_a_device_thats_removed_after_its_yes() {
    let home = Home::with(Folder::new().program("toy", "1").skill("ship")).await;
    home.gateway()
        .set(Change::AddSkills {
            repository: ITS.to_owned(),
            group: None,
        })
        .unwrap();
    home.bench
        .edits(|state| state.extension_repositories.clear())
        .unwrap();
    let laptop = Laptop::joins(home.gateway()).id;
    let caller = home.gateway().lets_in(laptop, &[Scope::Admin]).unwrap();
    let action = home.wants("toy");
    let (package, source) = (action.package.clone(), action.source.clone());
    let approval = home.approves(&caller, action);
    home.gateway().set(RemoveDevice { device: laptop }).unwrap();

    let checked = home.prepares(&approval).await.unwrap();
    assert!(home.kept(TOY).is_none(), "getting ready changes nothing");
    let outcome = home.applies(approval, checked).unwrap();
    assert_eq!((&*outcome.says, outcome.renews_agent), ("TOY is on", true));
    let kept = home.kept(TOY).unwrap();
    assert_eq!((kept.mark, kept.source), (package, Some(source)));
    let state = home.gateway().index().state;
    assert!(state.extension_repositories.contains_key(ITS));
    let last = home.gateway().audited(1).unwrap().remove(0);
    assert_eq!(last.what, "added the extension toy");
}

#[tokio::test]
async fn one_whose_database_cant_be_made_isnt_installed() {
    let home = Home::with(Folder::new().panel("toy", "1")).await;
    let mut package = toy(&json!({"database": true}), "1");
    package.migrations = vec![Migration {
        name: "001_init.sql".into(),
        sql: "CREATE TABL oops".into(),
    }];
    let mut action = home.wants("toy");
    action.package = package.mark();
    let gone = home.approves(&home.caller(), action.clone());
    let why = home.prepares(&gone).await.unwrap_err().to_string();
    assert!(why.contains("isn't in its repository"), "{why}");
    home.changes(|step| keeping::put_files(step, &package));
    let approval = home.approves(&home.caller(), action);
    let why = home.prepares(&approval).await.unwrap_err().to_string();
    assert!(why.contains("syntax error"), "{why}");
    let other = home.approves(&home.caller(), home.wants("toy"));
    let checked = home.prepares(&other).await.unwrap();
    let why = home.applies(approval, checked).unwrap_err().to_string();
    assert!(why.contains("changed since"), "{why}");
    assert!(home.kept(TOY).is_none());
}

impl Home {
    async fn asked_and_approved(&self) -> (AddFromRepository, Approval<InstallExtension>) {
        let Does::AddsFromRepository(asked) = self.button("TOY").await.does else {
            panic!("it's from a repository")
        };
        let approved = approve_install(self.gateway(), &self.caller(), &asked).unwrap();
        (asked, approved.continue_value().unwrap())
    }
}

#[tokio::test]
async fn a_push_right_after_the_click_asks_again_with_whats_there_now() {
    let home = Home::with(Folder::new().program("toy", "1")).await;
    let (asked, approval) = home.asked_and_approved().await;
    home.pushes(Folder::new().program("toy", "2")).await;
    let caller = home.caller();
    let installed = install_approved(home.gateway(), &caller, &asked, approval);
    let another = installed.await.unwrap().unwrap();
    assert!(home.kept(TOY).is_none());
    assert_eq!(home.presses(&another.now).await.unwrap(), None);
    assert!(home.kept(TOY).is_some());
}

#[tokio::test]
async fn settings_installs_for_a_device_thats_removed_right_after_its_click() {
    let home = Home::with(Folder::new().program("toy", "1")).await;
    let laptop = Laptop::joins(home.gateway()).id;
    let caller = home.gateway().lets_in(laptop, &[Scope::Admin]).unwrap();
    let asked = home.asked_and_approved().await.0;
    let approval = approve_install(home.gateway(), &caller, &asked).unwrap();
    let approval = approval.continue_value().unwrap();
    home.gateway().set(RemoveDevice { device: laptop }).unwrap();
    let installed = install_approved(home.gateway(), &caller, &asked, approval);
    assert_eq!(installed.await.unwrap(), None);
    assert!(home.kept(TOY).is_some());
}

#[tokio::test]
async fn nothing_approved_is_done_while_the_gateway_moves() {
    let home = Home::with(Folder::new().program("toy", "1")).await;
    let (asked, approval) = home.asked_and_approved().await;
    let caller = home.caller();
    let moves = |moving| home.gateway().core().moves(moving);
    moves(Moving::To("desk".into()));
    let installed = install_approved(home.gateway(), &caller, &asked, approval);
    assert!(matches!(installed.await, Err(GatewayError::Moving(_))));
    moves(Moving::No);
    assert!(home.kept(TOY).is_none());
}

#[tokio::test]
async fn a_name_is_said_as_it_was_shown() {
    let long = format!("Two\nlines {}", "x".repeat(200));
    let named = manifest("toy", &json!({})).replace("\"TOY\"", &json!(long).to_string());
    let home = Home::with(
        Folder::new()
            .panel("toy", "1")
            .file("extensions/toy/plugin.json", &named),
    )
    .await;
    let action = home.wants("toy");
    let title = home.prompts(&action).unwrap().title;
    let approval = home.approves(&home.caller(), action);
    let checked = home.prepares(&approval).await.unwrap();
    let says = home.applies(approval, checked).unwrap().says;
    assert_eq!(
        Some(says.strip_suffix(" is on").unwrap()),
        title
            .strip_prefix("Add ")
            .and_then(|its| its.strip_suffix(" from Acme/tools"))
    );
    assert!(!says.contains('\n') && says.len() < 200, "{says}");
}

#[tokio::test]
async fn one_thats_off_and_gone_from_its_repository_cant_be_asked_for() {
    let home = Home::with(Folder::new().program("toy", "1")).await;
    let old = home.wants("toy");
    home.adds("TOY").await;
    let turns_off = Change::TurnExtension {
        extension: TOY.to_owned(),
        on: false,
    };
    home.gateway().set(turns_off).unwrap();
    assert!(home.prompts(&old).is_ok());
    home.pushes(Folder::new().program("toy", "2")).await;
    assert!(matches!(home.prompts(&old), Err(Moot::Gone(_))));
    assert!(home.prompts(&home.wants("toy")).is_ok());
}
