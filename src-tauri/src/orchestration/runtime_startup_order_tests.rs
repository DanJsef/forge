use super::*;
use std::{
    io,
    os::unix::fs::PermissionsExt,
    process::{Child, ExitStatus},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

struct Root {
    child: Child,
    reveal: Arc<AtomicBool>,
}
impl native_process::ManagedRoot for Root {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.reveal.load(Ordering::SeqCst) {
            self.child.try_wait()
        } else {
            Ok(None)
        }
    }
    fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }
}
struct Release(Vec<Arc<AtomicBool>>);
impl Drop for Release {
    fn drop(&mut self) {
        for reveal in &self.0 {
            reveal.store(true, Ordering::SeqCst);
        }
    }
}

#[test]
fn startup_uncertainty_snapshot_clears_in_either_exit_order_or_concurrent_exits() {
    for order in [Some([0, 1]), Some([1, 0]), None] {
        let reveals: Vec<_> = (0..2).map(|_| Arc::new(AtomicBool::new(false))).collect();
        let _release = Release(reveals.clone());
        let installed = native_process::InstalledPi::with_root_factory({
            let reveals = reveals.clone();
            let next = AtomicUsize::new(0);
            move |child| {
                Box::new(Root {
                    child,
                    reveal: reveals[next.fetch_add(1, Ordering::SeqCst)].clone(),
                })
            }
        });
        let f = Fixture::with_installed(installed);
        for n in 3..=4 {
            f.store
                .create_ticket(CreateTicket {
                    request_key: format!("child-{n}"),
                    project_prefix: "RT".into(),
                    title: format!("Child {n}"),
                    description: None,
                    stage: Some(Stage::Backlog),
                    parent_ref: Some("RT-1".into()),
                    label_ids: None,
                })
                .unwrap();
        }
        *f.pi.native_tickets.lock().unwrap() = Some(vec!["RT-2".into(), "RT-3".into()]);
        let runtime = f._dir.path().join("startup-runtime");
        std::fs::write(&runtime, "#!/bin/sh\nprintf '\\377\\n'\nexec /bin/sleep 30\n").unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
        *f.pi.real_tuple.lock().unwrap() = Some(NativeTuple {
            runtime: runtime.display().to_string(),
            executable: "fixture-cli".into(),
            pi_version: "fixture".into(),
            runtime_version: "fixture".into(),
            path_entries: super::native_tests::desktop_path(),
        });
        f.start();
        f.command("prompt");
        let uncertain = f.until(|s| {
            s.assignments.len() == 3 && s.assignments.iter().filter(|a| a.root == RootState::Uncertain).count() == 2
        });
        assert!(uncertain.native_cleanup_pending);
        if let Some([first, second]) = order {
            reveals[first].store(true, Ordering::SeqCst);
            let one = f.until(|s| s.assignments.iter().filter(|a| a.root == RootState::Exited).count() == 1);
            assert!(one.native_cleanup_pending, "remaining root still needs observation");
            reveals[second].store(true, Ordering::SeqCst);
        } else {
            for reveal in &reveals {
                reveal.store(true, Ordering::SeqCst);
            }
        }
        let exited = f.until(|s| s.assignments.iter().filter(|a| a.root == RootState::Exited).count() == 2);
        assert!(
            !exited.native_cleanup_pending,
            "uncertainty cannot outlive the last failed startup root: {order:?}"
        );
        assert_eq!(
            exited.assignments.iter().find(|a| a.ticket_ref == "RT-4").unwrap().root,
            RootState::Owned
        );
        assert!(
            f.commands.try_recv().is_err(),
            "no cancellation or autonomous prompt to the unrelated session"
        );
        f.runtime.stop_group(GroupTarget { group_id: exited.id }).unwrap();
        f.events.send(json!({"type":"fixture_exit"})).unwrap();
        f.until(|s| s.status == GroupStatus::Stopped);
    }
}
