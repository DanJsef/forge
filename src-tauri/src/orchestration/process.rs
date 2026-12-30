//! A process recognized again by a later launch of Forge: its ID may meanwhile belong to another program, so its start
//! time tells them apart.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Process {
    pub(super) id: u32,
    /// Seconds and microseconds since the epoch.
    started: (u64, u64),
}

impl Process {
    /// The process running under `id` now.
    #[cfg(target_os = "macos")]
    pub(super) fn running(id: u32) -> Option<Self> {
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: the buffer is `size` bytes long, and it is read only once the call has filled all of it.
        let info = unsafe {
            if libc::proc_pidinfo(id as i32, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) != size {
                return None;
            }
            info.assume_init()
        };
        Some(Self {
            id,
            started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
        })
    }

    /// Forge ships for macOS only; elsewhere no process is recognized again.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn running(_id: u32) -> Option<Self> {
        None
    }

    pub(super) fn is_running(&self) -> bool {
        Self::running(self.id).as_ref() == Some(self)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn another_program_under_the_same_id_is_not_the_recorded_process() {
        let recorded = Process::running(std::process::id()).unwrap();
        assert!(recorded.is_running());
        let earlier = Process {
            started: (recorded.started.0 - 60, recorded.started.1),
            ..recorded
        };
        assert!(!earlier.is_running());
    }

    #[test]
    fn an_exited_process_is_not_running() {
        let mut child = std::process::Command::new("sleep").arg("600").spawn().unwrap();
        let recorded = Process::running(child.id()).unwrap();
        assert!(recorded.is_running());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!recorded.is_running());
    }
}
