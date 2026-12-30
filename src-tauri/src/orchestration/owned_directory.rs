//! Recognizes a directory again: by a handle kept open, or in a later launch by recorded facts.
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Mutex,
    time::SystemTime,
};

/// No device number: it may differ once the Mac restarts. The creation time tells a reused inode apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct DirectoryFacts {
    inode: u64,
    created: SystemTime,
}

impl DirectoryFacts {
    fn of(directory: &File) -> io::Result<Self> {
        let metadata = directory.metadata()?;
        Ok(Self {
            inode: metadata.ino(),
            created: metadata.created()?,
        })
    }
}

#[derive(Debug)]
enum Known {
    /// Open, so a replacement cannot reuse its filesystem identity.
    Open(File),
    Recorded(DirectoryFacts),
}

#[derive(Debug)]
pub(super) struct OwnedDirectory(Mutex<Known>);

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(path)
}

impl OwnedDirectory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        Ok(Self(Mutex::new(Known::Open(open(path)?))))
    }

    pub(super) fn recorded(facts: DirectoryFacts) -> Self {
        Self(Mutex::new(Known::Recorded(facts)))
    }

    pub(super) fn facts(&self) -> io::Result<DirectoryFacts> {
        match &*self.0.lock().unwrap() {
            Known::Open(directory) => DirectoryFacts::of(directory),
            Known::Recorded(facts) => Ok(facts.clone()),
        }
    }

    /// Whether `path` is this directory itself, not a link to it. Recorded facts that match are held open from then on.
    pub(super) fn is_at(&self, path: &Path) -> io::Result<bool> {
        let found = std::fs::symlink_metadata(path)?;
        let mut known = self.0.lock().unwrap();
        match &*known {
            Known::Open(directory) => {
                let directory = directory.metadata()?;
                Ok((directory.dev(), directory.ino()) == (found.dev(), found.ino()))
            }
            Known::Recorded(facts) => {
                if !found.is_dir() {
                    return Ok(false);
                }
                let directory = open(path)?;
                if DirectoryFacts::of(&directory)? != *facts {
                    return Ok(false);
                }
                *known = Known::Open(directory);
                Ok(true)
            }
        }
    }
}
