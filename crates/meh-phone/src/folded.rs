use meh_link::keys::replace_private;
use meh_proto::id::{ProjectId, ThreadId};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Folds {
    pub threads: Folded<ThreadId>,
    pub projects: Folded<ProjectId>,
}

impl Folds {
    pub fn load(home: &Path) -> Self {
        Self {
            threads: Folded::load(home.join("folded.json")),
            projects: Folded::load(home.join("folded-projects.json")),
        }
    }

    pub fn forget(&mut self) {
        self.threads.forget();
        self.projects.forget();
    }
}

pub struct Folded<Id> {
    file: Option<PathBuf>,
    ids: BTreeSet<Id>,
}

impl<Id> Default for Folded<Id> {
    fn default() -> Self {
        Self {
            file: None,
            ids: BTreeSet::new(),
        }
    }
}

impl<Id: Clone + Ord + Serialize + DeserializeOwned> Folded<Id> {
    fn load(file: PathBuf) -> Self {
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            file: Some(file),
            ids: kept.unwrap_or_default(),
        }
    }

    pub fn ids(&self) -> &BTreeSet<Id> {
        &self.ids
    }

    pub fn turn(&mut self, ids: &[Id]) -> io::Result<()> {
        let mut next = self.ids.clone();
        if ids.iter().any(|id| next.contains(id)) {
            for id in ids {
                next.remove(id);
            }
        } else {
            next.extend(ids.iter().cloned());
        }
        if let Some(file) = &self.file {
            replace_private(file, &serde_json::to_vec(&next)?)?;
        }
        self.ids = next;
        Ok(())
    }

    fn forget(&mut self) {
        if let Some(file) = &self.file {
            let _ = std::fs::remove_file(file);
        }
        self.ids.clear();
    }
}
