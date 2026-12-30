use std::{thread, time::Duration};

use forge_core::{
    AddComment, ArchiveProject, BulkChangeResult, BulkChangeTicket, BulkChangeTickets, BulkTrashPreview,
    BulkTrashResult, ChangeDependency, ChangeState, CommentMutation, CommentPage, CoreError, CreateLabel,
    CreateProject, CreateTicket, CreateWorkflow, DataVersionMonitor, DeleteComment, DeleteLabel, DeleteWorkflow,
    DependencyMutation, FindTickets, ForgeStore, Label, LabelDeletionPreview, LabelDeletionResult, LabelMutation,
    LabelSettings, ListComments, MakeDefaultWorkflow, Project, ProjectExecutionMutation, ProjectMutation,
    ProjectTicketCount, ProjectWorkflow, RefreshEvent, RenameLabel, RenameProject, RenameWorkflow, RestoreProject,
    RestoreResult, RestoreTickets, SetLabelRequirement, TicketAncestors, TicketCreateResult, TicketDetails,
    TicketMutation, TicketPage, TicketSummary, TrashPreview, TrashResult, TrashTicket, TrashTickets, UpdateComment,
    UpdateProjectExecutionSettings, UpdateTicket, WorkflowMutation, WorkflowStartingPoints, default_data_path,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

mod attachments;
mod instance;
mod lifecycle;
pub use attachments::{AddAttachmentItem, AddAttachmentOutcome, AddAttachments, AttachmentTextPreview};
pub use lifecycle::{DraftState, QuitDraftAction, QuitDraftCheck, QuitDraftReply};
pub mod orchestration;

use instance::{InstanceClaim, canonical_data_path, claim};
use lifecycle::{LifecycleState, handle_run_event};

const REFRESH_EVENT: &str = "forge://refresh";
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);

struct AppState {
    store: ForgeStore,
    workspace_parent: std::path::PathBuf,
    orchestration: std::sync::Arc<orchestration::Orchestration>,
}

use orchestration::{
    branch_operations::{self, BranchChange, ResetMode, ResetOutcome},
    local_changes::{self, CommittedChanges, LocalChanges},
    operator_branches::{self, BranchOutcome, CreateBranch, DetachHead, SwitchBranch},
    remote_checkout::{self, RemoteCheckout, RemoteCheckoutOutcome},
    remote_exchange::{self, DeleteRemoteOutcome, PublishOutcome, PushOutcome, PushTagOutcome},
    repository_browser::{self, BrowseError, CommitPatch, RepositoryView, Tag},
    repository_fetch::{self, FetchReport},
    repository_merge::{self, MergeIntoCurrent, MergeOutcome},
    repository_pull::{self, PullOutcome, PullTarget},
    repository_rebase::{self, RebaseOutcome},
    stashes, tag_operations,
};

async fn run_blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| CoreError::task_join(error.to_string()))?
}

/// Runs an operator Git operation (FG-135) off the async runtime, like `run_blocking`.
async fn run_git<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, BrowseError> + Send + 'static,
) -> Result<T, BrowseError> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| BrowseError::Unavailable(error.to_string()))?
}

#[tauri::command]
async fn project_git_repository(
    state: State<'_, AppState>,
    project_prefix: String,
    depth: usize,
) -> Result<RepositoryView, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_browser::browse_to(&store, &project_prefix, depth)).await
}

#[tauri::command]
async fn project_git_commit_position(
    state: State<'_, AppState>,
    project_prefix: String,
    commit: String,
) -> Result<Option<usize>, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_browser::commit_position(&store, &project_prefix, &commit)).await
}

#[tauri::command]
async fn project_git_commit_patch(
    state: State<'_, AppState>,
    project_prefix: String,
    commit: String,
) -> Result<CommitPatch, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_browser::commit_patch(&store, &project_prefix, &commit)).await
}

#[tauri::command]
async fn project_git_compare_patch(
    state: State<'_, AppState>,
    project_prefix: String,
    from: String,
    to: String,
) -> Result<CommitPatch, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_browser::compare_patch(&store, &project_prefix, &from, &to)).await
}

#[tauri::command]
async fn project_git_fetch(state: State<'_, AppState>, project_prefix: String) -> Result<FetchReport, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_fetch::fetch_all(&store, &project_prefix)).await
}

#[tauri::command]
async fn project_git_pull(
    state: State<'_, AppState>,
    project_prefix: String,
    target: PullTarget,
) -> Result<PullOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_pull::pull(&store, &project_prefix, &target)).await
}

#[tauri::command]
async fn project_git_merge(
    state: State<'_, AppState>,
    project_prefix: String,
    request: MergeIntoCurrent,
) -> Result<MergeOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_merge::merge_into_current(&store, &project_prefix, &request)).await
}

#[tauri::command]
async fn project_git_rebase(
    state: State<'_, AppState>,
    project_prefix: String,
    request: MergeIntoCurrent,
) -> Result<RebaseOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || repository_rebase::rebase_current(&store, &project_prefix, &request)).await
}

#[tauri::command]
async fn project_git_push(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    local: String,
    remote: String,
    branch: String,
    lease: Option<String>,
) -> Result<PushOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || {
        remote_exchange::push(
            &store,
            &project_prefix,
            &worktree,
            &local,
            &remote,
            &branch,
            lease.as_deref(),
        )
    })
    .await
}

#[tauri::command]
async fn project_git_publish(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    local: String,
    remote: String,
    name: String,
) -> Result<PublishOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || remote_exchange::publish(&store, &project_prefix, &worktree, &local, &remote, &name)).await
}

#[tauri::command]
async fn project_git_delete_remote_branch(
    state: State<'_, AppState>,
    project_prefix: String,
    remote: String,
    branch: String,
    tip: String,
) -> Result<DeleteRemoteOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || remote_exchange::delete_remote_branch(&store, &project_prefix, &remote, &branch, &tip)).await
}

#[tauri::command]
async fn project_git_local_changes(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || local_changes::read(&store, &project_prefix, &worktree)).await
}

#[tauri::command]
async fn project_git_stage(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    paths: Vec<String>,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || local_changes::stage(&store, &project_prefix, &worktree, &paths)).await
}

/// Reveals a Local changes file in Finder, or opens it in its default application.
#[tauri::command]
async fn project_git_open_file(
    app: AppHandle,
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    path: String,
    reveal: bool,
) -> Result<(), BrowseError> {
    let store = state.store.clone();
    run_git(move || {
        let file = local_changes::file_path(&store, &project_prefix, &worktree, &path)?;
        let opened = if reveal {
            app.opener().reveal_item_in_dir(&file)
        } else {
            app.opener().open_path(file.to_string_lossy(), None::<&str>)
        };
        opened.map_err(|error| BrowseError::Unavailable(format!("{path} could not be opened: {error}")))
    })
    .await
}

#[tauri::command]
async fn project_git_discard(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    paths: Vec<String>,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || local_changes::discard(&store, &project_prefix, &worktree, &paths)).await
}

#[tauri::command]
async fn project_git_unstage(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    paths: Vec<String>,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || local_changes::unstage(&store, &project_prefix, &worktree, &paths)).await
}

#[tauri::command]
async fn project_git_commit(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    shown_branch: Option<String>,
    shown_commit: Option<String>,
    message: String,
) -> Result<CommittedChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || {
        local_changes::commit(
            &store,
            &project_prefix,
            &worktree,
            shown_branch.as_deref(),
            shown_commit.as_deref(),
            &message,
        )
    })
    .await
}

#[tauri::command]
async fn project_git_amend(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    shown_branch: Option<String>,
    shown_commit: Option<String>,
    message: String,
) -> Result<CommittedChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || {
        local_changes::amend(
            &store,
            &project_prefix,
            &worktree,
            shown_branch.as_deref(),
            shown_commit.as_deref(),
            &message,
        )
    })
    .await
}

#[tauri::command]
async fn project_git_stash(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    paths: Vec<String>,
    message: String,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || stashes::push(&store, &project_prefix, &worktree, &paths, &message)).await
}

#[tauri::command]
async fn project_git_stash_patch(
    state: State<'_, AppState>,
    project_prefix: String,
    stash: String,
) -> Result<CommitPatch, BrowseError> {
    let store = state.store.clone();
    run_git(move || stashes::patch(&store, &project_prefix, &stash)).await
}

#[tauri::command]
async fn project_git_drop_stash(
    state: State<'_, AppState>,
    project_prefix: String,
    stash: String,
) -> Result<(), BrowseError> {
    let store = state.store.clone();
    run_git(move || stashes::drop(&store, &project_prefix, &stash)).await
}

#[tauri::command]
async fn project_git_apply_stash(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    stash: String,
    pop: bool,
) -> Result<LocalChanges, BrowseError> {
    let store = state.store.clone();
    run_git(move || stashes::apply(&store, &project_prefix, &worktree, &stash, pop)).await
}

#[tauri::command]
async fn project_git_create_branch(
    state: State<'_, AppState>,
    project_prefix: String,
    request: CreateBranch,
) -> Result<BranchOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || operator_branches::create_branch(&store, &project_prefix, request)).await
}

#[tauri::command]
async fn project_git_switch_branch(
    state: State<'_, AppState>,
    project_prefix: String,
    request: SwitchBranch,
) -> Result<BranchOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || operator_branches::switch_branch(&store, &project_prefix, request)).await
}

#[tauri::command]
async fn project_git_detach_head(
    state: State<'_, AppState>,
    project_prefix: String,
    request: DetachHead,
) -> Result<BranchOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || operator_branches::detach_head(&store, &project_prefix, request)).await
}

#[tauri::command]
async fn project_git_check_out_remote(
    state: State<'_, AppState>,
    project_prefix: String,
    request: RemoteCheckout,
) -> Result<RemoteCheckoutOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || remote_checkout::check_out_remote(&store, &project_prefix, request)).await
}

#[tauri::command]
async fn project_git_rename_branch(
    state: State<'_, AppState>,
    project_prefix: String,
    name: String,
    new_name: String,
) -> Result<BranchChange, BrowseError> {
    let store = state.store.clone();
    run_git(move || branch_operations::rename_branch(&store, &project_prefix, &name, &new_name)).await
}

#[tauri::command]
async fn project_git_delete_branch(
    state: State<'_, AppState>,
    project_prefix: String,
    name: String,
    tip: String,
) -> Result<BranchChange, BrowseError> {
    let store = state.store.clone();
    run_git(move || branch_operations::delete_branch(&store, &project_prefix, &name, &tip)).await
}

#[tauri::command]
async fn project_git_create_tag(
    state: State<'_, AppState>,
    project_prefix: String,
    name: String,
    commit: String,
    message: Option<String>,
) -> Result<Tag, BrowseError> {
    let store = state.store.clone();
    run_git(move || tag_operations::create_tag(&store, &project_prefix, &name, &commit, message.as_deref())).await
}

#[tauri::command]
async fn project_git_delete_tag(
    state: State<'_, AppState>,
    project_prefix: String,
    name: String,
) -> Result<Tag, BrowseError> {
    let store = state.store.clone();
    run_git(move || tag_operations::delete_tag(&store, &project_prefix, &name)).await
}

#[tauri::command]
async fn project_git_push_tag(
    state: State<'_, AppState>,
    project_prefix: String,
    remote: String,
    name: String,
) -> Result<PushTagOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || remote_exchange::push_tag(&store, &project_prefix, &remote, &name)).await
}

#[tauri::command]
async fn project_git_reset_current(
    state: State<'_, AppState>,
    project_prefix: String,
    worktree: String,
    shown_branch: Option<String>,
    shown_commit: Option<String>,
    commit: String,
    mode: ResetMode,
) -> Result<ResetOutcome, BrowseError> {
    let store = state.store.clone();
    run_git(move || {
        branch_operations::reset_current(
            &store,
            &project_prefix,
            &worktree,
            shown_branch.as_deref(),
            shown_commit.as_deref(),
            &commit,
            mode,
        )
    })
    .await
}

#[tauri::command]
async fn discover_work_group_parents(
    state: State<'_, AppState>,
    project_prefix: String,
) -> Result<Vec<forge_core::TicketListItem>, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.discover_parents(&project_prefix)).await
}

#[tauri::command]
async fn prepare_work_group_scope(
    state: State<'_, AppState>,
    parent_ref: String,
    repository: String,
) -> Result<(orchestration::ScopePreview, String), CoreError> {
    let runtime = state.orchestration.clone();
    let id = runtime.begin_confirmation();
    run_blocking(move || runtime.open_confirmation(id, parent_ref, repository)).await
}

#[tauri::command]
fn release_work_group_confirmation(state: State<'_, AppState>, confirmation: String) {
    state.orchestration.release_confirmation(&confirmation);
}

#[tauri::command]
async fn prepare_work_group_launch(
    state: State<'_, AppState>,
    request: orchestration::PrepareScope,
    workflow_id: String,
    confirmation: String,
) -> Result<orchestration::PreparedLaunch, CoreError> {
    let runtime = state.orchestration.clone();
    let parent = state.workspace_parent.clone();
    run_blocking(move || runtime.prepare_confirmation(request, workflow_id, parent.display().to_string(), confirmation))
        .await
}

#[tauri::command]
async fn work_group_queue(
    state: State<'_, AppState>,
    project_prefix: String,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.work_group_queue(&project_prefix)).await
}
#[tauri::command]
async fn set_work_group_limit(
    state: State<'_, AppState>,
    project_prefix: String,
    limit: u32,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.set_work_group_limit(&project_prefix, limit)).await
}
#[tauri::command]
async fn set_answer_window(
    state: State<'_, AppState>,
    project_prefix: String,
    minutes: u32,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.set_answer_window(&project_prefix, minutes)).await
}
#[tauri::command]
async fn set_work_group_queue_held(
    state: State<'_, AppState>,
    project_prefix: String,
    held: bool,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.set_work_group_queue_held(&project_prefix, held)).await
}
#[tauri::command]
async fn queue_work_group(
    state: State<'_, AppState>,
    request: orchestration::StartGroup,
) -> Result<Option<orchestration::GroupSnapshot>, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.queue_work_group(request)).await
}
#[tauri::command]
async fn edit_queued_work_group(
    state: State<'_, AppState>,
    request: orchestration::StartGroup,
) -> Result<(), CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.edit_queued_work_group(request)).await
}
#[tauri::command]
async fn move_queued_work_group(
    state: State<'_, AppState>,
    project_prefix: String,
    ticket_ref: String,
    before: Option<String>,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.move_queued_work_group(&project_prefix, &ticket_ref, before.as_deref())).await
}
#[tauri::command]
async fn remove_queued_work_group(
    state: State<'_, AppState>,
    project_prefix: String,
    ticket_ref: String,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.remove_queued_work_group(&project_prefix, &ticket_ref)).await
}
#[tauri::command]
async fn retry_queued_work_group(
    state: State<'_, AppState>,
    project_prefix: String,
    ticket_ref: String,
) -> Result<orchestration::QueueSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.retry_queued_work_group(&project_prefix, &ticket_ref)).await
}
#[tauri::command]
fn work_group_queue_attention(state: State<'_, AppState>) -> std::collections::BTreeMap<String, u32> {
    state.orchestration.queue_attention()
}
#[tauri::command]
fn reconcile_work_group_start(
    state: State<'_, AppState>,
    request: orchestration::StartGroup,
) -> Option<orchestration::GroupSnapshot> {
    state.orchestration.reconcile_start(&request.preparation_id)
}
#[tauri::command]
fn current_work_groups(state: State<'_, AppState>) -> Vec<orchestration::GroupSnapshot> {
    state.orchestration.current_groups()
}
#[tauri::command]
fn retained_work_group_results(state: State<'_, AppState>) -> Vec<orchestration::GroupSnapshot> {
    state.orchestration.retained_results()
}
#[tauri::command]
fn unreadable_work_groups(state: State<'_, AppState>) -> Vec<orchestration::UnreadableGroup> {
    state.orchestration.unreadable_groups()
}
#[tauri::command]
fn inspect_work_group_assignment(
    state: State<'_, AppState>,
    request: orchestration::InspectAssignment,
) -> Result<orchestration::AssignmentPage, CoreError> {
    state.orchestration.inspect_assignment(request)
}
#[tauri::command]
async fn work_group_assignment_changes(
    state: State<'_, AppState>,
    request: orchestration::AssignmentTarget,
) -> Result<orchestration::AssignmentChanges, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.assignment_changes(request)).await
}
#[tauri::command]
async fn send_work_group_message(
    state: State<'_, AppState>,
    request: orchestration::SendMessage,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    // Reads the worktree's HEAD for the operator's commits: off the UI thread.
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.send_message(request)).await
}
#[tauri::command]
async fn authorize_work_group_attempt(
    state: State<'_, AppState>,
    request: orchestration::AuthorizeAttempt,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    // Reads the worktree's HEAD for the operator's commits: off the UI thread.
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.authorize_attempt(request)).await
}
#[tauri::command]
async fn choose_work_group_outcome(
    state: State<'_, AppState>,
    request: orchestration::ChooseOutcome,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    // Forge observes the worktree now and routes from that head: off the UI thread.
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.choose_outcome(request)).await
}
#[tauri::command]
async fn inspect_retained_work(
    state: State<'_, AppState>,
    request: orchestration::GroupTarget,
) -> Result<orchestration::RetainedWorkPlan, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.inspect_retained_work(request)).await
}
#[tauri::command]
async fn continue_retained_work(
    state: State<'_, AppState>,
    request: orchestration::ContinueRetainedWork,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.continue_retained_work(request.target, request.expected)).await
}
#[tauri::command]
async fn dismiss_work_group_result(
    state: State<'_, AppState>,
    request: orchestration::GroupTarget,
) -> Result<(), CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.dismiss_result(request)).await
}
#[tauri::command]
fn stop_work_group(
    state: State<'_, AppState>,
    request: orchestration::GroupTarget,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    state.orchestration.stop_group(request)
}
#[tauri::command]
fn pause_work_group(
    state: State<'_, AppState>,
    request: orchestration::GroupTarget,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    state.orchestration.pause_group(request)
}
#[tauri::command]
async fn resume_work_group(
    state: State<'_, AppState>,
    request: orchestration::GroupTarget,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.resume_group(request)).await
}
#[tauri::command]
fn pause_work_group_assignment(
    state: State<'_, AppState>,
    request: orchestration::PauseAssignment,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    state.orchestration.pause_assignment(request)
}
#[tauri::command]
fn resume_work_group_assignment(
    state: State<'_, AppState>,
    request: orchestration::SendMessage,
) -> Result<orchestration::GroupSnapshot, CoreError> {
    state.orchestration.resume_assignment(request)
}

#[tauri::command]
async fn native_runtime_settings(
    state: State<'_, AppState>,
) -> Result<orchestration::NativeRuntimeSettings, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.native_runtime_settings()).await
}

#[tauri::command]
async fn select_native_runtime(
    app: AppHandle,
    state: State<'_, AppState>,
    selected: Option<orchestration::NativeInstallation>,
) -> Result<(), CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.select_native_runtime(selected)).await?;
    emit_committed(&app, true);
    Ok(())
}

#[tauri::command]
async fn claude_code_settings(state: State<'_, AppState>) -> Result<orchestration::ClaudeCodeSettings, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.claude_code_settings()).await
}

#[tauri::command]
async fn select_claude_code(
    app: AppHandle,
    state: State<'_, AppState>,
    selected: Option<String>,
) -> Result<(), CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.select_claude_code(selected)).await?;
    emit_committed(&app, true);
    Ok(())
}

#[tauri::command]
async fn claude_code_preflight(state: State<'_, AppState>) -> Result<orchestration::ClaudeCodePreflight, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.claude_code_preflight()).await
}

#[tauri::command]
async fn claude_code_models(state: State<'_, AppState>) -> Result<Vec<orchestration::ClaudeCodeModel>, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.claude_code_models()).await
}

#[tauri::command]
async fn execution_choices(
    state: State<'_, AppState>,
    model: Option<String>,
) -> Result<orchestration::ExecutionChoices, CoreError> {
    let runtime = state.orchestration.clone();
    run_blocking(move || runtime.execution_choices(model)).await
}

#[tauri::command]
async fn project_workflows(
    state: State<'_, AppState>,
    project_prefix: String,
) -> Result<Vec<ProjectWorkflow>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.workflows(&project_prefix)).await
}

#[tauri::command]
async fn workflow_starting_points(state: State<'_, AppState>) -> Result<Vec<WorkflowStartingPoints>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.workflow_starting_points()).await
}

#[tauri::command]
async fn create_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateWorkflow,
) -> Result<WorkflowMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.create_workflow(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn rename_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RenameWorkflow,
) -> Result<WorkflowMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.rename_workflow(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn make_default_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    request: MakeDefaultWorkflow,
) -> Result<WorkflowMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.make_default_workflow(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn delete_workflow(
    app: AppHandle,
    state: State<'_, AppState>,
    request: DeleteWorkflow,
) -> Result<WorkflowMutation, CoreError> {
    let runtime = state.orchestration.clone();
    let result = run_blocking(move || runtime.delete_workflow(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn update_project_execution_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateProjectExecutionSettings,
) -> Result<ProjectExecutionMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.update_project_execution_settings(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn list_comments(state: State<'_, AppState>, request: ListComments) -> Result<CommentPage, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.list_comments(request)).await
}
#[tauri::command]
async fn add_comment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AddComment,
) -> Result<CommentMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.add_comment(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}
#[tauri::command]
async fn update_comment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateComment,
) -> Result<CommentMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.update_comment(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}
#[tauri::command]
async fn delete_comment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: DeleteComment,
) -> Result<CommentMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.delete_comment(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn list_projects(state: State<'_, AppState>, include_archived: bool) -> Result<Vec<Project>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.list_projects(include_archived)).await
}

#[tauri::command]
async fn project_ticket_counts(state: State<'_, AppState>) -> Result<Vec<ProjectTicketCount>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.project_ticket_counts()).await
}

#[tauri::command]
async fn create_project(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateProject,
) -> Result<ProjectMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.create_project(request)).await?;
    emit_committed(&app, result.changed);
    Ok(result)
}

#[tauri::command]
async fn rename_project(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RenameProject,
) -> Result<ProjectMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.rename_project(request)).await?;
    emit_committed(&app, result.changed);
    Ok(result)
}

#[tauri::command]
async fn pick_project_repository(window: tauri::WebviewWindow, directory: String) -> Result<Option<String>, String> {
    let directory = std::path::PathBuf::from(directory);
    let initial = directory.is_dir().then_some(directory);
    let (send, mut receive) = tauri::async_runtime::channel(1);
    window
        .clone()
        .run_on_main_thread(move || {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Select local Git repository")
                .set_parent(&window);
            if let Some(directory) = initial {
                dialog = dialog.set_directory(directory);
            }
            let _ = send.try_send(dialog.pick_folder());
        })
        .map_err(|error| error.to_string())?;
    let selection = receive.recv().await.ok_or("Directory picker did not open.")?;
    selection
        .await
        .map(|file| {
            file.path()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| "Repository path is not valid UTF-8.".to_string())
        })
        .transpose()
}

#[tauri::command]
async fn set_project_repository(
    app: AppHandle,
    state: State<'_, AppState>,
    request: forge_core::SetProjectRepository,
) -> Result<ProjectMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.set_project_repository(request)).await?;
    emit_committed(&app, result.changed);
    Ok(result)
}

fn archive_project_in_store(store: &ForgeStore, request: ArchiveProject) -> Result<ProjectMutation, CoreError> {
    store.archive_project(request)
}

fn restore_project_in_store(store: &ForgeStore, request: RestoreProject) -> Result<ProjectMutation, CoreError> {
    store.restore_project(request)
}

#[tauri::command]
async fn archive_project(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ArchiveProject,
) -> Result<ProjectMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || archive_project_in_store(&store, request)).await?;
    emit_committed(&app, result.changed);
    Ok(result)
}

#[tauri::command]
async fn restore_project(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RestoreProject,
) -> Result<ProjectMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || restore_project_in_store(&store, request)).await?;
    emit_committed(&app, result.changed);
    Ok(result)
}

#[tauri::command]
async fn list_labels(state: State<'_, AppState>, project_prefix: String) -> Result<Vec<Label>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.list_labels(&project_prefix)).await
}

#[tauri::command]
async fn label_settings(state: State<'_, AppState>, project_prefix: String) -> Result<LabelSettings, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.label_settings(&project_prefix)).await
}

#[tauri::command]
async fn set_label_requirement(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SetLabelRequirement,
) -> Result<(), CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.set_label_requirement(request)).await?;
    emit_committed(&app, true);
    Ok(())
}

#[tauri::command]
async fn create_label(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateLabel,
) -> Result<LabelMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.create_label(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn rename_label(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RenameLabel,
) -> Result<LabelMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.rename_label(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn preview_delete_label(
    state: State<'_, AppState>,
    project_prefix: String,
    id: String,
    expected_revision: String,
) -> Result<LabelDeletionPreview, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.preview_delete_label(&project_prefix, &id, &expected_revision)).await
}

#[tauri::command]
async fn delete_label(
    app: AppHandle,
    state: State<'_, AppState>,
    request: DeleteLabel,
) -> Result<LabelDeletionResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.delete_label(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn list_tickets(state: State<'_, AppState>, request: FindTickets) -> Result<TicketPage, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.find_tickets(request)).await
}

#[tauri::command]
async fn count_tickets_by_stage(
    state: State<'_, AppState>,
    request: forge_core::CountTicketsByStage,
) -> Result<forge_core::StageTotals, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.count_tickets_by_stage(request)).await
}

#[tauri::command]
async fn ticket_ancestors(
    state: State<'_, AppState>,
    request: TicketAncestors,
) -> Result<Vec<forge_core::TicketListItem>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.ticket_ancestors(request)).await
}

#[tauri::command]
async fn ticket_summary(state: State<'_, AppState>, project_prefix: String) -> Result<TicketSummary, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.ticket_summary(&project_prefix)).await
}

#[tauri::command]
async fn ticket_blocker_counts(
    state: State<'_, AppState>,
    project_prefix: String,
) -> Result<std::collections::HashMap<String, u32>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.ticket_blocker_counts(&project_prefix)).await
}

#[tauri::command]
async fn get_ticket(
    state: State<'_, AppState>,
    reference: String,
    include_trash: bool,
) -> Result<TicketDetails, CoreError> {
    let store = state.store.clone();
    run_blocking(move || {
        if include_trash {
            store.get_ticket_including_trash(&reference)
        } else {
            store.get_ticket(&reference)
        }
    })
    .await
}

#[tauri::command]
async fn preview_trash_ticket(
    state: State<'_, AppState>,
    reference: String,
    expected_revision: String,
) -> Result<TrashPreview, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.preview_trash_ticket(&reference, &expected_revision)).await
}

#[tauri::command]
async fn trash_ticket(
    app: AppHandle,
    state: State<'_, AppState>,
    request: TrashTicket,
) -> Result<TrashResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.trash_ticket(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn restore_tickets(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RestoreTickets,
) -> Result<RestoreResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.restore_tickets(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn bulk_change_tickets(
    app: AppHandle,
    state: State<'_, AppState>,
    request: BulkChangeTickets,
) -> Result<BulkChangeResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.bulk_change_tickets(request)).await?;
    emit_committed(&app, !result.changed_refs.is_empty() && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn preview_trash_tickets(
    state: State<'_, AppState>,
    tickets: Vec<BulkChangeTicket>,
) -> Result<BulkTrashPreview, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.preview_trash_tickets(tickets)).await
}

#[tauri::command]
async fn trash_tickets(
    app: AppHandle,
    state: State<'_, AppState>,
    request: TrashTickets,
) -> Result<BulkTrashResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.trash_tickets(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

fn safe_external_url(value: &str) -> Result<tauri::Url, String> {
    let url = tauri::Url::parse(value).map_err(|_| "That link is not a valid URL.".to_owned())?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        _ => Err("Only HTTP and HTTPS links can be opened.".to_owned()),
    }
}

#[tauri::command]
fn release_identity() -> forge_core::ReleaseIdentity {
    forge_core::release_identity()
}

#[tauri::command]
async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    app.opener()
        .open_url(safe_external_url(&url)?, None::<&str>)
        .map_err(|_| "The link could not be opened in the system browser.".to_owned())
}

#[tauri::command]
async fn create_ticket(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateTicket,
) -> Result<TicketCreateResult, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.create_ticket(request)).await?;
    emit_committed(&app, !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn update_ticket(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateTicket,
) -> Result<TicketMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.update_ticket(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
async fn add_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChangeDependency,
) -> Result<DependencyMutation, CoreError> {
    change_dependency(app, state, request, ForgeStore::add_dependency).await
}

#[tauri::command]
async fn remove_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChangeDependency,
) -> Result<DependencyMutation, CoreError> {
    change_dependency(app, state, request, ForgeStore::remove_dependency).await
}

async fn change_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChangeDependency,
    operation: fn(&ForgeStore, ChangeDependency) -> Result<DependencyMutation, CoreError>,
) -> Result<DependencyMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || operation(&store, request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

fn committed_refresh(changed: bool) -> Option<RefreshEvent> {
    changed.then(RefreshEvent::invalidated)
}

fn emit_committed(app: &AppHandle, changed: bool) {
    if let Some(event) = committed_refresh(changed) {
        let _ = app.emit(REFRESH_EVENT, event);
        app.state::<AppState>().orchestration.advance_queues();
    }
}

fn watch_external_commits(app: AppHandle, store: ForgeStore) {
    thread::spawn(move || {
        let mut monitor = DataVersionMonitor::new(store);
        loop {
            match monitor.poll() {
                Ok(ChangeState::FreshConnection | ChangeState::Changed) => {
                    let _ = app.emit(REFRESH_EVENT, RefreshEvent::invalidated());
                    app.state::<AppState>().orchestration.advance_queues();
                }
                Ok(ChangeState::Unchanged) => {}
                Err(error) => {
                    let _ = app.emit(REFRESH_EVENT, RefreshEvent::failed(&error));
                }
            }
            thread::sleep(REFRESH_INTERVAL);
        }
    });
}

#[expect(clippy::too_many_lines)]
pub fn run() {
    let data_path = default_data_path().unwrap_or_else(|error| {
        eprintln!("Forge could not resolve its data path: {error}");
        std::process::exit(1);
    });
    let parent = data_path.parent().unwrap_or_else(|| {
        eprintln!("Forge could not identify its data directory.");
        std::process::exit(1);
    });
    std::fs::create_dir_all(parent).unwrap_or_else(|error| {
        eprintln!("Forge could not prepare its data directory: {error}");
        std::process::exit(1);
    });
    let data_path = canonical_data_path(&data_path).unwrap_or_else(|error| {
        eprintln!("Forge could not identify its data path: {error}");
        std::process::exit(1);
    });
    let instance = match claim(&data_path).unwrap_or_else(|error| {
        eprintln!("Forge could not establish its local instance channel: {error}");
        std::process::exit(1);
    }) {
        InstanceClaim::Primary(instance) => instance,
        InstanceClaim::Secondary => return,
    };
    let store = ForgeStore::initialize(&data_path).unwrap_or_else(|error| {
        eprintln!("Forge could not open its data: {error}");
        std::process::exit(1);
    });
    store.hold_queues_on_opening().unwrap_or_else(|error| {
        eprintln!("Forge could not hold its work group queues: {error}");
        std::process::exit(1);
    });

    let data_dir = data_path.parent().expect("resolved data parent");
    let attachments_dir = attachments::prepare_attachments_dir(data_dir).unwrap_or_else(|error| {
        eprintln!("Forge could not prepare its attachments directory: {error}");
        std::process::exit(1);
    });
    let workspace_parent = orchestration::workspace_parent(data_dir);
    std::fs::create_dir_all(&workspace_parent).unwrap_or_else(|error| {
        eprintln!("Forge could not create its managed workspace parent: {error}");
        std::process::exit(1);
    });
    let refresh_store = store.clone();
    let desktop_path = orchestration::login_shell_path();
    orchestration::use_desktop_path(desktop_path.clone());
    let mut context = tauri::generate_context!();
    for window in &mut context.config_mut().app.windows {
        window.title = forge_core::BUILD_KIND.app_name().into();
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            workspace_parent,
            orchestration: std::sync::Arc::new(orchestration::Orchestration::with_native_settings(
                store.clone(),
                data_path.with_file_name("native-runtime.json"),
                desktop_path,
            )),
            store,
        })
        .manage(LifecycleState::default())
        .setup(move |app| {
            attachments::scope_asset_protocol(&app.asset_protocol_scope(), &attachments_dir)?;
            #[cfg(target_os = "macos")]
            lifecycle::install_native_quit_handler(app.handle()).map_err(std::io::Error::other)?;
            instance.listen(app.handle().clone());
            app.manage(instance);
            watch_external_commits(app.handle().clone(), refresh_store.clone());
            let hints = app.state::<AppState>().orchestration.subscribe();
            let handle = app.handle().clone();
            thread::spawn(move || {
                while hints.recv().is_ok() {
                    let _ = handle.emit("forge://work-group", ());
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            release_identity,
            project_workflows,
            workflow_starting_points,
            create_workflow,
            rename_workflow,
            make_default_workflow,
            delete_workflow,
            update_project_execution_settings,
            execution_choices,
            native_runtime_settings,
            select_native_runtime,
            claude_code_settings,
            select_claude_code,
            claude_code_preflight,
            claude_code_models,
            discover_work_group_parents,
            prepare_work_group_scope,
            release_work_group_confirmation,
            prepare_work_group_launch,
            work_group_queue,
            set_work_group_limit,
            set_answer_window,
            set_work_group_queue_held,
            queue_work_group,
            edit_queued_work_group,
            move_queued_work_group,
            remove_queued_work_group,
            retry_queued_work_group,
            work_group_queue_attention,
            current_work_groups,
            reconcile_work_group_start,
            retained_work_group_results,
            unreadable_work_groups,
            inspect_work_group_assignment,
            work_group_assignment_changes,
            stop_work_group,
            pause_work_group,
            resume_work_group,
            dismiss_work_group_result,
            inspect_retained_work,
            continue_retained_work,
            pause_work_group_assignment,
            resume_work_group_assignment,
            authorize_work_group_attempt,
            choose_work_group_outcome,
            send_work_group_message,
            lifecycle::set_draft_state,
            lifecycle::acknowledge_quit_drafts,
            attachments::list_attachments,
            attachments::add_attachments,
            attachments::remove_attachment,
            attachments::pick_attachment_files,
            attachments::check_attachment_file,
            attachments::read_attachment_text,
            attachments::open_attachment,
            attachments::reveal_attachment,
            list_comments,
            add_comment,
            update_comment,
            delete_comment,
            list_projects,
            project_ticket_counts,
            create_project,
            rename_project,
            pick_project_repository,
            project_git_repository,
            project_git_commit_patch,
            project_git_commit_position,
            project_git_fetch,
            project_git_pull,
            project_git_merge,
            project_git_rebase,
            project_git_push,
            project_git_publish,
            project_git_delete_remote_branch,
            project_git_local_changes,
            project_git_stage,
            project_git_unstage,
            project_git_discard,
            project_git_open_file,
            project_git_commit,
            project_git_amend,
            project_git_stash,
            project_git_stash_patch,
            project_git_drop_stash,
            project_git_apply_stash,
            project_git_create_branch,
            project_git_switch_branch,
            project_git_detach_head,
            project_git_check_out_remote,
            project_git_rename_branch,
            project_git_delete_branch,
            project_git_create_tag,
            project_git_delete_tag,
            project_git_push_tag,
            project_git_reset_current,
            project_git_compare_patch,
            set_project_repository,
            archive_project,
            restore_project,
            list_labels,
            label_settings,
            set_label_requirement,
            create_label,
            rename_label,
            preview_delete_label,
            delete_label,
            list_tickets,
            count_tickets_by_stage,
            ticket_ancestors,
            ticket_blocker_counts,
            ticket_summary,
            get_ticket,
            preview_trash_ticket,
            trash_ticket,
            restore_tickets,
            bulk_change_tickets,
            preview_trash_tickets,
            trash_tickets,
            open_external_url,
            create_ticket,
            update_ticket,
            add_dependency,
            remove_dependency
        ])
        .build(context)
        .expect("Forge desktop runtime failed");
    app.run(handle_run_event);
}

#[cfg(test)]
mod tests {
    #[test]
    fn desktop_emits_immediate_refresh_only_for_committed_changes() {
        assert_eq!(super::REFRESH_INTERVAL, std::time::Duration::from_millis(250));
        assert_eq!(
            super::committed_refresh(true),
            Some(forge_core::RefreshEvent::invalidated())
        );
        assert_eq!(super::committed_refresh(false), None);
    }

    #[test]
    fn external_links_are_limited_to_http_and_https() {
        assert!(super::safe_external_url("https://example.com/notes").is_ok());
        assert!(super::safe_external_url("http://localhost:1420/help").is_ok());
        for unsafe_url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,unsafe",
            "mailto:person@example.com",
            "../relative",
        ] {
            assert!(super::safe_external_url(unsafe_url).is_err(), "{unsafe_url}");
        }
    }

    #[test]
    fn desktop_archive_adapter_uses_real_sqlite_and_restores_derived_readiness() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let directory = std::env::temp_dir().join(format!(
            "forge-desktop-archive-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let store = forge_core::ForgeStore::initialize(directory.join("forge.sqlite3")).unwrap();
        let project = store
            .create_project(forge_core::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap()
            .project;
        store
            .create_ticket(forge_core::CreateTicket {
                request_key: "ticket".into(),
                project_prefix: "AT".into(),
                title: "Ready ticket".into(),
                stage: Some(forge_core::Stage::Todo),
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap();

        let archived = super::archive_project_in_store(
            &store,
            forge_core::ArchiveProject {
                request_key: "archive".into(),
                prefix: "AT".into(),
                expected_revision: project.revision,
            },
        )
        .unwrap();
        assert!(archived.project.archived);
        assert!(!store.get_ticket("AT-1").unwrap().ticket.ready);

        let restored = super::restore_project_in_store(
            &store,
            forge_core::RestoreProject {
                request_key: "restore".into(),
                prefix: "AT".into(),
                expected_revision: archived.project.revision,
            },
        )
        .unwrap();
        assert!(!restored.project.archived);
        assert!(store.get_ticket("AT-1").unwrap().ticket.ready);
        drop(store);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn desktop_links_a_fixed_sqlite_engine() {
        let version: Vec<u32> = forge_core::linked_sqlite_version()
            .split('.')
            .map(|part| part.parse().unwrap())
            .collect();
        assert!(version >= vec![3, 51, 3]);
    }
}
