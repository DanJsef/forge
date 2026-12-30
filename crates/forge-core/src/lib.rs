use std::path::PathBuf;

mod attachment;
mod comment;
mod cursor;
mod error;
pub use attachment::{
    AddAttachment, Attachment, AttachmentMutation, GetAttachment, ListAttachments, MAX_ATTACHMENT_BYTES,
    RemoveAttachment,
};
pub use comment::{
    AddComment, Comment, CommentInput, CommentMutation, CommentPage, DeleteComment, ListComments, UpdateComment,
};
mod agent_runtime;
mod label;
mod mutation;
mod paths;
mod project;
mod refresh;
mod release;
pub use agent_runtime::{AgentRuntime, AgentSelection};
mod project_execution;
pub use project_execution::{
    CreateWorkflow, DeleteWorkflow, MakeDefaultWorkflow, ProjectExecutionMutation, ProjectExecutionSettings,
    ProjectWorkflow, RenameWorkflow, UpdateProjectExecutionSettings, WorkflowMutation, WorkflowName,
    WorkflowStartingPoints,
};
mod workflow;
pub use workflow::{
    COMMAND_SUCCEEDED, MergerSettings, NEEDS_ATTENTION, StepOutcome, StepRole, StepSession, StepTarget, Workflow,
    WorkflowPart, WorkflowStep,
};
mod storage;
mod work_group_queue;
pub use work_group_queue::{QueueHolder, QueueWorkGroup, QueuedWorkGroup, WorkGroupQueue};
mod ticket;

pub use error::{CoreError, ErrorCode, Result};
pub use label::{
    CreateLabel, DeleteLabel, Label, LabelDeletionPreview, LabelDeletionResult, LabelDeletionScope, LabelInput,
    LabelMutation, LabelRequirement, LabelSettings, LabelUsage, RenameLabel, SetLabelRequirement, TicketAction,
    TicketLabel,
};
pub use paths::{default_data_path, open_default_store};
pub use project::{
    ArchiveProject, CreateProject, Project, ProjectMutation, ProjectTicketCount, RenameProject, RestoreProject,
    SetProjectRepository, decode_git_path,
};
pub use refresh::{ChangeState, DataVersionMonitor, RefreshEvent, RefreshStatus};
pub use release::{BUILD_ID, BUILD_KIND, BuildKind, RELEASE_VERSION, ReleaseIdentity, release_identity};
pub use storage::{CONTENTION_BUDGET_MS, linked_sqlite_version, storage_compatibility_version};
pub use ticket::{
    BULK_CHANGE_LIMIT, BulkChange, BulkChangeResult, BulkChangeTicket, BulkChangeTickets, BulkTrashPreview,
    BulkTrashResult, ChangeDependency, CountTicketsByStage, CreateTicket, CreateTicketInput, DependencyLink,
    DependencyMutation, FindTickets, ListTickets, RestoreResult, RestoreTicket, RestoreTickets, RestoreTicketsInput,
    SortDirection, Stage, StageTotals, TicketAncestors, TicketCreateResult, TicketDetails, TicketListItem,
    TicketMutation, TicketPage, TicketSort, TicketSummary, TrashPreview, TrashResult, TrashScope, TrashTicket,
    TrashTickets, UpdateTicket, UpdateTicketInput, WorkGroupDiscoveryTicket,
};

pub const CLI_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct ForgeStore {
    path: PathBuf,
}

impl ForgeStore {
    pub fn data_dir(&self) -> Option<&std::path::Path> {
        self.path.parent().filter(|parent| !parent.as_os_str().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::ForgeStore;
    use std::path::Path;

    #[test]
    fn store_data_dir_returns_parent_directory() {
        let store = ForgeStore {
            path: Path::new("/tmp/forge-data/forge.sqlite3").to_path_buf(),
        };
        assert_eq!(store.data_dir(), Some(Path::new("/tmp/forge-data")));

        let bare = ForgeStore {
            path: Path::new("forge.sqlite3").to_path_buf(),
        };
        assert_eq!(bare.data_dir(), None);
    }
}
