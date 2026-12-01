use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroize;

pub type ItemId = u128;

/// Index layout written by this version (header version 2).
pub const FORMAT: u16 = 2;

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
    /// Content layout, see `items::SCHEMA_CURRENT`.
    pub schema: u16,
    pub body: Body,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Index {
    pub format: u16,
    pub items: BTreeMap<ItemId, Item>,
    /// Blocks that no header references any more but that may not be wiped yet. If the
    /// program dies before the wipe, the next open finishes the job.
    pub pending: Vec<u64>,
}

impl Default for Index {
    fn default() -> Self {
        Index { format: FORMAT, items: BTreeMap::new(), pending: Vec::new() }
    }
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

/// Index and item as written by Elba 2.0 (header version 1). Decoded, never encoded.
#[derive(Deserialize)]
pub(crate) struct ItemV1 {
    kind: ItemKind,
    name: String,
    tags: Vec<String>,
    created: i64,
    modified: i64,
    version: u64,
    body: Body,
}

#[derive(Deserialize)]
pub(crate) struct IndexV1 {
    items: BTreeMap<ItemId, ItemV1>,
}

impl IndexV1 {
    /// Lift to the current layout. Item content keeps schema 1 until it is rewritten.
    pub(crate) fn upgrade(mut self) -> Index {
        let mut idx = Index::default();
        for (id, it) in std::mem::take(&mut self.items) {
            idx.items.insert(
                id,
                Item {
                    kind: it.kind,
                    name: it.name,
                    tags: it.tags,
                    created: it.created,
                    modified: it.modified,
                    version: it.version,
                    schema: crate::items::SCHEMA_V1,
                    body: it.body,
                },
            );
        }
        idx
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
