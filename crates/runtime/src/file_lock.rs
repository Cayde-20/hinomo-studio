use std::{fs::File, io, ops::Deref};

/// An advisory lock that is released explicitly on drop.
///
/// Closing the file is not enough on Unix: a child forked by another thread shares the
/// open file description until it calls `exec`, which keeps the lock held after the close.
#[derive(Debug)]
pub struct LockedFile(File);

impl LockedFile {
    pub(crate) fn exclusive(file: File) -> io::Result<Self> {
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(Self(file))
    }

    pub(crate) fn try_exclusive(file: File) -> io::Result<Self> {
        fs2::FileExt::try_lock_exclusive(&file)?;
        Ok(Self(file))
    }

    pub(crate) fn try_shared(file: File) -> io::Result<Self> {
        fs2::FileExt::try_lock_shared(&file)?;
        Ok(Self(file))
    }
}

impl Deref for LockedFile {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl Drop for LockedFile {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn drop_releases_the_lock_while_an_inherited_descriptor_is_open() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock");
        let lock = LockedFile::try_exclusive(File::create(&path).unwrap()).unwrap();
        // A forked child shares the open file description in the same way.
        let inherited = lock.try_clone().unwrap();
        assert!(LockedFile::try_exclusive(File::open(&path).unwrap()).is_err());
        drop(lock);
        assert!(LockedFile::try_exclusive(File::open(&path).unwrap()).is_ok());
        drop(inherited);
    }
}
