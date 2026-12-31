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

fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn load_layout(board: &mut Board, home: &Path) -> io::Result<()> {
    let mut legacy = Showing {
        folded_threads: read(&home.join(THREADS)),
        ..Showing::default()
    };
    let mut chats = false;
    for section in read::<Vec<Section>>(&home.join(SECTIONS)) {
        match section {
            Section::Project(id) if board.index.state.is_for_chats(id) => chats = true,
            Section::Project(id) => {
                legacy.folded.insert(id);
            }
            Section::Chats => chats = true,
        }
    }
    board.load_layout(home, &legacy, chats)
}

pub fn forget(home: &Path) {
    for name in [THREADS, SECTIONS] {
        let _ = fs::remove_file(home.join(name));
    }
}
