use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use fs2::FileExt;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, Runtime};

pub enum InstanceClaim {
    Primary(PrimaryInstance),
    Secondary,
}

pub struct PrimaryInstance {
    _lock: File,
    activation_path: PathBuf,
}

impl PrimaryInstance {
    pub fn listen<R: Runtime>(&self, app: AppHandle<R>) {
        let activation_path = self.activation_path.clone();
        thread::spawn(move || {
            loop {
                match fs::metadata(&activation_path) {
                    Ok(metadata) if metadata.len() > 0 => {
                        if let Err(error) = File::create(&activation_path) {
                            eprintln!("Forge instance activation could not be acknowledged: {error}");
                        }
                        activate(&app);
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!("Forge instance activation failed: {error}"),
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
    }
}

pub(crate) fn activate<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
        let _ = app.run_on_main_thread(|| {
            use objc2::MainThreadMarker;
            use objc2_app_kit::NSApplication;

            if let Some(main_thread) = MainThreadMarker::new() {
                #[allow(deprecated)]
                NSApplication::sharedApplication(main_thread).activateIgnoringOtherApps(true);
            }
        });
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn canonical_data_path(path: &Path) -> io::Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("data path has no parent"))?;
    Ok(parent.canonicalize()?.join(
        path.file_name()
            .ok_or_else(|| io::Error::other("data path has no file name"))?,
    ))
}

pub fn claim(data_path: &Path) -> io::Result<InstanceClaim> {
    let key = datastore_key(data_path);
    let lock_path = PathBuf::from(format!("/tmp/forge-{key}.lock"));
    let activation_path = PathBuf::from(format!("/tmp/forge-{key}.activate"));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)?;
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600))?;

    match lock.try_lock_exclusive() {
        Ok(()) => {
            File::create(&activation_path)?;
            fs::set_permissions(&activation_path, fs::Permissions::from_mode(0o600))?;
            Ok(InstanceClaim::Primary(PrimaryInstance {
                _lock: lock,
                activation_path,
            }))
        }
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            notify_primary(&activation_path)?;
            Ok(InstanceClaim::Secondary)
        }
        Err(error) => Err(error),
    }
}

fn notify_primary(activation_path: &Path) -> io::Result<()> {
    for attempt in 0..100 {
        match OpenOptions::new().append(true).open(activation_path) {
            Ok(mut activation) => {
                activation.write_all(b"activate\n")?;
                return activation.flush();
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && attempt < 99 => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

fn datastore_key(data_path: &Path) -> String {
    let digest = Sha256::digest(data_path.as_os_str().as_encoded_bytes());
    digest[..12].iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_desktop_instance_is_claimed_per_datastore() {
        let root = std::env::temp_dir().join(format!("forge-instance-{}", std::process::id()));
        let first_path = root.join("first/forge.sqlite3");
        let second_path = root.join("second/forge.sqlite3");
        let first = claim(&first_path).unwrap();
        assert!(matches!(claim(&first_path).unwrap(), InstanceClaim::Secondary));
        let second = claim(&second_path).unwrap();
        assert!(matches!(first, InstanceClaim::Primary(_)));
        assert!(matches!(second, InstanceClaim::Primary(_)));
    }

    #[test]
    fn simultaneous_launches_publish_activation_before_secondaries_return() {
        use std::sync::{Arc, Barrier};

        let path =
            Arc::new(std::env::temp_dir().join(format!("forge-instance-race-{}/forge.sqlite3", std::process::id())));
        let barrier = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let barrier = barrier.clone();
                thread::spawn(move || {
                    barrier.wait();
                    claim(&path).unwrap()
                })
            })
            .collect();
        let claims: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
        assert_eq!(
            claims
                .iter()
                .filter(|claim| matches!(claim, InstanceClaim::Primary(_)))
                .count(),
            1
        );
        assert_eq!(
            claims
                .iter()
                .filter(|claim| matches!(claim, InstanceClaim::Secondary))
                .count(),
            7
        );
    }
}
