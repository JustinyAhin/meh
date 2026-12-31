#[cfg(test)]
mod tests;

use crate::gateway::{
    Gateway, Keep, Result, StoreError,
    base::{
        db::{Stored, parse, unless_unread},
        kept::{KeptKind, keep},
    },
    shared::access::Caller,
};
use meh_link::api::{
    News,
    chat_groups::{EditGroups, Membership},
    layout::{EditLayout, Layout},
};
use rusqlite::{Connection, OptionalExtension as _};

const KIND: KeptKind = KeptKind::ChatGroups;
const ID: &str = "all";

pub fn load_chat_groups(db: &Connection) -> Stored<Option<Membership>> {
    load(db, KIND)
}

pub fn load_layout(db: &Connection) -> Stored<Option<Layout>> {
    load(db, KeptKind::Layout)
}

fn load<T: serde::de::DeserializeOwned + Default>(
    db: &Connection,
    kind: KeptKind,
) -> Stored<Option<T>> {
    let sql = "SELECT held FROM kept WHERE kind = ?1 AND id = ?2";
    let row = db.query_row(sql, [kind.name(), ID], |row| row.get::<_, String>(0));
    let stored = row
        .optional()
        .map_err(StoreError::from)
        .and_then(|held| match held {
            Some(text) => parse(&text),
            None => Ok(T::default()),
        });
    unless_unread(kind.name(), stored)
}

pub(super) async fn edit_groups(
    gateway: Gateway,
    caller: Caller,
    asked: EditGroups,
) -> Result<Membership> {
    gateway.with(|core| {
        core.act(&caller, Keep::ForSure, |step| {
            let index = step.index();
            let mut membership = index
                .chat_groups
                .clone()
                .ok_or_else(|| StoreError::Unreadable("chat groups".into()))?;
            let is_chat = |id| {
                index.threads.get(&id).is_some_and(|listed| {
                    listed.summary.parent.is_none() && index.state.is_for_chats(listed.project)
                })
            };
            if membership.apply(&asked, is_chat) {
                keep(step.tx(), KIND, &ID, Some(&membership))?;
                step.log("processed a chat group edit".into());
                step.show(News::ChatGroups {
                    membership: membership.clone(),
                    layout: None,
                });
            }
            Ok(membership)
        })
    })
}

pub(super) async fn edit_layout(
    gateway: Gateway,
    caller: Caller,
    asked: EditLayout,
) -> Result<Layout> {
    gateway.with(|core| {
        core.act(&caller, Keep::ForSure, |step| {
            let index = step.index();
            let mut layout = index
                .layout
                .clone()
                .ok_or_else(|| StoreError::Unreadable("layout".into()))?;
            let projects = index.state.real_projects().map(|(&id, _)| id);
            if layout.apply(&asked, projects) {
                let membership = index
                    .chat_groups
                    .clone()
                    .ok_or_else(|| StoreError::Unreadable("chat groups".into()))?;
                keep(step.tx(), KeptKind::Layout, &ID, Some(&layout))?;
                step.log("processed a layout edit".into());
                step.show(News::ChatGroups {
                    membership,
                    layout: Some(layout.clone()),
                });
            }
            Ok(layout)
        })
    })
}
