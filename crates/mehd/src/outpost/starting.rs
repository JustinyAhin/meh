use super::Outpost;
use crate::{
    files::CanSee,
    formatting::error_string,
    habitat::{self, LivesIn, NewSandbox, sandbox::layout::SandboxLayout},
    repository::{self, Toward},
    search_path,
    worker::{NewThread, WorkerError},
};
use meh_link::{
    answer::Failure,
    api::{Commits, StartThread, order, parcels::Parcel},
    habitat::{HabitatKind, could_be_in},
    place,
    shared::{Project, shares},
};
use meh_proto::{
    extension::{Notes, may_note},
    id::{DeviceId, ProfileId, ThreadId},
};
use std::path::{Path, PathBuf};

const NOBODY_SAID_WHERE: &str = "the gateway has to update before it can start that";

enum Base {
    Parent(Option<Commits>),
    DefaultBranch,
    DefaultBranchIfNewer(Option<Commits>),
}

impl Outpost {
    pub(super) fn lets_threads_start(&self) {
        if !self.info().is_getting_ready {
            self.0.worker.knows_accounts();
        }
    }

    pub(super) async fn starts(
        &self,
        asked: order::Start,
        device: Option<DeviceId>,
    ) -> Result<ThreadId, Failure> {
        if let Some(extension) = &asked.extension {
            self.works_here(extension).await?;
        }
        let base = match (asked.in_another_project, asked.from_default_branch) {
            (true, _) => Base::DefaultBranch,
            (false, true) => Base::DefaultBranchIfNewer(asked.from),
            (false, false) => Base::Parent(asked.from),
        };
        self.start_from(*asked.start, base, asked.parcel, device)
            .await
    }

    pub async fn start(
        &self,
        start: StartThread,
        from: Option<Commits>,
        parcel: Option<Parcel>,
        device: Option<DeviceId>,
    ) -> Result<ThreadId, Failure> {
        self.start_from(start, Base::Parent(from), parcel, device)
            .await
    }

    async fn start_from(
        &self,
        mut start: StartThread,
        base: Base,
        parcel: Option<Parcel>,
        device: Option<DeviceId>,
    ) -> Result<ThreadId, Failure> {
        let only = self.0.worker.only_start(start.id).await;
        if self.0.worker.has_begun(start.id)? {
            return Ok(start.id);
        }
        let state = self.state();
        let project = state
            .projects
            .get(&start.project)
            .ok_or("no such project")?;
        for (by, note) in &start.notes {
            may_note(&Notes::new(), by, note)?;
        }
        let profile = state.profile(start.profile)?;
        if let Some(group) = &profile.group
            && !shares(&project.group, &profile.group)
        {
            return Err(format!("{} is only for {group} projects", profile.name).into());
        }
        self.may_run(project)?;
        let habitat = start.habitat.ok_or(NOBODY_SAID_WHERE)?;
        could_be_in(habitat, project)?;
        if let Some(harness) = self.0.catalog.harness(start.profile)
            && self.0.catalog.agents().is_some()
        {
            self.use_agent(harness, true);
        }
        search_path::to_start(start.id).await;
        let is_chat = project.is_for_chats;
        let is_folder = project.is_folder;
        let _its_repo_stays = self.0.repos.stay().await;
        let worker = &self.0.worker;
        let (from, parent, prefer_default_branch) = match base {
            Base::Parent(from) => (from, start.parent, false),
            Base::DefaultBranch => (None, None, false),
            Base::DefaultBranchIfNewer(from) => (from, start.parent, true),
        };
        let parent = parent.map(|parent| {
            let local = worker.local(parent)?;
            let habitat = worker.habitat_of(parent, &local);
            Ok::<_, WorkerError>((local, habitat))
        });
        let repo = match &parent {
            Some(Ok((parent, _))) if is_chat => parent.repo.clone(),
            _ if is_chat => self.start_chat(start.id).await?,
            _ => self.repo_for(start.project, start.parent).await?,
        };
        let is_sandboxed = match &parent {
            Some(Ok((parent, _))) => matches!(parent.lives_in, LivesIn::Sandbox(_)),
            _ => habitat == HabitatKind::Sandbox,
        };
        let at = repo.clone();
        let from = if is_folder {
            String::new()
        } else {
            let (parent_tip, already_default) = match (parent, from) {
                (Some(Ok((_, habitat))), _) => {
                    (habitat.comes_back_at().await.map_err(error_string)?, false)
                }
                (Some(Err(_)), Some(commits)) => {
                    let commit = commits.commit.clone();
                    let git_proxy = self.git_proxy(&at, Toward::Fetching).await;
                    let receive_at = at.clone();
                    let receive = move || {
                        repository::receive(&receive_at, &commits, None, git_proxy.as_ref())
                    };
                    meh_telemetry::blocking(receive)
                        .await
                        .map_err(error_string)?
                        .map_err(error_string)?;
                    (commit, false)
                }
                (Some(Err(_)), None) if prefer_default_branch => {
                    let git_proxy = self.git_proxy(&at, Toward::Fetching).await;
                    let tip = meh_telemetry::blocking(move || {
                        repository::start_point(&at, git_proxy.as_ref())
                    })
                    .await
                    .map_err(error_string)?
                    .map_err(error_string)?;
                    (tip, true)
                }
                (Some(Err(error)), None) => return Err(error_string(error).into()),
                (None, _) => {
                    let git_proxy = self.git_proxy(&at, Toward::Fetching).await;
                    let tip = meh_telemetry::blocking(move || {
                        repository::start_point(&at, git_proxy.as_ref())
                    })
                    .await
                    .map_err(error_string)?
                    .map_err(error_string)?;
                    (tip, true)
                }
            };
            if prefer_default_branch && !already_default && !is_chat {
                let git_proxy = self.git_proxy(&repo, Toward::Fetching).await;
                let check_at = repo.clone();
                let check_parent = parent_tip.clone();
                let newer = meh_telemetry::blocking(move || {
                    let default_tip =
                        repository::start_point(&check_at, git_proxy.as_ref()).ok()?;
                    let is_newer_or_same = default_tip == check_parent
                        || repository::descends(&check_at, &check_parent, &default_tip)
                            == Some(true);
                    is_newer_or_same.then_some(default_tip)
                })
                .await
                .ok()
                .flatten();
                newer.unwrap_or(parent_tip)
            } else {
                parent_tip
            }
        };
        let root = match (is_folder, is_chat) {
            (true, _) => PathBuf::new(),
            (false, true) => self.0.home.chats(),
            (false, false) => self.0.home.worktrees().join(habitat::slug(&project.name)),
        };
        if !is_folder {
            std::fs::create_dir_all(&root).map_err(error_string)?;
        }
        let sandbox = match is_sandboxed {
            false => None,
            true => Some(self.new_sandbox(start.id, start.profile, &repo).await?),
        };
        if let Some(parcel) = &parcel {
            let can_see = CanSee::of_one(sandbox.is_some());
            let links = self.receive((start.id, can_see), parcel).await?;
            start.content.splice(0..0, links);
        }
        let setup = match is_folder {
            true => meh_link::shared::Setup::default(),
            false => project.setup.clone(),
        };
        let new = NewThread {
            sandbox,
            id: start.id,
            title: start.title,
            project: start.project,
            profile: start.profile,
            choice: start.choice,
            repo,
            is_chat,
            is_folder,
            is_coordinator: start.is_coordinator,
            root,
            from,
            parent: start.parent,
            sender: start.sender,
            message: start.message,
            content: start.content,
            device,
            setup,
            notes: start.notes,
        };
        let thread = self.0.worker.create_alone(new, &only).await?;
        self.knows_the_branch_of(thread);
        Ok(thread)
    }

    fn may_run(&self, project: &Project) -> Result<(), String> {
        let held = self.0.held.lock().unwrap();
        let own = held.settings.state().devices.get(&self.0.own);
        place::may_run(own.ok_or("this device was removed")?, project)
    }

    async fn new_sandbox(
        &self,
        thread: ThreadId,
        profile: ProfileId,
        repo: &Path,
    ) -> Result<NewSandbox, String> {
        self.gets_to_its_models(profile)?;
        let can = self.0.runtime.can_make_rooms().await;
        can.map_err(|its| its.why)?;
        let home = &self.0.home;
        Ok(NewSandbox {
            layout: SandboxLayout::for_thread(&home.rooms(), thread),
            stores: home.stores(),
            git_proxy: self.git_proxy(repo, Toward::Fetching).await,
        })
    }

    async fn start_chat(&self, thread: ThreadId) -> Result<PathBuf, String> {
        let repo = self.0.home.chat_repositories().join(thread.to_string());
        let at = repo.clone();
        let started = meh_telemetry::blocking(move || habitat::start_chat(&at)).await;
        started.map_err(error_string)?.map_err(error_string)?;
        Ok(repo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git::git,
        repository::fixture::{Repo, commit, give_identity},
        test_worker,
    };
    use meh_link::{
        keys::DeviceKey,
        pairing::DeviceKind,
        shared::{Device, Profile, State, Where},
    };
    use meh_proto::{
        content::Block,
        event::ModelChoice,
        id::{ProfileId, ProjectId},
        profile::{Account, Harness},
    };

    #[tokio::test]
    async fn coordinator_subthread_base_branch_uses_newest_default_or_falls_back_to_parent() {
        let repo = Repo::new();
        git(&repo.repo(), ["remote", "set-head", "origin", "main"]).unwrap();
        let initial = git(&repo.repo(), ["rev-parse", "HEAD"]).unwrap();

        let outpost = test_worker::outpost(&repo.dir.join("device"));
        outpost.worker().hold_turns();
        let project = ProjectId::made_at(1);
        let profile = ProfileId::made_at(1);
        let mut state = State::default();
        state.devices.insert(
            outpost.own(),
            Device::new(
                "local".into(),
                DeviceKind::Computer,
                DeviceKey::generate().public(),
            ),
        );
        state.projects.insert(
            project,
            Project {
                name: "demo".into(),
                ..Project::default()
            },
        );
        state.profiles.insert(
            profile,
            Profile {
                name: "claude".into(),
                harness: Harness::ClaudeCode,
                account: Account::Subscription {
                    email: None,
                    plan: None,
                    organization: None,
                },
                group: None,
            },
        );
        outpost.set_state(state);
        outpost.set_checkout(project, repo.repo()).unwrap();

        let coordinator = ThreadId::made_at(10);
        let start_thread =
            |id: ThreadId, parent: Option<ThreadId>, is_coordinator: bool| StartThread {
                id,
                on: Where::Computer { id: outpost.own() },
                project,
                profile,
                choice: ModelChoice {
                    model: "m".into(),
                    effort: None,
                },
                content: vec![Block::text("work")],
                parent,
                sender: None,
                title: Some(format!("t-{id}")),
                notes: Notes::new(),
                message: None,
                may_wait: false,
                habitat: Some(HabitatKind::Worktree),
                is_coordinator,
            };

        outpost
            .starts(
                order::Start {
                    start: Box::new(start_thread(coordinator, None, true)),
                    from: None,
                    in_another_project: false,
                    from_default_branch: false,
                    parcel: None,
                    extension: None,
                },
                None,
            )
            .await
            .unwrap();
        assert!(
            outpost
                .worker()
                .summary(coordinator)
                .unwrap()
                .is_coordinator
        );

        let other = repo.dir.join("other");
        repository::clone(repo.dir.join("remote.git").to_str().unwrap(), &other, None).unwrap();
        give_identity(&other);
        commit(&other, "remote-newer.txt");
        git(&other, ["push", "--quiet"]).unwrap();
        let newest_main = git(&other, ["rev-parse", "HEAD"]).unwrap();
        assert_ne!(newest_main, initial);

        let child_default = ThreadId::made_at(11);
        outpost
            .starts(
                order::Start {
                    start: Box::new(start_thread(child_default, Some(coordinator), false)),
                    from: None,
                    in_another_project: false,
                    from_default_branch: true,
                    parcel: None,
                    extension: None,
                },
                None,
            )
            .await
            .unwrap();
        let child_default_local = outpost.worker().local(child_default).unwrap();
        assert_eq!(child_default_local.worktree.base, newest_main);
        assert_eq!(
            outpost.worker().summary(child_default).unwrap().parent,
            Some(coordinator)
        );

        let coordinator_path = outpost
            .worker()
            .habitat(coordinator)
            .unwrap()
            .opened()
            .unwrap();
        commit(&coordinator_path, "coordinator-own.txt");
        let coordinator_tip = git(&coordinator_path, ["rev-parse", "HEAD"]).unwrap();
        assert_eq!(
            repository::has_commits_ahead_of_origin_default(&repo.repo(), &coordinator_tip),
            Some(true)
        );

        let child_own = ThreadId::made_at(12);
        outpost
            .starts(
                order::Start {
                    start: Box::new(start_thread(child_own, Some(coordinator), false)),
                    from: None,
                    in_another_project: false,
                    from_default_branch: false,
                    parcel: None,
                    extension: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            outpost.worker().local(child_own).unwrap().worktree.base,
            coordinator_tip
        );

        let child_fallback = ThreadId::made_at(13);
        git(
            &repo.repo(),
            ["remote", "set-url", "origin", "/nonexistent/offline.git"],
        )
        .unwrap();
        outpost
            .starts(
                order::Start {
                    start: Box::new(start_thread(child_fallback, Some(coordinator), false)),
                    from: None,
                    in_another_project: false,
                    from_default_branch: true,
                    parcel: None,
                    extension: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            outpost
                .worker()
                .local(child_fallback)
                .unwrap()
                .worktree
                .base,
            coordinator_tip
        );
    }
}
