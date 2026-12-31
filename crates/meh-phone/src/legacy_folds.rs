use meh_client::{board::Board, sidebar::Showing};
use meh_proto::id::ProjectId;
use serde::{Deserialize, de::DeserializeOwned};
use std::{fs, io, path::Path};

const THREADS: &str = "folded.json";
const SECTIONS: &str = "folded-sections.json";

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Section {
    Project(ProjectId),
    Chats,
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

fn load(home: &Path) -> io::Result<(Showing, bool)> {
    let mut legacy = Showing {
        folded_threads: read(&home.join(THREADS))?,
        ..Showing::default()
    };
    let mut chats = false;
    for section in read::<Vec<Section>>(&home.join(SECTIONS))? {
        match section {
            Section::Project(id) => {
                legacy.folded.insert(id);
            }
            Section::Chats => chats = true,
        }
    }
    Ok((legacy, chats))
}

pub fn load_layout(board: &mut Board, home: &Path) -> io::Result<()> {
    match load(home) {
        Ok((legacy, chats)) => board.load_layout(home, &legacy, chats),
        Err(error) => {
            board.load_layout_from(home, None)?;
            Err(error)
        }
    }
}

pub fn forget(home: &Path) {
    for name in [THREADS, SECTIONS] {
        let _ = fs::remove_file(home.join(name));
    }
}
