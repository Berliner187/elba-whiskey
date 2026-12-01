use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroize;

pub type ItemId = u128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Credential,
    Note,
    File,
    /// A directory tree stored as one tar stream (see `archive`).
    Folder,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Body {
    /// Content lives inside the (encrypted) index.
    Inline(Vec<u8>),
    /// Content is stored as chunked blocks.
    Blob { len: u64, blocks: Vec<u64> },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Item {
    pub kind: ItemKind,
    pub name: String,
    pub tags: Vec<String>,
    pub created: i64,
    pub modified: i64,
    pub version: u64,
    pub body: Body,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Index {
    pub items: BTreeMap<ItemId, Item>,
}

impl Drop for Index {
    fn drop(&mut self) {
        for it in self.items.values_mut() {
            it.name.zeroize();
            for t in it.tags.iter_mut() {
                t.zeroize();
            }
            if let Body::Inline(v) = &mut it.body {
                v.zeroize();
            }
        }
    }
}

/// Public, read-only description of an item.
#[derive(Clone, Debug)]
pub struct ItemInfo {
    pub id: ItemId,
    pub kind: ItemKind,
    pub name: String,
    pub tags: Vec<String>,
    pub created: i64,
    pub modified: i64,
    pub size: u64,
}
