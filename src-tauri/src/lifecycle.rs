use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use ts_rs::TS;

use crate::instance::activate;

const DRAFT_EVENT: &str = "forge://quit-drafts";
const ACK_TIMEOUT: Duration = Duration::from_secs(2);
// Includes the two-second acknowledgement budget, still below the frontend's five-second lease.
const RECONCILIATION_BUDGET: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DraftState {
    has_draft: bool,
    uncertain: bool,
    // Starts at the page's load time in milliseconds, so JavaScript still holds it exactly.
    #[ts(type = "number")]
    generation: u64,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum QuitDraftAction {
    Freeze,
    Reconcile,
    Renew,
    Release,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct QuitDraftCheck {
    attempt: u32,
    check: u32,
    action: QuitDraftAction,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
pub struct QuitDraftReply {
    attempt: u32,
    check: u32,
    frozen: bool,
    state: DraftState,
}

#[derive(Default)]
struct DraftHandshake {
    next: u32,
    active: Option<u32>,
    check: u32,
    pending: Option<mpsc::SyncSender<Option<DraftState>>>,
}
struct QuitApproval {
    attempt: u32,
    generation: u64,
    expires: Instant,
}
impl QuitApproval {
    fn new(attempt: u32, generation: u64, expires: Instant, now: Instant) -> Option<Self> {
        (now < expires).then_some(Self {
            attempt,
            generation,
            expires,
        })
    }
    fn permits_exit(&self, attempt: Option<u32>, generation: u64, runtime_ready: bool, now: Instant) -> bool {
        attempt == Some(self.attempt) && generation == self.generation && runtime_ready && now < self.expires
    }
}
#[derive(Default)]
pub struct LifecycleState {
    draft: Mutex<DraftState>,
    handshake: Mutex<DraftHandshake>,
    prompt_open: AtomicBool,
    quit_approved: Mutex<Option<QuitApproval>>,
}
impl LifecycleState {
    fn update_draft(&self, request: DraftState) {
        let mut current = self.draft.lock().unwrap();
        if request.generation > current.generation {
            *current = request;
        }
    }
    pub(crate) fn begin_attempt(&self) -> Option<u32> {
        let mut gate = self.handshake.lock().unwrap();
        gate.next = gate.next.checked_add(1)?;
        gate.active = Some(gate.next);
        gate.pending = None;
        Some(gate.next)
    }
    pub(crate) fn check_drafts(
        &self,
        attempt: u32,
        action: QuitDraftAction,
        emit: impl FnOnce(QuitDraftCheck) -> bool,
    ) -> Option<DraftState> {
        let (send, receive) = mpsc::sync_channel(1);
        let request = {
            let mut gate = self.handshake.lock().unwrap();
            if gate.active != Some(attempt) {
                return None;
            }
            gate.check = gate.check.checked_add(1)?;
            gate.pending = Some(send);
            QuitDraftCheck {
                attempt,
                check: gate.check,
                action,
            }
        };
        let result = if emit(request) {
            receive.recv_timeout(ACK_TIMEOUT).ok().flatten()
        } else {
            None
        };
        let mut gate = self.handshake.lock().unwrap();
        if gate.active == Some(attempt) && gate.check == request.check {
            gate.pending = None;
        }
        result
    }
    pub(crate) fn acknowledge(&self, reply: QuitDraftReply) -> bool {
        let mut gate = self.handshake.lock().unwrap();
        if gate.active != Some(reply.attempt) || gate.check != reply.check {
            return false;
        }
        let Some(send) = gate.pending.take() else {
            return false;
        };
        let mut draft = self.draft.lock().unwrap();
        let valid = reply.frozen && (reply.state.generation > draft.generation || reply.state == *draft);
        if valid {
            *draft = reply.state;
        }
        let _ = send.send(valid.then_some(*draft));
        valid
    }
    pub(crate) fn approve(
        &self,
        attempt: u32,
        confirmed: DraftState,
        reconciled: DraftState,
        expires: Instant,
    ) -> bool {
        let gate = self.handshake.lock().unwrap();
        let current = self.draft.lock().unwrap();
        if gate.active != Some(attempt) || confirmed != reconciled || *current != reconciled {
            return false;
        }
        let mut approved = self.quit_approved.lock().unwrap();
        // Lock waits consume the original budget; receiving an acknowledgement never renews it.
        let Some(approval) = QuitApproval::new(attempt, reconciled.generation, expires, Instant::now()) else {
            return false;
        };
        *approved = Some(approval);
        true
    }
    pub(crate) fn can_exit(&self, runtime: &crate::orchestration::Orchestration) -> bool {
        let gate = self.handshake.lock().unwrap();
        let draft = self.draft.lock().unwrap();
        self.quit_approved.lock().unwrap().as_ref().is_some_and(|approval| {
            let runtime_ready = runtime.can_quit();
            // Readiness/lock work can be delayed too: sample time only after it completes.
            approval.permits_exit(gate.active, draft.generation, runtime_ready, Instant::now())
        })
    }
    fn end_attempt(&self, attempt: u32) {
        let mut gate = self.handshake.lock().unwrap();
        if gate.active == Some(attempt) {
            gate.active = None;
            gate.pending = None;
        }
        *self.quit_approved.lock().unwrap() = None;
    }
}
#[tauri::command]
pub(crate) fn set_draft_state(state: State<'_, LifecycleState>, request: DraftState) {
    state.update_draft(request);
}
#[tauri::command]
pub(crate) fn acknowledge_quit_drafts(state: State<'_, LifecycleState>, request: QuitDraftReply) -> bool {
    state.acknowledge(request)
}

pub fn handle_run_event<R: Runtime>(app: &AppHandle<R>, event: tauri::RunEvent) {
    match event {
        // Forge cannot recreate its only window, so closing hides the app as ⌘H does.
        #[cfg(target_os = "macos")]
        tauri::RunEvent::WindowEvent {
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            api.prevent_close();
            let _ = app.hide();
        }
        tauri::RunEvent::ExitRequested { api, .. } => {
            if prompt_for_quit(app) {
                api.prevent_exit();
            }
        }
        // Exit is irreversible; cleanup cannot consume a draft approval's freshness budget.
        tauri::RunEvent::Exit => {
            let runtime = &app.state::<crate::AppState>().orchestration;
            if let Err(error) = runtime.finish_shutdown() {
                eprintln!("Normal shutdown cleanup: {error:?}");
            }
        }
        _ => {}
    }
}
fn emit_check<R: Runtime>(app: &AppHandle<R>, attempt: u32, action: QuitDraftAction) -> bool {
    app.emit(
        DRAFT_EVENT,
        QuitDraftCheck {
            attempt,
            check: 0,
            action,
        },
    )
    .is_ok()
}
fn check_drafts<R: Runtime>(app: &AppHandle<R>, attempt: u32, action: QuitDraftAction) -> Option<DraftState> {
    app.state::<LifecycleState>()
        .check_drafts(attempt, action, |request| app.emit(DRAFT_EVENT, request).is_ok())
}
fn prompt_for_quit<R: Runtime>(app: &AppHandle<R>) -> bool {
    let lifecycle = app.state::<LifecycleState>();
    let runtime = app.state::<crate::AppState>().orchestration.clone();
    if lifecycle.can_exit(&runtime) {
        return false;
    }
    // Before the draft check, whose bounded wait a hidden page might miss.
    activate(app);
    if lifecycle.prompt_open.swap(true, Ordering::SeqCst) {
        return true;
    }
    let Some(attempt) = lifecycle.begin_attempt() else {
        lifecycle.prompt_open.store(false, Ordering::SeqCst);
        return true;
    };
    if app.get_webview_window("main").is_none() {
        keep_open(app, attempt);
        return true;
    }
    let app = app.clone();
    thread::spawn(move || {
        // Freeze/flush before confirmation; no boolean-only fast path may skip the editing barrier.
        let Some(draft) = check_drafts(&app, attempt, QuitDraftAction::Freeze) else {
            keep_open(&app, attempt);
            return;
        };
        let runtime = app.state::<crate::AppState>().orchestration.clone();
        if let Some((message, label)) = quit_question(draft, &runtime.groups_to_pause(), runtime.can_quit())
            && !confirm(&app, attempt, "Quit Forge?", message, label, "Cancel")
        {
            keep_open(&app, attempt);
            return;
        }
        let hints = runtime.subscribe();
        runtime.begin_shutdown();
        let mut next_prompt = Instant::now() + Duration::from_secs(5);
        let mut next_renewal = Instant::now();
        while !runtime.can_quit() {
            let _ = hints.recv_timeout(Duration::from_millis(250));
            if Instant::now() >= next_renewal {
                if !emit_check(&app, attempt, QuitDraftAction::Renew) {
                    keep_open(&app, attempt);
                    return;
                }
                next_renewal = Instant::now() + Duration::from_secs(1);
            }
            if Instant::now() >= next_prompt {
                if !confirm(
                    &app,
                    attempt,
                    "Forge cannot quit yet",
                    still_waiting(&runtime.quit_blockers()),
                    "Keep waiting",
                    "Keep Forge open",
                ) {
                    keep_open(&app, attempt);
                    return;
                }
                next_prompt = Instant::now() + Duration::from_secs(5);
            }
        }
        let expires = Instant::now() + RECONCILIATION_BUDGET;
        let Some(reconciled) = check_drafts(&app, attempt, QuitDraftAction::Reconcile) else {
            keep_open(&app, attempt);
            return;
        };
        let lifecycle = app.state::<LifecycleState>();
        if !lifecycle.approve(attempt, draft, reconciled, expires) {
            keep_open(&app, attempt);
            return;
        }
        lifecycle.prompt_open.store(false, Ordering::SeqCst);
        app.exit(0);
    });
    true
}

/// What to ask before quitting, and the label that confirms it; nothing when quitting loses and interrupts nothing.
fn quit_question(draft: DraftState, to_pause: &[String], can_quit: bool) -> Option<(String, &'static str)> {
    let (warning, label) = match (draft.has_draft, draft.uncertain) {
        (true, true) => (
            "Forge has unsaved edits and a submitted change whose outcome was not confirmed. Quitting does not prove rollback; the local draft will be lost.",
            "Quit and lose draft",
        ),
        (true, false) => (
            "Forge has unsaved edits. Quit and lose this draft?",
            "Quit and lose draft",
        ),
        (false, true) => (
            "Forge could not confirm whether a submitted change committed. Quitting does not prove rollback, and retry status will not be retained.",
            "Quit anyway",
        ),
        (false, false) if !to_pause.is_empty() => ("", "Pause and quit"),
        (false, false) if !can_quit => ("Forge is still finishing work and quits once that is done.", "Quit"),
        (false, false) => return None,
    };
    let mut parts = vec![];
    if !warning.is_empty() {
        parts.push(warning.to_owned());
    }
    if !to_pause.is_empty() {
        parts.push(format!(
            "Quitting pauses these work groups:\n{}\n\nTheir agents are interrupted and everything is saved. Resume each group after you open Forge again.",
            bullets(to_pause)
        ));
    }
    parts.push("Editing is disabled until Forge quits or you keep it open.".into());
    Some((parts.join("\n\n"), label))
}

/// Why Forge has not quit yet.
fn still_waiting(blockers: &[String]) -> String {
    let reason = if blockers.is_empty() {
        "An agent process has not exited yet, or a check is still running.".to_owned()
    } else {
        format!("Forge is waiting for these work groups:\n{}", bullets(blockers))
    };
    format!(
        "{reason}\n\nQuitting now could lose work, so Forge stays open until this is done. Editing remains disabled. If you keep Forge open, groups stay paused until you resume them."
    )
}

fn bullets(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| format!("• {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

// Dialog creation stays on the main thread; its worker renews the bounded UI freeze lease.
fn confirm<R: Runtime>(
    app: &AppHandle<R>,
    attempt: u32,
    title: &'static str,
    message: String,
    label: &'static str,
    cancel: &'static str,
) -> bool {
    let Some(window) = app.get_webview_window("main") else {
        return false;
    };
    // The window may have been closed again while Forge was pausing work.
    activate(app);
    let (send, receive) = mpsc::sync_channel(1);
    if app
        .run_on_main_thread(move || {
            let dialog = AsyncMessageDialog::new()
                .set_title(title)
                .set_description(message)
                .set_level(MessageLevel::Warning)
                .set_buttons(MessageButtons::OkCancelCustom(label.into(), cancel.into()))
                .set_parent(&window)
                .show();
            thread::spawn(move || {
                let result = tauri::async_runtime::block_on(dialog);
                let confirmed = matches!(result, MessageDialogResult::Ok)
                    || matches!(result, MessageDialogResult::Custom(value) if value == label);
                let _ = send.send(confirmed);
            });
        })
        .is_err()
    {
        return false;
    }
    loop {
        match receive.recv_timeout(Duration::from_secs(1)) {
            Ok(confirmed) => return confirmed,
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !emit_check(app, attempt, QuitDraftAction::Renew) {
                    return false;
                }
            }
        }
    }
}
fn keep_open<R: Runtime>(app: &AppHandle<R>, attempt: u32) {
    app.state::<crate::AppState>().orchestration.cancel_shutdown();
    let lifecycle = app.state::<LifecycleState>();
    lifecycle.end_attempt(attempt);
    let _ = emit_check(app, attempt, QuitDraftAction::Release);
    lifecycle.prompt_open.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_focus();
    }
}
#[cfg(target_os = "macos")]
static NATIVE_QUIT_APP: OnceLock<AppHandle> = OnceLock::new();

#[cfg(target_os = "macos")]
pub fn install_native_quit_handler(app: &AppHandle) -> Result<(), String> {
    use objc2::{MainThreadMarker, ffi, runtime::Imp, sel};
    use objc2_app_kit::NSApplication;

    NATIVE_QUIT_APP
        .set(app.clone())
        .map_err(|_| "native quit handler is already installed".to_owned())?;
    let main_thread =
        MainThreadMarker::new().ok_or_else(|| "native quit handler must be installed on the main thread".to_owned())?;
    let application = NSApplication::sharedApplication(main_thread);
    let delegate = application
        .delegate()
        .ok_or_else(|| "macOS application delegate is unavailable".to_owned())?;
    let delegate_protocol: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSApplicationDelegate> = &delegate;
    let delegate_object: &objc2::runtime::AnyObject = delegate_protocol.as_ref();
    let class = delegate_object.class() as *const _ as *mut _;
    let selector = sel!(applicationShouldTerminate:);
    let implementation: Imp = unsafe {
        std::mem::transmute::<
            unsafe extern "C-unwind" fn(
                *mut objc2::runtime::AnyObject,
                objc2::runtime::Sel,
                *mut NSApplication,
            ) -> objc2_app_kit::NSApplicationTerminateReply,
            Imp,
        >(application_should_terminate)
    };
    let added = unsafe { ffi::class_addMethod(class, selector, implementation, c"q@:@".as_ptr()) };
    if added.as_bool() {
        Ok(())
    } else {
        Err("macOS application delegate already handles termination".to_owned())
    }
}

#[cfg(target_os = "macos")]
unsafe extern "C-unwind" fn application_should_terminate(
    _delegate: *mut objc2::runtime::AnyObject,
    _selector: objc2::runtime::Sel,
    _application: *mut objc2_app_kit::NSApplication,
) -> objc2_app_kit::NSApplicationTerminateReply {
    let should_cancel = NATIVE_QUIT_APP.get().is_some_and(prompt_for_quit);
    if should_cancel {
        objc2_app_kit::NSApplicationTerminateReply::TerminateCancel
    } else {
        objc2_app_kit::NSApplicationTerminateReply::TerminateNow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn closing_the_window_keeps_it_and_starts_no_quit() {
        let app = tauri::test::mock_app();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let (send, receive) = mpsc::channel();
        app.run(move |app, event| match event {
            tauri::RunEvent::Ready => window.close().unwrap(),
            // The mock runtime requests exit only once its last window is gone.
            tauri::RunEvent::ExitRequested { .. } => send.send("window destroyed").unwrap(),
            tauri::RunEvent::MainEventsCleared => {
                send.send("close handled").unwrap();
                // Ends the mock event loop.
                window.destroy().unwrap();
            }
            tauri::RunEvent::Exit => {}
            event => handle_run_event(app, event),
        });
        assert_eq!(receive.recv().unwrap(), "close handled");
    }

    #[test]
    fn quitting_asks_once_about_the_groups_it_pauses_and_about_drafts() {
        let draft = |has_draft, uncertain| DraftState {
            has_draft,
            uncertain,
            generation: 1,
        };
        let groups = ["FG: FG-1 First".to_owned(), "OPS: OPS-7 Second".to_owned()];
        let named = "Quitting pauses these work groups:\n• FG: FG-1 First\n• OPS: OPS-7 Second\n";

        assert_eq!(quit_question(draft(false, false), &[], true), None);
        let (message, label) = quit_question(draft(false, false), &groups, false).unwrap();
        assert!(message.starts_with(named), "{message}");
        assert_eq!(label, "Pause and quit");
        // Something else is still ending.
        let (message, label) = quit_question(draft(false, false), &[], false).unwrap();
        assert!(!message.contains("pauses"), "{message}");
        assert_eq!(label, "Quit");

        for (state, warning, expected) in [
            (draft(true, false), "unsaved edits", "Quit and lose draft"),
            (draft(false, true), "could not confirm", "Quit anyway"),
            (draft(true, true), "outcome was not confirmed", "Quit and lose draft"),
        ] {
            let (message, label) = quit_question(state, &[], true).unwrap();
            assert!(message.contains(warning) && !message.contains("pauses"), "{message}");
            assert_eq!(label, expected);
            let (message, label) = quit_question(state, &groups, false).unwrap();
            assert!(message.contains(warning) && message.contains(named), "{message}");
            assert_eq!(label, expected);
        }
    }

    #[test]
    fn a_quit_that_has_to_wait_says_what_for() {
        let message = still_waiting(&["FG: FG-1 First: It is still pausing.".to_owned()]);
        assert!(
            message.contains("\n• FG: FG-1 First: It is still pausing.\n"),
            "{message}"
        );
        assert!(still_waiting(&[]).contains("has not exited"));
    }

    #[test]
    fn acknowledged_reconciliation_cannot_refresh_an_expired_deadline() {
        let state = LifecycleState::default();
        let attempt = state.begin_attempt().unwrap();
        let draft = DraftState {
            has_draft: true,
            uncertain: false,
            generation: 1,
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let reconciled = state
            .check_drafts(attempt, QuitDraftAction::Reconcile, |request| {
                state.acknowledge(QuitDraftReply {
                    attempt,
                    check: request.check,
                    frozen: true,
                    state: draft,
                })
            })
            .unwrap();
        assert_eq!(reconciled, draft);
        // Advance only the production decision's explicit Instant input, not a second clock/scheduler.
        let delayed = deadline + Duration::from_millis(1);
        assert!(QuitApproval::new(attempt, reconciled.generation, deadline, delayed).is_none());
        let approval = QuitApproval::new(
            attempt,
            reconciled.generation,
            deadline,
            deadline - Duration::from_millis(1),
        )
        .unwrap();
        assert!(approval.permits_exit(
            Some(attempt),
            reconciled.generation,
            true,
            deadline - Duration::from_millis(1)
        ));
        assert!(!approval.permits_exit(Some(attempt), reconciled.generation, true, delayed));
        assert!(!approval.permits_exit(Some(attempt), reconciled.generation, true, deadline));
    }

    #[test]
    fn expired_reconciliation_is_not_installed_even_when_the_real_runtime_is_quit_ready() {
        let state = LifecycleState::default();
        let attempt = state.begin_attempt().unwrap();
        let draft = DraftState {
            has_draft: true,
            uncertain: false,
            generation: 1,
        };
        let expired = Instant::now();
        let reconciled = state
            .check_drafts(attempt, QuitDraftAction::Reconcile, |request| {
                state.acknowledge(QuitDraftReply {
                    attempt,
                    check: request.check,
                    frozen: true,
                    state: draft,
                })
            })
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let runtime = crate::orchestration::Orchestration::new(
            forge_core::ForgeStore::initialize(directory.path().join("forge.sqlite")).unwrap(),
        );
        runtime.begin_shutdown();
        assert!(runtime.can_quit());
        assert!(!state.approve(attempt, draft, reconciled, expired));
        assert!(!state.can_exit(&runtime));
    }

    #[test]
    fn draft_handshake_rejects_missing_stale_reordered_and_unfrozen_replies() {
        let state = LifecycleState::default();
        let first = state.begin_attempt().unwrap();
        let mut stale = None;
        assert!(
            state
                .check_drafts(first, QuitDraftAction::Freeze, |request| {
                    stale = Some(request);
                    false
                })
                .is_none()
        );
        let stale = stale.unwrap();
        assert!(!state.acknowledge(QuitDraftReply {
            attempt: stale.attempt,
            check: stale.check,
            frozen: true,
            state: DraftState::default()
        }));
        let second = state.begin_attempt().unwrap();
        let initial = DraftState {
            has_draft: true,
            uncertain: false,
            generation: 2,
        };
        assert_eq!(
            state.check_drafts(second, QuitDraftAction::Freeze, |request| {
                assert!(!state.acknowledge(QuitDraftReply {
                    attempt: first,
                    check: request.check,
                    frozen: true,
                    state: initial
                }));
                state.acknowledge(QuitDraftReply {
                    attempt: request.attempt,
                    check: request.check,
                    frozen: true,
                    state: initial,
                })
            }),
            Some(initial)
        );
        state.update_draft(DraftState {
            generation: 1,
            ..DraftState::default()
        });
        assert_eq!(*state.draft.lock().unwrap(), initial);
        assert!(
            state
                .check_drafts(second, QuitDraftAction::Reconcile, |request| {
                    assert!(!state.acknowledge(QuitDraftReply {
                        attempt: second,
                        check: request.check - 1,
                        frozen: true,
                        state: initial
                    }));
                    state.acknowledge(QuitDraftReply {
                        attempt: second,
                        check: request.check,
                        frozen: false,
                        state: initial,
                    });
                    true
                })
                .is_none()
        );
        let before = Instant::now();
        assert!(
            state
                .check_drafts(second, QuitDraftAction::Reconcile, |_| true)
                .is_none()
        );
        assert!(before.elapsed() >= ACK_TIMEOUT);
        state.end_attempt(second);
        assert!(!state.approve(second, initial, initial, Instant::now() + RECONCILIATION_BUDGET));
    }

    #[test]
    fn draft_handshake_accepts_freshly_loaded_pages_after_many_earlier_changes() {
        let state = LifecycleState::default();
        let groups = ["FG: FG-1 First".to_owned()];
        // A page counts its changes from the millisecond it loaded.
        for (loaded, has_draft) in [
            (1_798_531_200_000, true),
            (1_798_531_201_000, false),
            (1_798_531_202_000, true),
            (1_798_531_203_000, false),
        ] {
            let attempt = state.begin_attempt().unwrap();
            let fresh = DraftState {
                has_draft,
                uncertain: false,
                generation: loaded,
            };
            let accepted = state
                .check_drafts(attempt, QuitDraftAction::Freeze, |request| {
                    state.acknowledge(QuitDraftReply {
                        attempt,
                        check: request.check,
                        frozen: true,
                        state: fresh,
                    })
                })
                .unwrap();
            assert_eq!(accepted, fresh);
            let warns =
                |question: Option<(String, _)>| question.is_some_and(|(text, _)| text.contains("unsaved edits"));
            assert_eq!(warns(quit_question(accepted, &[], true)), has_draft);
            assert_eq!(quit_question(accepted, &[], true).is_some(), has_draft);
            let (message, _) = quit_question(accepted, &groups, false).unwrap();
            assert!(message.contains("FG: FG-1 First"), "{message}");
            state.end_attempt(attempt);
            for change in 1..=500 {
                state.update_draft(DraftState {
                    has_draft: change % 2 == 0,
                    uncertain: false,
                    generation: loaded + change,
                });
            }
        }
    }
}
