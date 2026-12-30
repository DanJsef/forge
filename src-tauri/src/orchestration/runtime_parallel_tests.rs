use super::super::scripted_session::events;
use super::super::session_protocol::*;
use super::neutral::NeutralFixture;
use super::support as n;
use super::*;

#[test]
fn startup_failure_is_local_and_the_next_independent_child_starts_without_relaunch() {
    let (f, mixed) = n::Mixed::fixture();
    n::child(&f, "Independent");
    n::child(&f, "Waiting on failed startup");
    n::block(&f, "RT-2", "RT-4");
    mixed
        .failures
        .lock()
        .unwrap()
        .insert("RT-2".into(), "runtime resource limit".into());
    let agent = f.agents.wire(None);
    f.start();
    let p = n::prompt(&agent);
    assert!(p.text.contains("Ticket: RT-3"));
    f.until(|s| s.assignments.len() == 2 && s.assignments[0].root == RootState::NoSpawn);
    assert_eq!(n::ticket(&f, "RT-2").attention, ["runtime resource limit"]);
    assert!(n::ticket(&f, "RT-3").attention.is_empty());
    assert_eq!(f.store.get_ticket("RT-4").unwrap().ticket.stage, Stage::Backlog);
    n::started(&agent, &p);
    n::assistant_partial(&agent, "independent activity");
    f.until(|_| {
        n::ticket(&f, "RT-3")
            .conversation
            .iter()
            .any(|e| e.text == "independent activity")
    });
    let a = n::ticket(&f, "RT-3");
    let report = json!({"assignment_id": a.id, "tool_payload": {"outcome": "done", "summary": "Existing committed outcome meets requirements"}});
    n::submit_descriptor(&f, &agent, &report);
    n::settle(&agent);
    f.until(|_| n::ticket(&f, "RT-3").settled);
    assert!(
        n::ticket(&f, "RT-3").result.unwrap().candidate_ready,
        "local attention does not veto independent candidates"
    );
    assert!(
        agent.try_command().is_none(),
        "idle retained session receives no autonomous work or retry"
    );
    n::stop(&f, &[&agent]);
}

#[test]
fn native_failure_and_stop_agent_do_not_cancel_or_consume_another_sessions_input() {
    let f = NeutralFixture::new();
    n::child(&f, "Independent");
    n::child(&f, "Dependent");
    n::block(&f, "RT-2", "RT-4");
    let main = f.agents.wire(None);
    let other = f.agents.wire(Some("RT-3"));
    f.start();
    let first = n::prompt(&main);
    let second = n::prompt(&other);
    n::started(&main, &first);
    n::started(&other, &second);
    f.until(|_| {
        n::ticket(&f, "RT-3").input == InputState::Accepted && n::ticket(&f, "RT-2").input == InputState::Accepted
    });
    let s = f.runtime.snapshot().unwrap();
    let independent = n::ticket(&f, "RT-3");
    f.runtime
        .send_message(SendMessage {
            target: AssignmentTarget {
                group_id: s.id.clone(),
                assignment_id: independent.id.clone(),
            },
            expected_input_revision: 0,
            message: "Only RT-3 receives this".into(),
        })
        .unwrap();
    main.emit(SessionEvent::Retry {
        ended: true,
        failed: true,
    });
    let input = n::prompt(&other);
    assert_eq!(input.text, "Only RT-3 receives this");
    n::disposal(&main);
    assert!(other.try_command().is_none(), "other session is not canceled");
    other.emit(events::ack(&input.input, Disposition::Queued));
    f.until(|_| n::ticket(&f, "RT-3").input == InputState::Accepted);
    assert!(n::ticket(&f, "RT-3").attention.is_empty());
    assert_eq!(f.store.get_ticket("RT-4").unwrap().ticket.stage, Stage::Backlog);
    f.runtime
        .stop_assignment(AssignmentTarget {
            group_id: s.id.clone(),
            assignment_id: independent.id,
        })
        .unwrap();
    n::disposal(&other);
    n::exit(&[&main, &other]);
    f.until(|s| s.assignments.iter().all(|a| a.root == RootState::Exited));
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Attention);
    f.runtime.stop_group(GroupTarget { group_id: s.id }).unwrap();
    f.until(|s| s.status == GroupStatus::Stopped);
}

#[cfg(unix)]
#[test]
#[expect(clippy::too_many_lines)]
fn native_startup_roots_are_isolated_while_an_unrelated_session_remains_live() {
    use std::{
        io,
        os::unix::fs::PermissionsExt,
        process::{Child, ExitStatus},
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
    };
    struct DelayedRoot {
        child: Child,
        reveal: Arc<AtomicBool>,
    }
    impl native_process::ManagedRoot for DelayedRoot {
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
    struct RevealOnDrop(Arc<AtomicBool>);
    impl Drop for RevealOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let reveal = Arc::new(AtomicBool::new(false));
    let _release = RevealOnDrop(reveal.clone());
    let (spawned, spawns) = mpsc::channel();
    let hidden_pid = Arc::new(AtomicU32::new(0));
    let installed = native_process::InstalledPi::with_root_factory({
        let reveal = reveal.clone();
        let hidden_pid = hidden_pid.clone();
        move |child| {
            let first = hidden_pid
                .compare_exchange(0, child.id(), Ordering::SeqCst, Ordering::SeqCst)
                .is_ok();
            spawned.send(()).unwrap();
            Box::new(DelayedRoot {
                child,
                reveal: if first {
                    reveal.clone()
                } else {
                    Arc::new(AtomicBool::new(true))
                },
            })
        }
    });
    let (f, mixed) = n::Mixed::fixture();
    n::child(&f, "Independent startup");
    n::child(&f, "Continuing live session");
    let dir = Path::new(&f.request.workspace_parent).to_path_buf();
    let runtime = dir.join("startup-runtime");
    std::fs::write(
        &runtime,
        format!(
            "#!/bin/sh\nprintf '%s' \"$$\" > '{}/'\"${{PWD##*/}}\".pid\nprintf '\\377\\n'\nexec /bin/sleep 30\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tuple = NativeTuple {
        runtime: runtime.display().to_string(),
        executable: "fixture-cli".into(),
        pi_version: "fixture".into(),
        runtime_version: "fixture".into(),
        path_entries: super::native_tests::desktop_path(),
    };
    *mixed.native.lock().unwrap() = Some((installed, tuple, vec!["RT-2".into(), "RT-3".into()]));
    let agent = f.agents.wire(None);
    f.start();
    for _ in 0..2 {
        spawns
            .recv_timeout(super::scripted_session::HANG_GUARD)
            .expect("local startup uncertainty must not impose a global process cap");
    }
    n::prompt(&agent);
    let s = f.until(|s| {
        s.assignments.len() == 3 && s.assignments.iter().filter(|a| a.root == RootState::Exited).count() == 1
    });
    for ticket in ["RT-2", "RT-3"] {
        let a = n::ticket(&f, ticket);
        let filename = Path::new(&a.workspace.unwrap().path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let pid: u32 = std::fs::read_to_string(dir.join(format!("{filename}.pid")))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            a.root,
            if pid == hidden_pid.load(Ordering::SeqCst) {
                RootState::Uncertain
            } else {
                RootState::Exited
            }
        );
    }
    assert!(!f.runtime.can_quit());
    assert_eq!(n::ticket(&f, "RT-4").root, RootState::Owned);
    reveal.store(true, Ordering::SeqCst);
    f.until(|s| s.assignments.iter().filter(|a| a.root == RootState::Exited).count() == 2);
    assert_eq!(
        n::ticket(&f, "RT-4").root,
        RootState::Owned,
        "startup cleanup is observed without waiting for unrelated sessions"
    );
    assert!(
        agent.try_command().is_none(),
        "unrelated session receives no cancellation or autonomous prompt"
    );
    f.runtime.stop_group(GroupTarget { group_id: s.id }).unwrap();
    assert_eq!(f.runtime.snapshot().unwrap().status, GroupStatus::Stopping);
    agent.exit();
    f.until(|s| s.status == GroupStatus::Stopped);
    assert!(f.runtime.can_quit());
}
