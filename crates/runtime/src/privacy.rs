use crate::supervisor::is_link;
use fs2::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PRIVATE_OWNER: &str = ".hinomo-private-session";
const ACTIVE_LOCK: &str = ".active";
const OWNER_CONTENT: &[u8] = b"hinomo-private-session-v1\n";

fn owned_session(path: &Path) -> io::Result<bool> {
    let marker = path.join(PRIVATE_OWNER);
    let metadata = match fs::symlink_metadata(&marker) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(metadata.is_file()
        && !is_link(&metadata)
        && metadata.len() == OWNER_CONTENT.len() as u64
        && fs::read(marker)? == OWNER_CONTENT)
}

fn lock_file(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| is_link(&metadata)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "linked lock file",
        ));
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn open_session_lock(path: &Path) -> io::Result<Option<File>> {
    let lock_path = path.join(ACTIVE_LOCK);
    let metadata = match fs::symlink_metadata(&lock_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() || is_link(&metadata) {
        return Ok(None);
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .map(Some)
}

fn remove_session_entry(parent: &Path, entry: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(entry)?;
    if metadata.is_dir() && !is_link(&metadata) {
        let resolved = entry.canonicalize()?;
        if resolved.parent() != Some(parent) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "workspace entry escaped its parent",
            ));
        }
        return fs::remove_dir_all(&resolved);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_link(&metadata) && metadata.file_attributes() & 0x10 != 0 {
            return fs::remove_dir(entry);
        }
    }
    fs::remove_file(entry)
}

fn cleanup_owned_session(path: &Path, lock: File) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || is_link(&metadata)
        || path.canonicalize()? != path
        || !owned_session(path)?
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid private workspace",
        ));
    }

    // Retain the ownership marker and lock until every data entry has been removed.
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name() == PRIVATE_OWNER || entry.file_name() == ACTIVE_LOCK {
            continue;
        }
        remove_session_entry(path, &entry.path())?;
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name() != PRIVATE_OWNER && entry.file_name() != ACTIVE_LOCK {
            return Err(io::Error::new(
                io::ErrorKind::DirectoryNotEmpty,
                "private workspace still contains data",
            ));
        }
    }

    fs::remove_file(path.join(PRIVATE_OWNER))?;
    drop(lock);
    let result = fs::remove_file(path.join(ACTIVE_LOCK)).and_then(|()| fs::remove_dir(path));
    if result.is_err()
        && path.canonicalize().is_ok_and(|resolved| resolved == path)
        && fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir() && !is_link(&metadata))
    {
        // A failure during control-file removal must also leave a discoverable owned session.
        let lock_path = path.join(ACTIVE_LOCK);
        if matches!(fs::symlink_metadata(&lock_path), Err(error) if error.kind() == io::ErrorKind::NotFound)
        {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)?;
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path.join(PRIVATE_OWNER))?
            .write_all(OWNER_CONTENT)?;
    }
    result
}

#[derive(Debug, Clone)]
pub struct PrivateWorkspaces {
    root: PathBuf,
}

impl PrivateWorkspaces {
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        if is_link(&fs::symlink_metadata(&root)?) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "linked private root",
            ));
        }
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    fn guard(&self) -> io::Result<File> {
        let lock = lock_file(&self.root.join(".workspace-lock"))?;
        FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub fn create(&self) -> io::Result<PrivateWorkspace> {
        let _guard = self.guard()?;
        let path = self.root.join(Uuid::new_v4().to_string());
        fs::create_dir(&path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path.join(ACTIVE_LOCK))?;
        FileExt::lock_exclusive(&lock)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path.join(PRIVATE_OWNER))?
            .write_all(OWNER_CONTENT)?;
        Ok(PrivateWorkspace {
            manager: self.clone(),
            path,
            lock: Some(lock),
        })
    }

    pub fn cleanup_orphans(&self) -> io::Result<usize> {
        let _guard = self.guard()?;
        let mut removed = 0;
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if !metadata.is_dir()
                || is_link(&metadata)
                || Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err()
            {
                continue;
            }
            if !owned_session(&entry.path())? {
                continue;
            }
            let Some(lock) = open_session_lock(&entry.path())? else {
                continue;
            };
            match FileExt::try_lock_exclusive(&lock) {
                Ok(()) => {
                    cleanup_owned_session(&entry.path(), lock)?;
                    removed += 1;
                }
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.raw_os_error() == Some(33) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(removed)
    }
}

pub struct PrivateWorkspace {
    manager: PrivateWorkspaces,
    path: PathBuf,
    lock: Option<File>,
}

impl PrivateWorkspace {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn cleanup(&mut self) -> io::Result<()> {
        let _guard = self.manager.guard()?;
        let metadata = match fs::symlink_metadata(&self.path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                drop(self.lock.take());
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if !metadata.is_dir()
            || is_link(&metadata)
            || self.path.canonicalize()? != self.path
            || !owned_session(&self.path)?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid private workspace",
            ));
        }
        let lock = match self.lock.take() {
            Some(lock) => lock,
            None => {
                let lock = open_session_lock(&self.path)?.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "missing private workspace lock")
                })?;
                FileExt::try_lock_exclusive(&lock)?;
                lock
            }
        };
        cleanup_owned_session(&self.path, lock)
    }
}

impl Drop for PrivateWorkspace {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

pub fn redact_diagnostic(private: bool, message: &str) -> String {
    if private {
        "[private]".into()
    } else {
        message.into()
    }
}
