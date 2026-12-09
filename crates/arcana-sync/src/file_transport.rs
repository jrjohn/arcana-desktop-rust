//! [`SyncTransport`] over a shared directory (network share, synced folder, USB stick).
//!
//! Each node appends its changes as JSON lines to `<shared>/<node>.jsonl` and reads every
//! other node's file from where it stopped last time. The read positions are kept in a local
//! cursor file, so a restart neither replays nor loses changes. The shared directory must
//! already exist: when it is missing (share unmounted, stick removed) push and pull fail with
//! a network error, the sync service reports `Offline` and local writes stay queued.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use arcana_core::{AppError, AppResult, ErrorCode};
use async_trait::async_trait;

use crate::{SyncChange, SyncTransport};

/// Shared-directory transport (see the module docs).
#[derive(Debug)]
pub struct FileSyncTransport {
    shared_dir: PathBuf,
    cursor_file: PathBuf,
    io: Mutex<()>,
}

fn offline(dir: &Path, e: &dyn std::fmt::Display) -> AppError {
    AppError::Network {
        code: ErrorCode::NetworkUnavailable,
        message: format!("sync folder {} unavailable: {e}", dir.display()),
        inner: None,
    }
}

fn data_err(e: &dyn std::fmt::Display) -> AppError {
    AppError::data(ErrorCode::DataCorruption, e.to_string())
}

/// A node id usable as a file name (no path separators or dots that could escape the dir).
fn file_stem(node_id: &str) -> String {
    node_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

impl FileSyncTransport {
    /// `shared_dir`: the directory every replica reaches; `cursor_file`: this replica's local
    /// read positions (not shared).
    #[must_use]
    pub fn new(shared_dir: impl Into<PathBuf>, cursor_file: impl Into<PathBuf>) -> Self {
        Self {
            shared_dir: shared_dir.into(),
            cursor_file: cursor_file.into(),
            io: Mutex::new(()),
        }
    }

    #[must_use]
    pub fn shared_dir(&self) -> &Path {
        &self.shared_dir
    }

    fn check_online(&self) -> AppResult<()> {
        match fs::metadata(&self.shared_dir) {
            Ok(m) if m.is_dir() => Ok(()),
            Ok(_) => Err(offline(&self.shared_dir, &"not a directory")),
            Err(e) => Err(offline(&self.shared_dir, &e)),
        }
    }

    fn cursors(&self) -> AppResult<BTreeMap<String, u64>> {
        match fs::read_to_string(&self.cursor_file) {
            Ok(s) => serde_json::from_str(&s).map_err(|e| data_err(&e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(data_err(&e)),
        }
    }

    fn save_cursors(&self, cursors: &BTreeMap<String, u64>) -> AppResult<()> {
        if let Some(parent) = self.cursor_file.parent() {
            fs::create_dir_all(parent).map_err(|e| data_err(&e))?;
        }
        let tmp = self.cursor_file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(cursors).map_err(|e| data_err(&e))?)
            .map_err(|e| data_err(&e))?;
        fs::rename(&tmp, &self.cursor_file).map_err(|e| data_err(&e))
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, ()>> {
        self.io.lock().map_err(|e| data_err(&e))
    }

    fn push_blocking(&self, changes: &[SyncChange]) -> AppResult<()> {
        let _io = self.lock()?;
        self.check_online()?;
        let mut by_node: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        for c in changes {
            let buf = by_node.entry(c.origin_node.as_str()).or_default();
            serde_json::to_writer(&mut *buf, c).map_err(|e| data_err(&e))?;
            buf.push(b'\n');
        }
        for (node, buf) in by_node {
            let path = self.shared_dir.join(format!("{}.jsonl", file_stem(node)));
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| offline(&self.shared_dir, &e))?;
            f.write_all(&buf)
                .map_err(|e| offline(&self.shared_dir, &e))?;
            f.sync_data().map_err(|e| offline(&self.shared_dir, &e))?;
        }
        Ok(())
    }

    fn pull_blocking(&self, node_id: &str) -> AppResult<Vec<SyncChange>> {
        let _io = self.lock()?;
        self.check_online()?;
        let own = format!("{}.jsonl", file_stem(node_id));
        let mut cursors = self.cursors()?;
        let mut out = Vec::new();
        let entries = fs::read_dir(&self.shared_dir).map_err(|e| offline(&self.shared_dir, &e))?;
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy() != own))
            .collect();
        files.sort();
        for path in files {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let from = cursors.get(&name).copied().unwrap_or(0);
            let mut f = fs::File::open(&path).map_err(|e| offline(&self.shared_dir, &e))?;
            f.seek(SeekFrom::Start(from))
                .map_err(|e| offline(&self.shared_dir, &e))?;
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)
                .map_err(|e| offline(&self.shared_dir, &e))?;
            // Only complete lines: a writer may be mid-append.
            let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
                continue;
            };
            for line in buf[..end].split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
                let change: SyncChange = serde_json::from_slice(line).map_err(|e| data_err(&e))?;
                if change.origin_node != node_id {
                    out.push(change);
                }
            }
            cursors.insert(name, from + end as u64 + 1);
        }
        self.save_cursors(&cursors)?;
        Ok(out)
    }
}

#[async_trait]
impl SyncTransport for FileSyncTransport {
    async fn push(&self, changes: &[SyncChange]) -> AppResult<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.push_blocking(changes)
    }

    async fn pull(&self, node_id: &str) -> AppResult<Vec<SyncChange>> {
        self.pull_blocking(node_id)
    }
}
