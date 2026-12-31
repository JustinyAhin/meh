use meh_link::keys::replace_private;
use meh_proto::id::{ProjectId, ThreadId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Project(ProjectId),
    Chats,
}

#[derive(Default)]
pub struct Folds {
    pub threads: Folded<ThreadId>,
    pub sections: Folded<Section>,
}

impl Folds {
    pub fn load(home: &Path) -> Self {
        Self {
            threads: Folded::load(home.join("folded.json")),
            sections: Folded::load(home.join("folded-sections.json")),
        }
    }

    pub fn forget(&mut self) {
        self.threads.forget();
        self.sections.forget();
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

    pub fn turn(&mut self, id: Id) -> io::Result<()> {
        let mut next = self.ids.clone();
        if !next.remove(&id) {
            next.insert(id);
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
