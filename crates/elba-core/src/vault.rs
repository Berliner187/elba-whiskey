use crate::crypto::{
    block_aad, derive_keys, fill_random, open_block, random_array, seal_block, unwrap_mk, wrap_mk,
    Key, Keys, Kind, BLOCK_SIZE, PAYLOAD,
};
use crate::error::{Error, Result};
use crate::header::{Header, HEADERS_TOTAL, HEADER_SIZE, V1, V2};
use crate::index::{Body, Index, IndexV1, Item, ItemId, ItemInfo, ItemKind, FORMAT};
use crate::items::{Credential, SCHEMA_CURRENT};
use crate::kdf::{derive_kek, KdfParams};
use fs4::FileExt as _;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use elba_platform::fs::{FileExt as _, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};

/// The file grows in steps of 8 MiB; free space is random bytes.
const GROW_BLOCKS: usize = 128;
const MAX_INLINE: usize = 4 * 1024 * 1024;

pub struct CreateOptions {
    pub kdf: KdfParams,
    /// Only for tests. Real front-ends must leave this `false`.
    pub allow_weak_kdf: bool,
}

impl Default for CreateOptions {
    fn default() -> Self {
        CreateOptions { kdf: KdfParams::INTERACTIVE, allow_weak_kdf: false }
    }
}

struct WrapUpdate {
    version: u8,
    kdf: KdfParams,
    salt: [u8; 32],
    nonce: [u8; 24],
    wrapped: [u8; 48],
}

/// Result of [`Vault::migrate`].
#[derive(Debug)]
pub struct Migration {
    pub items: usize,
    pub credentials: usize,
    /// `None` if the vault was already current.
    pub backup: Option<PathBuf>,
}

pub struct Vault {
    file: File,
    keys: Keys,
    header: Header,
    /// Slot that holds `header` on disk.
    active_slot: usize,
    index: Index,
    /// Blocks that are in use, awaiting wipe, or allocated by the current operation.
    busy: Vec<bool>,
    /// Blocks freed by the last commit; wiped once no header references them.
    pending_wipe: Vec<u64>,
    alloc_hint: usize,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn block_offset(b: u64) -> u64 {
    HEADERS_TOTAL + b * BLOCK_SIZE as u64
}

fn new_id() -> Result<ItemId> {
    loop {
        let id = u128::from_le_bytes(random_array::<16>()?);
        if id != 0 {
            return Ok(id);
        }
    }
}

fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(n)
}

impl Vault {
    // ---------------------------------------------------------------- create / open

    pub fn create(path: &Path, password: &str, opts: CreateOptions) -> Result<Vault> {
        opts.kdf.validate()?;
        if !opts.allow_weak_kdf && !opts.kdf.is_strong() {
            return Err(Error::WeakKdf);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Error::AlreadyExists
                } else {
                    e.into()
                }
            })?;
        let res = Self::create_inner(file, password, &opts);
        if res.is_err() {
            let _ = std::fs::remove_file(path);
        }
        res
    }

    fn create_inner(file: File, password: &str, opts: &CreateOptions) -> Result<Vault> {
        lock(&file)?;
        let salt: [u8; 32] = random_array()?;
        let vault_id: [u8; 16] = random_array()?;
        let mk = Zeroizing::new(random_array::<32>()?);
        let mut header = Header {
            version: V2,
            kdf: opts.kdf,
            salt,
            vault_id,
            generation: 0,
            index_start: 0,
            index_blocks: 1,
            index_len: 0,
            wrap_nonce: random_array()?,
            wrapped_mk: [0u8; 48],
        };
        let kek = derive_kek(password, &salt, &opts.kdf)?;
        header.wrapped_mk = wrap_mk(&kek, &header.wrap_nonce, &header.static_aad(), &mk)?;
        let keys = derive_keys(&mk);

        // Both header slots start as random bytes.
        let mut hdr = vec![0u8; HEADERS_TOTAL as usize];
        fill_random(&mut hdr)?;
        file.write_all_at(&hdr, 0)?;

        let mut v = Vault {
            file,
            keys,
            header,
            active_slot: 1, // first commit goes to slot 0
            index: Index::default(),
            busy: Vec::new(),
            pending_wipe: Vec::new(),
            alloc_hint: 0,
        };
        v.grow(GROW_BLOCKS)?;
        v.commit(Index::default(), None, Vec::new())?;
        Ok(v)
    }

    pub fn open(path: &Path, password: &str) -> Result<Vault> {
        Self::open_inner(path, password, false)
    }

    /// With `allow_legacy` a v1 vault is opened read-only in practice: every write path
    /// refuses to commit until [`Vault::migrate`] has upgraded it.
    fn open_inner(path: &Path, password: &str, allow_legacy: bool) -> Result<Vault> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        lock(&file)?;
        let len = file.metadata()?.len();
        if len < HEADERS_TOTAL + BLOCK_SIZE as u64 || (len - HEADERS_TOTAL) % BLOCK_SIZE as u64 != 0 {
            return Err(Error::WrongPasswordOrCorrupt);
        }
        let total_blocks = ((len - HEADERS_TOTAL) / BLOCK_SIZE as u64) as usize;

        let mut cands: Vec<(usize, Header, Vec<u8>)> = Vec::new();
        for slot in 0..2usize {
            let mut buf = vec![0u8; HEADER_SIZE];
            file.read_exact_at(&mut buf, (slot * HEADER_SIZE) as u64)?;
            if let Ok(h) = Header::parse(&buf) {
                cands.push((slot, h, buf));
            }
        }
        cands.sort_by(|a, b| b.1.generation.cmp(&a.1.generation));

        let mut kek_cache: Option<(([u8; 32], KdfParams), Key)> = None;
        for (slot, h, buf) in cands {
            let cache_key = (h.salt, h.kdf);
            let kek = match &kek_cache {
                Some((k, kek)) if *k == cache_key => kek.clone(),
                _ => {
                    let kek = derive_kek(password, &h.salt, &h.kdf)?;
                    kek_cache = Some((cache_key, kek.clone()));
                    kek
                }
            };
            let Ok(mk) = unwrap_mk(&kek, &h.wrap_nonce, &h.static_aad(), &h.wrapped_mk) else {
                continue;
            };
            let keys = derive_keys(&mk);
            if !Header::verify_mac(&buf, &keys.mac) {
                continue;
            }
            if h.version == V1 && !allow_legacy {
                // Password and header MAC are verified: this is the right vault, just old.
                return Err(Error::NeedsMigration);
            }
            let Ok((index, busy)) = load_index(&file, &h, &keys, total_blocks) else {
                continue;
            };
            let mut v = Vault {
                file,
                keys,
                header: h,
                active_slot: slot,
                index,
                busy,
                pending_wipe: Vec::new(),
                alloc_hint: 0,
            };
            v.recover_pending();
            return Ok(v);
        }
        Err(Error::WrongPasswordOrCorrupt)
    }

    /// Wipe freed blocks and release the vault.
    pub fn close(mut self) -> Result<()> {
        self.finish_wipes()?;
        self.file.sync_all()?;
        Ok(())
    }

    /// Blocks the index says were left unwiped (the program died before it could):
    /// wipe them now. Best effort: a read-only medium must not lock the user out.
    fn recover_pending(&mut self) {
        if self.index.pending.is_empty() {
            return;
        }
        let mut list: Vec<u64> = self
            .index
            .pending
            .iter()
            .copied()
            .filter(|&b| (b as usize) < self.busy.len() && !self.busy[b as usize])
            .collect();
        list.sort_unstable();
        list.dedup();
        for &b in &list {
            self.busy[b as usize] = true;
        }
        self.pending_wipe = list;
        let _ = self.finish_wipes();
    }

    /// Wipe everything queued, then, if the stored index still lists blocks, record that
    /// nothing is pending any more.
    fn finish_wipes(&mut self) -> Result<()> {
        for b in std::mem::take(&mut self.pending_wipe) {
            self.wipe_block(b)?;
            self.free_block(b);
        }
        if self.header.version == V2 && !self.index.pending.is_empty() {
            let idx = self.index.clone();
            self.commit_inner(idx, None, Vec::new(), true)?;
        }
        Ok(())
    }

    /// Format version of the open vault (always 2 for a vault that opened normally).
    pub fn format_version(&self) -> u8 {
        self.header.version
    }

    /// Upgrade an Elba 2.0 (v1) vault in place.
    ///
    /// Order: authenticate, copy the file to `<name>.v1.bak`, rewrite every credential in the
    /// new layout, re-wrap the master key under a v2 header (this also erases the old header
    /// from the file), close, reopen and check that everything reads back. The backup keeps
    /// the old password and the old format: delete it once you are happy.
    pub fn migrate(path: &Path, password: &str) -> Result<Migration> {
        let mut v = Self::open_inner(path, password, true)?;
        let items = v.index.items.len();
        if v.header.version == V2 {
            v.close()?;
            return Ok(Migration { items, credentials: 0, backup: None });
        }
        let backup = v.backup_copy(path)?;

        let mut idx = v.index.clone();
        let mut credentials = 0usize;
        for it in idx.items.values_mut() {
            if it.kind == ItemKind::Credential {
                if let Body::Inline(bytes) = &mut it.body {
                    let cred = Credential::decode_schema(bytes, it.schema)?;
                    let enc = cred.encode()?;
                    bytes.zeroize();
                    *bytes = enc.to_vec();
                    credentials += 1;
                }
            }
            it.schema = SCHEMA_CURRENT;
        }

        let kdf = v.header.kdf;
        let kek_old = derive_kek(password, &v.header.salt, &kdf)?;
        let mk = unwrap_mk(&kek_old, &v.header.wrap_nonce, &v.header.static_aad(), &v.header.wrapped_mk)?;
        let salt: [u8; 32] = random_array()?;
        let nonce: [u8; 24] = random_array()?;
        let mut h2 = v.header.clone();
        h2.version = V2;
        h2.salt = salt;
        let kek_new = derive_kek(password, &salt, &kdf)?;
        let wrapped = wrap_mk(&kek_new, &nonce, &h2.static_aad(), &mk)?;
        v.commit(idx, Some(WrapUpdate { version: V2, kdf, salt, nonce, wrapped }), Vec::new())?;
        v.close()?;

        let w = Self::open(path, password)?;
        if w.index.items.len() != items {
            return Err(Error::Corrupt("migration: item count changed"));
        }
        for (id, it) in &w.index.items {
            if it.kind == ItemKind::Credential {
                w.get_credential(*id)?;
            }
        }
        w.close()?;
        Ok(Migration { items, credentials, backup: Some(backup) })
    }

    /// Byte-for-byte copy of the (encrypted) file next to it, never overwriting anything.
    fn backup_copy(&self, path: &Path) -> Result<PathBuf> {
        let len = self.file.metadata()?.len();
        let name = path
            .file_name()
            .ok_or(Error::InvalidParams("vault path"))?
            .to_string_lossy()
            .into_owned();
        for n in 0..100 {
            let suffix = if n == 0 { ".v1.bak".to_string() } else { format!(".v1.bak{}", n + 1) };
            let target = path.with_file_name(format!("{name}{suffix}"));
            let out = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            };
            let res = (|| -> Result<()> {
                let mut buf = vec![0u8; 1 << 20];
                let mut off = 0u64;
                while off < len {
                    let n = (buf.len() as u64).min(len - off) as usize;
                    self.file.read_exact_at(&mut buf[..n], off)?;
                    out.write_all_at(&buf[..n], off)?;
                    off += n as u64;
                }
                out.sync_all()?;
                Ok(())
            })();
            if res.is_err() {
                let _ = std::fs::remove_file(&target);
            }
            return res.map(|_| target);
        }
        Err(Error::AlreadyExists)
    }

    /// Crypto-erase: destroy both headers (salt and wrapped key) and delete the file.
    /// Without the wrapped master key the remaining blocks are unrecoverable.
    pub fn erase(self, path: &Path) -> Result<()> {
        let mut junk = vec![0u8; HEADERS_TOTAL as usize];
        fill_random(&mut junk)?;
        self.file.write_all_at(&junk, 0)?;
        self.file.sync_all()?;
        drop(self);
        std::fs::remove_file(path)?;
        Ok(())
    }

    /// Check a password against the open vault (used before destructive actions).
    pub fn verify_password(&self, password: &str) -> Result<()> {
        let h = &self.header;
        let kek = derive_kek(password, &h.salt, &h.kdf)?;
        unwrap_mk(&kek, &h.wrap_nonce, &h.static_aad(), &h.wrapped_mk).map(|_| ())
    }

    // ---------------------------------------------------------------- queries

    pub fn generation(&self) -> u64 {
        self.header.generation
    }

    pub fn info(&self, id: ItemId) -> Result<ItemInfo> {
        self.list().into_iter().find(|i| i.id == id).ok_or(Error::NotFound)
    }

    pub fn list(&self) -> Vec<ItemInfo> {
        self.index
            .items
            .iter()
            .map(|(id, it)| ItemInfo {
                id: *id,
                kind: it.kind,
                name: it.name.clone(),
                tags: it.tags.clone(),
                created: it.created,
                modified: it.modified,
                size: match &it.body {
                    Body::Inline(v) => v.len() as u64,
                    Body::Blob { len, .. } => *len,
                },
            })
            .collect()
    }

    // ---------------------------------------------------------------- inline items

    pub fn put_inline(
        &mut self,
        kind: ItemKind,
        name: &str,
        tags: &[String],
        data: &[u8],
    ) -> Result<ItemId> {
        if matches!(kind, ItemKind::File | ItemKind::Folder) {
            return Err(Error::InvalidParams("use put_file / put_blob for files and folders"));
        }
        if data.len() > MAX_INLINE {
            return Err(Error::TooLarge);
        }
        let id = new_id()?;
        let t = now();
        let mut idx = self.index.clone();
        idx.items.insert(
            id,
            Item {
                kind,
                name: name.to_owned(),
                tags: tags.to_vec(),
                created: t,
                modified: t,
                version: 1,
                schema: SCHEMA_CURRENT,
                body: Body::Inline(data.to_vec()),
            },
        );
        self.commit(idx, None, Vec::new())?;
        Ok(id)
    }

    /// Add many inline items in ONE commit: all of them appear, or none does. For imports.
    pub fn put_inline_many(&mut self, kind: ItemKind, items: &[(String, Vec<String>, Zeroizing<Vec<u8>>)]) -> Result<Vec<ItemId>> {
        let dated: Vec<_> = items.iter().map(|(n, t, d)| (n.clone(), t.clone(), d.clone(), None)).collect();
        self.put_inline_many_at(kind, &dated)
    }

    /// Like `put_inline_many`, with the creation and modification time (Unix seconds) the
    /// entry had in the place it was imported from. A time that makes no sense (before 1970,
    /// modified before created, or in the future) is replaced by the time of the import.
    pub fn put_inline_many_at(&mut self, kind: ItemKind, items: &[(String, Vec<String>, Zeroizing<Vec<u8>>, Option<(i64, i64)>)]) -> Result<Vec<ItemId>> {
        if matches!(kind, ItemKind::File | ItemKind::Folder) {
            return Err(Error::InvalidParams("use put_file / put_blob for files and folders"));
        }
        let mut idx = self.index.clone();
        let mut ids = Vec::with_capacity(items.len());
        let t = now();
        for (name, tags, data, times) in items {
            if data.len() > MAX_INLINE {
                return Err(Error::TooLarge);
            }
            let (created, modified) = match *times {
                Some((c, m)) if c > 0 && m >= c && m <= t + 86_400 => (c, m),
                _ => (t, t),
            };
            let id = new_id()?;
            idx.items.insert(
                id,
                Item {
                    kind,
                    name: name.clone(),
                    tags: tags.clone(),
                    created,
                    modified,
                    version: 1,
                    schema: SCHEMA_CURRENT,
                    body: Body::Inline(data.to_vec()),
                },
            );
            ids.push(id);
        }
        if ids.is_empty() {
            return Ok(ids);
        }
        self.commit(idx, None, Vec::new())?;
        Ok(ids)
    }

    pub fn get_inline(&self, id: ItemId) -> Result<Zeroizing<Vec<u8>>> {
        match self.index.items.get(&id).ok_or(Error::NotFound)?.body {
            Body::Inline(ref v) => Ok(Zeroizing::new(v.clone())),
            Body::Blob { .. } => Err(Error::InvalidParams("item is a file")),
        }
    }

    /// Read a credential, whatever layout it was stored in.
    pub fn get_credential(&self, id: ItemId) -> Result<Credential> {
        let it = self.index.items.get(&id).ok_or(Error::NotFound)?;
        if it.kind != ItemKind::Credential {
            return Err(Error::InvalidParams("item is not a credential"));
        }
        match &it.body {
            Body::Inline(v) => Credential::decode_schema(v, it.schema),
            Body::Blob { .. } => Err(Error::Corrupt("credential body")),
        }
    }

    /// `data` must be in the current layout (for credentials: `Credential::encode`).
    pub fn set_inline(&mut self, id: ItemId, data: &[u8]) -> Result<()> {
        if data.len() > MAX_INLINE {
            return Err(Error::TooLarge);
        }
        let mut idx = self.index.clone();
        let it = idx.items.get_mut(&id).ok_or(Error::NotFound)?;
        if !matches!(it.body, Body::Inline(_)) {
            return Err(Error::InvalidParams("item is a file"));
        }
        it.body = Body::Inline(data.to_vec());
        it.schema = SCHEMA_CURRENT;
        it.modified = now();
        it.version += 1;
        self.commit(idx, None, Vec::new())
    }

    pub fn rename(&mut self, id: ItemId, name: &str) -> Result<()> {
        let mut idx = self.index.clone();
        let it = idx.items.get_mut(&id).ok_or(Error::NotFound)?;
        it.name = name.to_owned();
        it.modified = now();
        self.commit(idx, None, Vec::new())
    }

    /// Replace an item's tags. Empty and repeated tags are dropped; at most 16 tags of at most
    /// 32 characters each are kept.
    pub fn set_tags(&mut self, id: ItemId, tags: &[String]) -> Result<()> {
        let mut clean: Vec<String> = Vec::new();
        for t in tags {
            let t: String = t.trim().chars().take(32).collect();
            if !t.is_empty() && !clean.contains(&t) && clean.len() < 16 {
                clean.push(t);
            }
        }
        let mut idx = self.index.clone();
        let it = idx.items.get_mut(&id).ok_or(Error::NotFound)?;
        if it.tags == clean {
            return Ok(());
        }
        it.tags = clean;
        it.modified = now();
        self.commit(idx, None, Vec::new())
    }

    pub fn delete(&mut self, id: ItemId) -> Result<()> {
        let mut idx = self.index.clone();
        let it = idx.items.remove(&id).ok_or(Error::NotFound)?;
        let freed = match &it.body {
            Body::Blob { blocks, .. } => blocks.clone(),
            Body::Inline(_) => Vec::new(),
        };
        self.commit(idx, None, freed)
    }

    // ---------------------------------------------------------------- files (streaming)

    pub fn put_file<R: Read>(&mut self, name: &str, reader: &mut R) -> Result<ItemId> {
        self.put_blob(ItemKind::File, name, reader)
    }

    /// Stream arbitrary content into chunked blocks (`File` or `Folder`).
    pub fn put_blob<R: Read>(&mut self, kind: ItemKind, name: &str, reader: &mut R) -> Result<ItemId> {
        if !matches!(kind, ItemKind::File | ItemKind::Folder) {
            return Err(Error::InvalidParams("blob kind"));
        }
        let id = new_id()?;
        let (len, blocks) = self.write_blob(id, 1, reader)?;
        let t = now();
        let mut idx = self.index.clone();
        idx.items.insert(
            id,
            Item {
                kind,
                name: name.to_owned(),
                tags: Vec::new(),
                created: t,
                modified: t,
                version: 1,
                schema: SCHEMA_CURRENT,
                body: Body::Blob { len, blocks: blocks.clone() },
            },
        );
        if let Err(e) = self.commit(idx, None, Vec::new()) {
            self.release(&blocks);
            return Err(e);
        }
        Ok(id)
    }

    /// Replace the content of an existing file (e.g. after editing in a temporary session).
    pub fn replace_file<R: Read>(&mut self, id: ItemId, reader: &mut R) -> Result<()> {
        let (old_version, old_blocks) = match self.index.items.get(&id).ok_or(Error::NotFound)? {
            Item { body: Body::Blob { blocks, .. }, version, .. } => (*version, blocks.clone()),
            _ => return Err(Error::InvalidParams("item is not a file")),
        };
        let version = old_version + 1;
        let (len, blocks) = self.write_blob(id, version, reader)?;
        let mut idx = self.index.clone();
        let it = idx.items.get_mut(&id).ok_or(Error::NotFound)?;
        it.body = Body::Blob { len, blocks: blocks.clone() };
        it.version = version;
        it.modified = now();
        if let Err(e) = self.commit(idx, None, old_blocks) {
            self.release(&blocks);
            return Err(e);
        }
        Ok(())
    }

    pub fn read_file<W: Write>(&self, id: ItemId, out: &mut W) -> Result<u64> {
        let it = self.index.items.get(&id).ok_or(Error::NotFound)?;
        let Body::Blob { len, blocks } = &it.body else {
            return Err(Error::InvalidParams("item is not a file"));
        };
        let expect = ((*len as usize).div_ceil(PAYLOAD)).max(1);
        if blocks.len() != expect {
            return Err(Error::Corrupt("block count"));
        }
        let mut buf = vec![0u8; BLOCK_SIZE];
        let mut left = *len;
        for (i, &b) in blocks.iter().enumerate() {
            self.read_block(b, &mut buf)?;
            let aad = block_aad(
                Kind::Blob,
                &self.header.vault_id,
                id,
                it.version,
                i as u64,
                i + 1 == blocks.len(),
            );
            let plain = open_block(&self.keys.data, &aad, &buf)?;
            let take = left.min(PAYLOAD as u64) as usize;
            out.write_all(&plain[..take])?;
            left -= take as u64;
        }
        if left != 0 {
            return Err(Error::Corrupt("file length"));
        }
        Ok(*len)
    }

    fn write_blob<R: Read>(
        &mut self,
        id: ItemId,
        version: u64,
        reader: &mut R,
    ) -> Result<(u64, Vec<u64>)> {
        let mut blocks: Vec<u64> = Vec::new();
        let res = self.write_blob_inner(id, version, reader, &mut blocks);
        match res {
            Ok(len) => Ok((len, blocks)),
            Err(e) => {
                self.release(&blocks);
                Err(e)
            }
        }
    }

    fn write_blob_inner<R: Read>(
        &mut self,
        id: ItemId,
        version: u64,
        reader: &mut R,
        blocks: &mut Vec<u64>,
    ) -> Result<u64> {
        let mut cur = Zeroizing::new(vec![0u8; PAYLOAD]);
        let mut next = Zeroizing::new(vec![0u8; PAYLOAD]);
        let mut out = vec![0u8; BLOCK_SIZE];
        let mut cur_len = read_full(reader, &mut cur)?;
        let mut total = 0u64;
        let mut chunk = 0u64;
        loop {
            let next_len = if cur_len == PAYLOAD { read_full(reader, &mut next)? } else { 0 };
            let last = next_len == 0;
            let b = self.alloc_one()?;
            blocks.push(b);
            let aad = block_aad(Kind::Blob, &self.header.vault_id, id, version, chunk, last);
            seal_block(&self.keys.data, &aad, &cur[..cur_len], &mut out)?;
            self.file.write_all_at(&out, block_offset(b))?;
            total += cur_len as u64;
            chunk += 1;
            if last {
                break;
            }
            std::mem::swap(&mut cur, &mut next);
            cur_len = next_len;
        }
        self.file.sync_data()?;
        Ok(total)
    }

    fn release(&mut self, blocks: &[u64]) {
        for &b in blocks {
            self.free_block(b);
        }
    }

    // ---------------------------------------------------------------- password

    /// Re-wrap the master key under a new password. Both header slots are rewritten so the
    /// old password stops working on this file. (Copies of the file made earlier still open
    /// with the old password; rotate secrets accordingly.)
    pub fn change_password(
        &mut self,
        old: &str,
        new: &str,
        kdf: KdfParams,
        allow_weak_kdf: bool,
    ) -> Result<()> {
        kdf.validate()?;
        if !allow_weak_kdf && !kdf.is_strong() {
            return Err(Error::WeakKdf);
        }
        let h = &self.header;
        let kek_old = derive_kek(old, &h.salt, &h.kdf)?;
        let mk = unwrap_mk(&kek_old, &h.wrap_nonce, &h.static_aad(), &h.wrapped_mk)?;

        let salt: [u8; 32] = random_array()?;
        let nonce: [u8; 24] = random_array()?;
        let mut h2 = self.header.clone();
        h2.kdf = kdf;
        h2.salt = salt;
        let kek_new = derive_kek(new, &salt, &kdf)?;
        let wrapped = wrap_mk(&kek_new, &nonce, &h2.static_aad(), &mk)?;
        let idx = self.index.clone();
        self.commit(idx, Some(WrapUpdate { version: self.header.version, kdf, salt, nonce, wrapped }), Vec::new())
    }

    // ---------------------------------------------------------------- commit

    fn commit(&mut self, new_index: Index, wrap: Option<WrapUpdate>, freed: Vec<u64>) -> Result<()> {
        self.commit_inner(new_index, wrap, freed, false)
    }

    /// `final_wipe`: used when closing or recovering. Everything that became unreferenced is
    /// wiped right after the header lands and the stored index lists nothing as pending.
    fn commit_inner(
        &mut self,
        mut new_index: Index,
        wrap: Option<WrapUpdate>,
        freed: Vec<u64>,
        final_wipe: bool,
    ) -> Result<()> {
        let target_version = wrap.as_ref().map_or(self.header.version, |w| w.version);
        if target_version != V2 {
            return Err(Error::NeedsMigration);
        }
        new_index.format = FORMAT;
        let old_region: Vec<u64> = if self.header.generation > 0 {
            (self.header.index_start..self.header.index_start + self.header.index_blocks).collect()
        } else {
            Vec::new()
        };
        // Everything not yet wiped stays listed in the stored index until a later commit
        // (or close) confirms the wipe, so a crash cannot strand unwiped blocks.
        let mut listed: Vec<u64> =
            freed.iter().chain(old_region.iter()).chain(self.pending_wipe.iter()).copied().collect();
        listed.sort_unstable();
        listed.dedup();
        new_index.pending = if final_wipe { Vec::new() } else { listed };

        let plain = Zeroizing::new(
            postcard::to_stdvec(&new_index).map_err(|e| Error::Encode(e.to_string()))?,
        );
        let n = plain.len().div_ceil(PAYLOAD).max(1);
        let generation = self.header.generation + 1;
        let start = self.alloc_run(n)?;

        let written = (|| -> Result<(Header, Vec<u8>)> {
            let mut out = vec![0u8; BLOCK_SIZE];
            for i in 0..n {
                let lo = (i * PAYLOAD).min(plain.len());
                let hi = ((i + 1) * PAYLOAD).min(plain.len());
                let aad = block_aad(
                    Kind::Index,
                    &self.header.vault_id,
                    0,
                    generation,
                    i as u64,
                    i + 1 == n,
                );
                seal_block(&self.keys.index, &aad, &plain[lo..hi], &mut out)?;
                self.file.write_all_at(&out, block_offset(start + i as u64))?;
            }
            self.file.sync_data()?;

            let mut h = self.header.clone();
            h.generation = generation;
            h.index_start = start;
            h.index_blocks = n as u64;
            h.index_len = plain.len() as u64;
            h.version = target_version;
            if let Some(w) = &wrap {
                h.kdf = w.kdf;
                h.salt = w.salt;
                h.wrap_nonce = w.nonce;
                h.wrapped_mk = w.wrapped;
            }
            let buf = h.encode(&self.keys.mac)?;
            self.file.write_all_at(&buf, ((self.active_slot ^ 1) * HEADER_SIZE) as u64)?;
            self.file.sync_all()?;
            Ok((h, buf))
        })();

        let (h, buf) = match written {
            Ok(x) => x,
            Err(e) => {
                for i in 0..n {
                    self.free_block(start + i as u64);
                }
                return Err(e);
            }
        };

        // Committed. Update in-memory state.
        let old_slot = self.active_slot;
        self.header = h;
        self.active_slot = old_slot ^ 1;
        self.index = new_index;

        if wrap.is_some() {
            // The old slot still carries the old password's wrapper: overwrite it.
            self.file.write_all_at(&buf, (old_slot * HEADER_SIZE) as u64)?;
            self.file.sync_all()?;
        }

        // Blocks freed one commit ago are no longer referenced by any header: wipe them.
        let mut now: Vec<u64> = std::mem::take(&mut self.pending_wipe);
        let later: Vec<u64> = freed.into_iter().chain(old_region).collect();
        if final_wipe {
            now.extend(later);
        } else {
            self.pending_wipe = later;
        }
        for b in now {
            self.wipe_block(b)?;
            self.free_block(b);
        }
        self.file.sync_data()?;
        Ok(())
    }

    // ---------------------------------------------------------------- blocks & space

    fn read_block(&self, b: u64, buf: &mut [u8]) -> Result<()> {
        if b as usize >= self.busy.len() {
            return Err(Error::Corrupt("block out of range"));
        }
        self.file.read_exact_at(buf, block_offset(b))?;
        Ok(())
    }

    fn wipe_block(&self, b: u64) -> Result<()> {
        let mut buf = vec![0u8; BLOCK_SIZE];
        fill_random(&mut buf)?;
        self.file.write_all_at(&buf, block_offset(b))?;
        Ok(())
    }

    fn free_block(&mut self, b: u64) {
        let i = b as usize;
        if i < self.busy.len() {
            self.busy[i] = false;
            self.alloc_hint = self.alloc_hint.min(i);
        }
    }

    fn grow(&mut self, extra: usize) -> Result<()> {
        let old = self.busy.len();
        let new = old + extra;
        let end = block_offset(new as u64);
        self.file.set_len(end)?;
        let mut chunk = vec![0u8; 1 << 20];
        let mut off = block_offset(old as u64);
        while off < end {
            let n = (chunk.len() as u64).min(end - off) as usize;
            fill_random(&mut chunk[..n])?;
            self.file.write_all_at(&chunk[..n], off)?;
            off += n as u64;
        }
        self.busy.resize(new, false);
        Ok(())
    }

    fn alloc_one(&mut self) -> Result<u64> {
        let n = self.busy.len();
        for i in self.alloc_hint..n {
            if !self.busy[i] {
                self.busy[i] = true;
                self.alloc_hint = i + 1;
                return Ok(i as u64);
            }
        }
        self.grow(GROW_BLOCKS)?;
        self.busy[n] = true;
        self.alloc_hint = n + 1;
        Ok(n as u64)
    }

    /// Allocate `n` contiguous blocks.
    fn alloc_run(&mut self, n: usize) -> Result<u64> {
        let total = self.busy.len();
        let mut run = 0;
        for i in 0..total {
            if self.busy[i] {
                run = 0;
            } else {
                run += 1;
                if run == n {
                    let s = i + 1 - n;
                    self.busy[s..=i].iter_mut().for_each(|x| *x = true);
                    return Ok(s as u64);
                }
            }
        }
        let mut k = 0;
        while k < total && !self.busy[total - 1 - k] {
            k += 1;
        }
        let extra = (n - k).div_ceil(GROW_BLOCKS) * GROW_BLOCKS;
        self.grow(extra)?;
        let s = total - k;
        self.busy[s..s + n].iter_mut().for_each(|x| *x = true);
        Ok(s as u64)
    }
}

fn lock(file: &File) -> Result<()> {
    match file.try_lock_exclusive() {
        Ok(()) => Ok(()),
        Err(e)
            if e.kind() == std::io::ErrorKind::WouldBlock
                || e.raw_os_error() == fs4::lock_contended_error().raw_os_error() =>
        {
            Err(Error::Locked)
        }
        Err(e) => Err(e.into()),
    }
}

/// Read, authenticate and decode the index; also rebuild the block-usage map and verify
/// that no block is claimed twice.
fn load_index(
    file: &File,
    h: &Header,
    keys: &Keys,
    total_blocks: usize,
) -> Result<(Index, Vec<bool>)> {
    let end = h.index_start.checked_add(h.index_blocks).ok_or(Error::Corrupt("index range"))?;
    if end > total_blocks as u64 {
        return Err(Error::Corrupt("index range"));
    }
    let n = h.index_blocks as usize;
    if h.index_len > (n * PAYLOAD) as u64 || h.index_len <= ((n - 1) * PAYLOAD) as u64 && n > 1 {
        return Err(Error::Corrupt("index length"));
    }
    let mut plain = Zeroizing::new(Vec::with_capacity(n * PAYLOAD));
    let mut buf = vec![0u8; BLOCK_SIZE];
    for i in 0..n {
        file.read_exact_at(&mut buf, block_offset(h.index_start + i as u64))?;
        let aad = block_aad(Kind::Index, &h.vault_id, 0, h.generation, i as u64, i + 1 == n);
        let p = open_block(&keys.index, &aad, &buf)?;
        plain.extend_from_slice(&p);
    }
    plain.truncate(h.index_len as usize);
    let index: Index = if h.version == V1 {
        postcard::from_bytes::<IndexV1>(&plain)
            .map(IndexV1::upgrade)
            .map_err(|_| Error::Corrupt("index decode"))?
    } else {
        let i: Index = postcard::from_bytes(&plain).map_err(|_| Error::Corrupt("index decode"))?;
        if i.format != FORMAT {
            return Err(Error::Corrupt("index format"));
        }
        i
    };

    let mut busy = vec![false; total_blocks];
    for b in h.index_start..end {
        busy[b as usize] = true;
    }
    for it in index.items.values() {
        if let Body::Blob { len, blocks } = &it.body {
            if blocks.len() != (*len as usize).div_ceil(PAYLOAD).max(1) {
                return Err(Error::Corrupt("block count"));
            }
            for &b in blocks {
                let i = b as usize;
                if i >= total_blocks || busy[i] {
                    return Err(Error::Corrupt("block map"));
                }
                busy[i] = true;
            }
        }
    }
    Ok((index, busy))
}
