use super::{
    State,
    databases::validate_migrations,
    keeping::{CHANGED, keep, refused, remove_same_name_from_elsewhere, turn_on},
    repositories::{self, ISNT_THERE},
    store,
    view_model::{approval_digest, display_name, install_prompt},
};
use crate::gateway::{
    Result, Step, View,
    shared::permissions::{Approval, GuardedAction, Look, Moot, Outcome, Prompt},
};
use meh_link::{
    api::{Scope, extensions::AddFromRepository},
    shared,
};
use meh_proto::extension::{GitSource, Kept, Origin};
use serde::{Deserialize, Serialize};
use serde_json::json;

const HAVE_IT: &str = "you have it already";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallExtension {
    pub extension: String,
    pub package: String,
    pub source: GitSource,
}

#[derive(Debug)]
pub struct CheckedPackage {
    mark: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ToInstall {
    Now(InstallExtension),
    IsThere,
    Another,
}

fn has_it(settings: &shared::State, extension: &str, package: &str, origin: Origin) -> bool {
    let kept = settings.extensions.get(extension);
    let is_it = |kept: &Kept| kept.mark == package && kept.origin() == origin;
    settings.has_on(extension) && kept.is_some_and(is_it)
}

pub fn to_install(
    state: &State,
    settings: &shared::State,
    asked: &AddFromRepository,
) -> Result<ToInstall> {
    let AddFromRepository {
        repository,
        extension,
        mark,
        agrees_to,
    } = asked;
    if has_it(settings, extension, mark, Origin::Repository(*repository)) {
        return Ok(ToInstall::IsThere);
    }
    let offers = repositories::offers(state, settings).into_iter();
    let mut its = offers.filter(|its| its.id == *extension);
    let its = its.find_map(|its| Some((its.mark, its.source.filter(|its| its.id == *repository)?)));
    let (package, source) = its.ok_or_else(|| refused(ISNT_THERE))?;
    if package != *mark || approval_digest(settings, extension, mark) != *agrees_to {
        return Ok(ToInstall::Another);
    }
    Ok(ToInstall::Now(InstallExtension {
        extension: extension.clone(),
        package,
        source,
    }))
}

impl InstallExtension {
    fn origin(&self) -> Origin {
        Origin::Repository(self.source.id)
    }

    fn basis(&self, state: &State, settings: &shared::State) -> String {
        let has = approval_digest(settings, &self.extension, &self.package);
        let catalogs = state.catalogs.iter();
        let named = catalogs.filter(|(_, its)| its.id == self.source.id);
        let listed = named.map(|(name, _)| {
            let for_extensions = settings.extension_repositories.contains_key(name);
            (name, for_extensions)
        });
        json!((has, listed.collect::<Vec<_>>())).to_string()
    }
}

impl GuardedAction for InstallExtension {
    const NAME: &'static str = "install_extension";
    const SCOPES: &'static [Scope] = &[Scope::Admin];
    type Prepared = CheckedPackage;

    fn subject(&self) -> String {
        let repository = self.source.repository.to_ascii_lowercase();
        format!("{repository} {}", self.extension)
    }

    fn prompt(&self, view: &View) -> std::result::Result<Prompt, Moot> {
        let (state, settings) = (view.mine::<State>(), &view.index().state);
        if has_it(settings, &self.extension, &self.package, self.origin()) {
            let kept = settings.extensions.get(&self.extension);
            return Err(Moot::Done(Outcome {
                says: HAVE_IT.to_owned(),
                renews_agent: kept.is_some_and(Kept::brings_tools),
            }));
        }
        let asks = install_prompt(view, self);
        let (name, question) = asks.ok_or_else(|| Moot::Gone(ISNT_THERE.to_owned()))?;
        let (does, doing, did) = match &*question.button {
            "Update" => ("update", "Updating", "updated"),
            "Replace" => ("replace", "Replacing", "replaced"),
            _ => ("add", "Adding", "added"),
        };
        let from = &self.source.repository;
        Ok(Prompt {
            title: format!("{} {name} from {from}", question.button),
            doing: format!("{doing} {name}"),
            done: format!("You {did} {name} from {from}"),
            declined: format!("You didn't {does} {name}"),
            basis: self.basis(state, settings),
            question,
        })
    }

    async fn prepare(look: &Look, approval: &Approval<Self>) -> Result<CheckedPackage> {
        let mark = approval.action().package.clone();
        let migrations = look.data::<State, _>(|packages| {
            let loaded = packages.get(&mark);
            loaded.map(|loaded| loaded.migrations.clone())
        });
        let migrations = migrations.ok_or_else(|| refused(ISNT_THERE))?;
        if !migrations.is_empty() {
            meh_telemetry::blocking(move || validate_migrations(&migrations))
                .await
                .map_err(|why| refused(&why.to_string()))?
                .map_err(|why| refused(&why))?;
        }
        Ok(CheckedPackage { mark })
    }

    fn apply(
        step: &mut Step,
        approval: Approval<Self>,
        checked: CheckedPackage,
    ) -> Result<Outcome> {
        let origin = approval.action().origin();
        let Self {
            extension,
            package,
            source,
        } = approval.into_action();
        let catalogs = step.mine::<State>().catalogs.iter();
        let listed_as = catalogs.filter(|(_, catalog)| catalog.id == source.id);
        let listed_as: Vec<_> = listed_as.map(|(name, _)| name.clone()).collect();
        if checked.mark != package {
            return Err(refused(CHANGED));
        }
        let package = store::package(step.tx(), &package)?;
        let package = package.ok_or_else(|| refused(ISNT_THERE))?;
        let kept = Kept::without_files(&package);
        let name = display_name(&extension, &kept);
        remove_same_name_from_elsewhere(step, &extension, origin)?;
        keep(step, extension.clone(), package, Some(source))?;
        turn_on(step, &extension)?;
        step.edit(|state| {
            for repository in listed_as {
                let all = &mut state.extension_repositories;
                all.entry(repository).or_default();
            }
            Ok(())
        })?;
        Ok(Outcome {
            says: format!("{name} is on"),
            renews_agent: kept.brings_tools(),
        })
    }
}
