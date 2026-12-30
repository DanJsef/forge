use std::{fs, io, process::ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use forge_core::{
    AddAttachment, AddComment, ArchiveProject, CLI_SCHEMA_VERSION, ChangeDependency, CommentInput, CoreError,
    CreateLabel, CreateTicket, CreateTicketInput, DeleteComment, DeleteLabel, ErrorCode, FindTickets, ForgeStore,
    GetAttachment, LabelInput, ListAttachments, ListComments, RemoveAttachment, RenameLabel, RestoreProject,
    RestoreTickets, RestoreTicketsInput, SortDirection, Stage, TicketSort, TrashTicket, UpdateComment, UpdateTicket,
    UpdateTicketInput, open_default_store,
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Parser)]
#[command(name = "forge", version, about = "Headless access to Forge work")]
struct Cli {
    #[arg(long, global = true, default_value_t = CLI_SCHEMA_VERSION)]
    schema_version: u32,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    Ticket {
        #[command(subcommand)]
        command: TicketCommand,
    },
    /// Compatibility alias for ticket (legacy response keys).
    Task {
        #[command(subcommand)]
        command: TicketCommand,
    },
    Label {
        #[command(subcommand)]
        command: LabelCommand,
    },
    Dependency {
        #[command(subcommand)]
        command: DependencyCommand,
    },
    /// Print the release and build identity without opening storage.
    Version,
    /// Print the offline machine-interface schema.
    Schema,
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// List projects.
    List {
        #[arg(long)]
        include_archived: bool,
    },
    /// Get one project by prefix.
    Get { prefix: String },
    /// Archive a project for read-only inspection.
    Archive(ProjectArchiveArgs),
    /// Restore an archived project.
    Restore(ProjectArchiveArgs),
}

#[derive(clap::Args)]
struct ProjectArchiveArgs {
    prefix: String,
    #[arg(long = "if-revision")]
    if_revision: String,
    #[arg(long)]
    request_key: String,
}

#[derive(clap::Args)]
struct ProjectCreateInputArgs {
    #[arg(long)]
    project: String,
    #[arg(long)]
    input: String,
    #[arg(long)]
    request_key: String,
}

#[derive(Subcommand)]
enum LabelCommand {
    /// List labels owned by a project.
    List {
        #[arg(long)]
        project: String,
    },
    /// Get one label by stable ID.
    Get {
        id: String,
        #[arg(long)]
        project: String,
    },
    /// Create a label from a JSON input file or stdin.
    Create(ProjectCreateInputArgs),
    /// Rename a label by stable ID and opaque revision guard.
    Update {
        id: String,
        #[arg(long)]
        project: String,
        #[arg(long)]
        input: String,
        #[arg(long = "if-revision")]
        if_revision: String,
        #[arg(long)]
        request_key: Option<String>,
    },
    /// Delete a label and all of its current assignments.
    Delete {
        id: String,
        #[arg(long)]
        project: String,
        #[arg(long = "if-revision")]
        if_revision: String,
        #[arg(long)]
        request_key: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum DependencyCommand {
    /// Add a directed blocker relationship.
    Add(DependencyArgs),
    /// Remove a directed blocker relationship.
    Remove(DependencyArgs),
}

#[derive(clap::Args)]
struct DependencyArgs {
    blocker: String,
    dependent: String,
    #[arg(long = "expect", required = true)]
    expected: Vec<String>,
    #[arg(long)]
    request_key: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliStage {
    Backlog,
    #[value(name = "to-do")]
    Todo,
    InProgress,
    Done,
    Canceled,
}

impl From<CliStage> for Stage {
    fn from(value: CliStage) -> Self {
        match value {
            CliStage::Backlog => Self::Backlog,
            CliStage::Todo => Self::Todo,
            CliStage::InProgress => Self::InProgress,
            CliStage::Done => Self::Done,
            CliStage::Canceled => Self::Canceled,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliTicketSort {
    #[value(name = "created_at")]
    CreatedAt,
    #[value(name = "updated_at")]
    UpdatedAt,
    Title,
    Stage,
}

impl From<CliTicketSort> for TicketSort {
    fn from(value: CliTicketSort) -> Self {
        match value {
            CliTicketSort::CreatedAt => Self::CreatedAt,
            CliTicketSort::UpdatedAt => Self::UpdatedAt,
            CliTicketSort::Title => Self::Title,
            CliTicketSort::Stage => Self::Stage,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliSortDirection {
    Asc,
    Desc,
}

impl From<CliSortDirection> for SortDirection {
    fn from(value: CliSortDirection) -> Self {
        match value {
            CliSortDirection::Asc => Self::Asc,
            CliSortDirection::Desc => Self::Desc,
        }
    }
}

#[derive(Subcommand)]
enum TicketCommand {
    /// Files copied and stored on existing tickets.
    Attachment {
        #[command(subcommand)]
        command: AttachmentCommand,
    },
    /// Independent Markdown notes on existing tickets.
    Comment {
        #[command(subcommand)]
        command: CommentCommand,
    },
    /// Create a ticket from a JSON input file or stdin.
    Create(ProjectCreateInputArgs),
    /// Update supplied ticket fields using an opaque revision guard.
    Update {
        reference: String,
        #[arg(long)]
        input: String,
        #[arg(long = "if-revision")]
        if_revision: String,
        #[arg(long)]
        request_key: Option<String>,
    },
    /// Get one ticket by its complete reference.
    Get {
        reference: String,
        #[arg(long)]
        include_trash: bool,
    },
    /// List active tickets or trash in a project.
    List {
        #[arg(long)]
        project: String,
        #[arg(long)]
        search: Option<String>,
        #[arg(long = "stage", value_enum)]
        stages: Vec<CliStage>,
        #[arg(long = "label")]
        label_ids: Vec<String>,
        #[arg(long, conflicts_with_all = ["descendants_of", "roots"])]
        parent: Option<String>,
        #[arg(long, conflicts_with_all = ["parent", "roots"])]
        descendants_of: Option<String>,
        #[arg(long, conflicts_with_all = ["parent", "descendants_of"])]
        roots: bool,
        #[arg(long)]
        ready: Option<bool>,
        #[arg(long)]
        blocked: Option<bool>,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u16>,
        #[arg(long)]
        trash: bool,
        #[arg(long, value_enum, default_value = "created_at")]
        sort: CliTicketSort,
        #[arg(long, value_enum, default_value = "desc")]
        direction: CliSortDirection,
    },
    /// Move a ticket and its current active subtree to trash.
    Trash {
        reference: String,
        #[arg(long = "if-revision")]
        if_revision: String,
        #[arg(long)]
        request_key: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Restore exactly the tickets selected in a JSON input file or stdin.
    Restore {
        #[arg(long)]
        input: String,
        #[arg(long)]
        request_key: Option<String>,
    },
}

#[derive(Subcommand)]
enum AttachmentCommand {
    /// Attach a copy of a file to a ticket.
    Add {
        reference: String,
        path: String,
        #[arg(long)]
        request_key: String,
    },
    /// List a ticket's attachments newest first.
    List {
        reference: String,
        #[arg(long)]
        include_trash: bool,
    },
    /// Get one attachment by ticket reference and name.
    Get {
        reference: String,
        name: String,
        #[arg(long)]
        include_trash: bool,
    },
    /// Permanently remove an attachment. Requires --confirm.
    Remove {
        reference: String,
        name: String,
        #[arg(long)]
        request_key: String,
        #[arg(long, required = true)]
        confirm: bool,
    },
}

#[derive(Subcommand)]
enum CommentCommand {
    /// Post an unattributed Markdown comment.
    Add {
        reference: String,
        #[arg(long)]
        input: String,
        #[arg(long)]
        request_key: String,
    },
    /// List newest first; default page size 10.
    List {
        reference: String,
        #[arg(long)]
        include_trash: bool,
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u16>,
    },
    /// Read an exact comment; optional scope must match its ticket.
    Get {
        id: String,
        #[arg(long)]
        ticket: Option<String>,
        #[arg(long)]
        include_trash: bool,
    },
    /// Edit a comment with its own revision, not the ticket revision.
    Update {
        id: String,
        #[arg(long)]
        ticket: Option<String>,
        #[arg(long)]
        input: String,
        #[arg(long)]
        if_revision: String,
        #[arg(long)]
        request_key: String,
    },
    /// Permanently remove a comment. Requires --confirm and a revision guard.
    Delete {
        id: String,
        #[arg(long)]
        ticket: Option<String>,
        #[arg(long)]
        if_revision: String,
        #[arg(long)]
        request_key: String,
        #[arg(long, required = true)]
        confirm: bool,
    },
}

#[derive(Serialize)]
struct Success<T: Serialize> {
    schema_version: u32,
    ok: bool,
    data: T,
    meta: Value,
}

#[derive(Serialize)]
struct Failure<'a> {
    schema_version: u32,
    ok: bool,
    error: &'a CoreError,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error)
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) =>
        {
            let _ = error.print();
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            let core_error = CoreError::from_cli(error.to_string());
            return report_failure(&core_error, false);
        }
    };

    if cli.schema_version != CLI_SCHEMA_VERSION {
        let error = CoreError::unsupported_schema(cli.schema_version);
        return report_failure(&error, false);
    }

    // Dependency commands predate the ticket family; preserve their established
    // machine response keys as well as the explicit task compatibility alias.
    let legacy = matches!(cli.command, Command::Task { .. } | Command::Dependency { .. });
    match run(cli.command) {
        Ok(mut data) => {
            if legacy {
                legacy_keys(&mut data);
            }
            println!(
                "{}",
                serde_json::to_string(&Success {
                    schema_version: CLI_SCHEMA_VERSION,
                    ok: true,
                    data,
                    meta: json!({})
                })
                .expect("success envelope serializes")
            );
            ExitCode::SUCCESS
        }
        Err(error) => report_failure(&error, legacy),
    }
}

fn run(command: Command) -> forge_core::Result<Value> {
    match command {
        Command::Version => serde_json::to_value(forge_core::release_identity()).map_err(CoreError::serialization),
        Command::Schema => Ok(machine_interface_schema()),
        Command::Project { command } => run_project(&open_default_store()?, command),
        Command::Ticket { command } | Command::Task { command } => run_ticket(&open_default_store()?, command),
        Command::Label { command } => run_label(&open_default_store()?, command),
        Command::Dependency { command } => {
            let store = open_default_store()?;
            let result = match command {
                DependencyCommand::Add(args) => store.add_dependency(dependency_request(args)?)?,
                DependencyCommand::Remove(args) => store.remove_dependency(dependency_request(args)?)?,
            };
            serde_json::to_value(result).map_err(CoreError::serialization)
        }
    }
}

fn run_project(store: &ForgeStore, command: ProjectCommand) -> forge_core::Result<Value> {
    match command {
        ProjectCommand::List { include_archived } => serde_json::to_value(store.list_projects(include_archived)?),
        ProjectCommand::Get { prefix } => serde_json::to_value(store.get_project(&prefix)?),
        ProjectCommand::Archive(args) => serde_json::to_value(store.archive_project(ArchiveProject {
            request_key: args.request_key,
            prefix: args.prefix,
            expected_revision: args.if_revision,
        })?),
        ProjectCommand::Restore(args) => serde_json::to_value(store.restore_project(RestoreProject {
            request_key: args.request_key,
            prefix: args.prefix,
            expected_revision: args.if_revision,
        })?),
    }
    .map_err(CoreError::serialization)
}

#[expect(clippy::too_many_lines)]
fn run_ticket(store: &ForgeStore, command: TicketCommand) -> forge_core::Result<Value> {
    match command {
        TicketCommand::Attachment { command } => return run_attachment(store, command),
        TicketCommand::Comment { command } => return run_comment(store, command),
        TicketCommand::Create(args) => {
            let input = read_json_input::<CreateTicketInput>(&args.input)?;
            serde_json::to_value(store.create_ticket(CreateTicket {
                request_key: args.request_key,
                project_prefix: args.project,
                title: input.title,
                stage: input.stage,
                description: input.description,
                parent_ref: input.parent_ref,
                label_ids: input.label_ids,
            })?)
        }
        TicketCommand::Update {
            reference,
            input,
            if_revision,
            request_key,
        } => {
            let input = read_json_input::<UpdateTicketInput>(&input)?;
            serde_json::to_value(store.update_ticket(UpdateTicket {
                request_key,
                reference,
                expected_revision: if_revision,
                input,
            })?)
        }
        TicketCommand::Get {
            reference,
            include_trash,
        } => {
            let ticket = if include_trash {
                store.get_ticket_including_trash(&reference)?
            } else {
                store.get_ticket(&reference)?
            };
            let attachments = store.list_attachments(ListAttachments {
                ticket_ref: ticket.ticket.reference.clone(),
                include_trash,
            })?;
            let mut value = serde_json::to_value(ticket).map_err(CoreError::serialization)?;
            value
                .as_object_mut()
                .expect("ticket details serialize as an object")
                .insert(
                    "attachments".into(),
                    serde_json::to_value(attachments).map_err(CoreError::serialization)?,
                );
            return Ok(value);
        }
        TicketCommand::List {
            project,
            search,
            stages,
            label_ids,
            parent,
            descendants_of,
            roots,
            ready,
            blocked,
            cursor,
            limit,
            trash,
            sort,
            direction,
        } => {
            let stages = stages.into_iter().map(Stage::from).collect();
            serde_json::to_value(store.find_tickets(FindTickets {
                project_prefix: project,
                search,
                stages,
                label_ids,
                parent_ref: parent,
                descendants_of,
                roots,
                ready,
                blocked,
                trash,
                sort: sort.into(),
                direction: direction.into(),
                cursor,
                limit,
                search_references: false,
            })?)
        }
        TicketCommand::Trash {
            reference,
            if_revision,
            request_key,
            dry_run,
        } => {
            if dry_run {
                serde_json::to_value(store.preview_trash_ticket_with_request_key(
                    &reference,
                    &if_revision,
                    request_key,
                )?)
            } else {
                serde_json::to_value(store.trash_ticket(TrashTicket {
                    request_key,
                    reference,
                    expected_revision: if_revision,
                    expected_scope: None,
                })?)
            }
        }
        TicketCommand::Restore { input, request_key } => {
            let input = read_json_input::<RestoreTicketsInput>(&input)?;
            serde_json::to_value(store.restore_tickets(RestoreTickets {
                request_key,
                tickets: input.tickets,
            })?)
        }
    }
    .map_err(CoreError::serialization)
}

fn run_label(store: &ForgeStore, command: LabelCommand) -> forge_core::Result<Value> {
    match command {
        LabelCommand::List { project } => serde_json::to_value(store.list_labels(&project)?),
        LabelCommand::Get { id, project } => serde_json::to_value(store.get_label(&project, &id)?),
        LabelCommand::Create(args) => {
            let input = read_json_input::<LabelInput>(&args.input)?;
            serde_json::to_value(store.create_label(CreateLabel {
                request_key: args.request_key,
                project_prefix: args.project,
                input,
            })?)
        }
        LabelCommand::Update {
            id,
            project,
            input,
            if_revision,
            request_key,
        } => {
            let input = read_json_input::<LabelInput>(&input)?;
            serde_json::to_value(store.rename_label(RenameLabel {
                request_key,
                project_prefix: project,
                id,
                expected_revision: if_revision,
                input,
            })?)
        }
        LabelCommand::Delete {
            id,
            project,
            if_revision,
            request_key,
            dry_run,
        } => {
            if dry_run {
                serde_json::to_value(store.preview_delete_label_with_request_key(
                    &project,
                    &id,
                    &if_revision,
                    request_key,
                )?)
            } else {
                serde_json::to_value(store.delete_label(DeleteLabel {
                    request_key,
                    project_prefix: project,
                    id,
                    expected_revision: if_revision,
                    expected_scope: None,
                })?)
            }
        }
    }
    .map_err(CoreError::serialization)
}

fn schema_choices<T: ValueEnum>() -> String {
    T::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| value.get_name().to_owned())
        .collect::<Vec<_>>()
        .join("|")
}

fn result_from_preview(preview: &Value) -> Value {
    let mut result = preview.clone();
    result["changed"] = json!("boolean");
    result["replayed"] = json!("boolean");
    result
}

#[expect(clippy::too_many_lines)]
fn machine_interface_schema() -> Value {
    let stages = schema_choices::<CliStage>();
    let ticket_sort = schema_choices::<CliTicketSort>();
    let sort_direction = schema_choices::<CliSortDirection>();
    let optional_stage = format!("{stages} (optional)");
    let project_lifecycle_command = json!({
        "arguments": { "prefix": "string" },
        "options": { "if_revision": "string (required)", "request_key": "string (required)" },
        "output": "ProjectMutation"
    });
    let dependency_command = json!({
        "arguments": { "blocker": "string", "dependent": "string" },
        "options": { "expect": "REF=REV (exactly once for both endpoints)", "request_key": "string|null" },
        "output": "DependencyMutation"
    });
    let ticket_list_item = json!({
        "ref": "string", "project_prefix": "string", "title": "string", "stage": "string",
        "parent_ref": "string|null", "parent_title": "string|null", "direct_subticket_count": "integer", "labels": "TicketLabel[]", "ready": "boolean", "blocked": "boolean",
        "revision": "string", "created_at": "string", "updated_at": "string", "trashed_at": "string|null"
    });
    let mut ticket_details = ticket_list_item.clone();
    ticket_details["description"] = json!("string|null");
    for field in ["blocker_refs", "dependent_refs", "unmet_blocker_refs", "ancestor_refs"] {
        ticket_details[field] = json!("string[]");
    }
    ticket_details["attachments"] = json!("Attachment[]");
    let trash_preview = json!({ "root": "TicketListItem", "scope": "TrashScope", "subtree_count": "integer", "removed_link_count": "integer" });
    let label_deletion_preview =
        json!({ "label": "Label", "scope": "LabelDeletionScope", "affected_count": "integer" });
    let mut schema = json!({
        "commands": {
            "version": { "output": "ReleaseIdentity", "opens_storage": false },
            "project.list": { "options": { "include_archived": "boolean" }, "output": "Project[]" },
            "project.get": { "arguments": { "prefix": "string" }, "output": "Project" },
            "project.archive": project_lifecycle_command,
            "project.restore": project_lifecycle_command,
            "ticket.create": { "options": { "project": "string", "input": "path|-", "request_key": "string (required)" }, "input": "CreateTicketInput", "output": "TicketCreateResult" },
            "ticket.update": { "arguments": { "ref": "string" }, "options": { "input": "path|-", "if_revision": "string (required)", "request_key": "string|null" }, "input": "UpdateTicketInput", "output": "TicketMutation" },
            "ticket.get": { "arguments": { "ref": "string" }, "options": { "include_trash": "boolean" }, "output": "TicketDetails" },
            "ticket.list": { "options": { "project": "string", "search": "string|null (literal case-insensitive title/description)", "stage": format!("{stages} (repeatable OR)"), "label": "stable label ID (repeatable ALL)", "parent": "ticket ref|null", "descendants_of": "ticket ref|null", "roots": "boolean", "ready": "boolean|null", "blocked": "boolean|null", "cursor": "opaque string|null", "limit": "integer 1..200", "trash": "boolean", "sort": ticket_sort, "direction": sort_direction }, "output": "TicketPage" },
            "ticket.trash": { "arguments": { "ref": "string" }, "options": { "if_revision": "string (required)", "request_key": "string|null", "dry_run": "boolean" }, "output": "TrashPreview|TrashResult" },
            "ticket.restore": { "options": { "input": "path|-", "request_key": "string|null" }, "input": "RestoreTicketsInput", "output": "RestoreResult" },
            "ticket.attachment.add": {"arguments": {"ref": "complete ticket reference", "path": "source file path"}, "options": {"request_key": "string (required)"}, "output": "AttachmentMutation"},
            "ticket.attachment.list": {"arguments": {"ref": "complete ticket reference"}, "options": {"include_trash": "boolean"}, "order": "created_at DESC, id DESC", "output": "Attachment[]"},
            "ticket.attachment.get": {"arguments": {"ref": "complete ticket reference", "name": "attachment name"}, "options": {"include_trash": "boolean"}, "output": "Attachment"},
            "ticket.attachment.remove": {"arguments": {"ref": "complete ticket reference", "name": "attachment name"}, "options": {"request_key": "string (required)", "confirm": "boolean (required; permanent removal)"}, "output": "AttachmentMutation"},
            "ticket.comment.add": {"arguments": {"ref": "complete ticket reference"}, "options": {"input": "path|-", "request_key": "string (required)"}, "input": "CommentInput", "output": "CommentMutation"},
            "ticket.comment.list": {"arguments": {"ref": "complete ticket reference"}, "options": {"include_trash": "boolean", "cursor": "opaque string|null", "limit": "integer 1..200 (default 10)"}, "order": "created_at DESC, id DESC", "output": "CommentPage"},
            "ticket.comment.get": {"arguments": {"id": "stable comment ID"}, "options": {"ticket": "complete reference|null (validated scope)", "include_trash": "boolean"}, "output": "Comment"},
            "ticket.comment.update": {"arguments": {"id": "stable comment ID"}, "options": {"ticket": "complete reference|null (validated scope)", "input": "path|-", "if_revision": "comment revision (required)", "request_key": "string (required)"}, "input": "CommentInput", "output": "CommentMutation"},
            "ticket.comment.delete": {"arguments": {"id": "stable comment ID"}, "options": {"ticket": "complete reference|null (validated scope)", "if_revision": "comment revision (required)", "request_key": "string (required)", "confirm": "boolean (required; permanent deletion)"}, "output": "CommentMutation"},
            "label.list": { "options": { "project": "string" }, "output": "Label[]" },
            "label.get": { "arguments": { "id": "string" }, "options": { "project": "string" }, "output": "Label" },
            "label.create": { "options": { "project": "string", "input": "path|-", "request_key": "string (required)" }, "input": "LabelInput", "output": "LabelMutation" },
            "label.update": { "arguments": { "id": "string" }, "options": { "project": "string", "input": "path|-", "if_revision": "string (required)", "request_key": "string|null" }, "input": "LabelInput", "output": "LabelMutation" },
            "label.delete": { "arguments": { "id": "string" }, "options": { "project": "string", "if_revision": "string (required)", "request_key": "string|null", "dry_run": "boolean" }, "output": "LabelDeletionPreview|LabelDeletionResult" },
            "dependency.add": dependency_command,
            "dependency.remove": dependency_command
        },
        "types": {
            "Project": {
                "id": "string", "name": "string", "prefix": "string", "revision": "string",
                "created_at": "string", "updated_at": "string", "archived": "boolean", "repository": "string (optional)"
            },
            "ProjectMutation": { "project": "Project", "changed": "boolean" },
            "Label": { "id": "string", "project_prefix": "string", "name": "string", "revision": "string", "created_at": "string", "updated_at": "string" },
            "LabelInput": { "name": "string" },
            "LabelMutation": { "label": "Label", "changed": "boolean", "replayed": "boolean" },
            "LabelDeletionScope": { "affected_refs": "string[]" },
            "LabelDeletionPreview": label_deletion_preview,
            "LabelDeletionResult": result_from_preview(&label_deletion_preview),
            "Attachment": {"id": "string", "ticket_ref": "string", "name": "string", "original_name": "string", "media_type": "string", "size_bytes": "integer", "created_at": "string", "stored_path": "string"},
            "AttachmentMutation": {"attachment": "Attachment", "changed": "boolean", "replayed": "boolean"},
            "Comment": {"id": "string", "ticket_ref": "string", "body": "Markdown string", "created_at": "string", "edited_at": "string|null", "revision": "string"},
            "CommentInput": {"body": "nonblank Markdown string (source preserved); unknown fields rejected"},
            "CommentPage": {"comments": "Comment[]", "next_cursor": "opaque string|null"},
            "CommentMutation": {"comment": "Comment", "changed": "boolean", "replayed": "boolean"},
            "CreateTicketInput": { "title": "string", "stage": optional_stage, "description": "string|null (optional)", "parent_ref": "string|null (optional)", "label_ids": "string[] (optional)" },
            "UpdateTicketInput": { "title": "string (optional)", "stage": optional_stage, "description": "string|null (optional; null clears)", "parent_ref": "string|null (optional; null makes top-level)", "label_ids": "string[] (optional; replaces complete set)" },
            "TicketLabel": { "id": "string", "name": "string" },
            "TicketListItem": ticket_list_item,
            "TicketDetails": ticket_details,
            "TicketSort": ticket_sort,
            "SortDirection": sort_direction,
            "ReleaseIdentity": { "release": "string", "build": "string", "kind": "release|developer", "commit": "string|null (developer builds only)", "uncommitted_changes": "boolean|null (developer builds only)" },
            "TicketPage": { "tickets": "TicketListItem[]", "next_cursor": "opaque string|null" },
            "TicketCreateResult": { "ticket": "TicketListItem", "replayed": "boolean" },
            "TicketMutation": { "ticket": "TicketListItem", "description": "string|null", "changed": "boolean", "replayed": "boolean" },
            "DependencyMutation": { "blocker": "TaskListItem", "dependent": "TaskListItem", "changed": "boolean", "replayed": "boolean" },
            "DependencyLink": { "blocker_ref": "string", "dependent_ref": "string" },
            "TrashScope": { "affected_refs": "string[]", "removed_links": "DependencyLink[]" },
            "TrashPreview": trash_preview,
            "TrashResult": result_from_preview(&trash_preview),
            "RestoreTicket": { "ref": "string", "expected_revision": "string" },
            "RestoreTicketsInput": { "tickets": "RestoreTicket[]" },
            "RestoreResult": { "tickets": "TicketListItem[]", "selected_refs": "string[]", "affected_refs": "string[]", "changed": "boolean", "replayed": "boolean" }
        },
        "sqlite_engine": forge_core::linked_sqlite_version(),
        "storage_compatibility_version": forge_core::storage_compatibility_version()
    });
    extend_legacy_schema(&mut schema);
    schema
}

fn extend_legacy_schema(schema: &mut Value) {
    fn legacy_schema_name(name: &str) -> String {
        name.replace("Ticket", "Task").replace("ticket", "task")
    }

    fn legacy_schema_strings(value: &mut Value) {
        match value {
            Value::String(text) => *text = legacy_schema_name(text),
            Value::Object(object) => object.values_mut().for_each(legacy_schema_strings),
            Value::Array(values) => values.iter_mut().for_each(legacy_schema_strings),
            _ => {}
        }
    }
    for section in ["commands", "types"] {
        let entries = schema[section].as_object_mut().expect("schema section is an object");
        let additions: Vec<_> = entries
            .iter()
            .filter(|(key, _)| key.contains("ticket") || key.contains("Ticket"))
            .map(|(key, value)| {
                let mut value = value.clone();
                legacy_keys(&mut value);
                legacy_schema_strings(&mut value);
                (legacy_schema_name(key), value)
            })
            .collect();
        entries.extend(additions);
    }
    schema["compatibility_aliases"] = json!({"task":"ticket; historical response keys and inputs retained"});
}

fn run_attachment(store: &ForgeStore, command: AttachmentCommand) -> forge_core::Result<Value> {
    match command {
        AttachmentCommand::Add {
            reference,
            path,
            request_key,
        } => serde_json::to_value(store.add_attachment(AddAttachment {
            request_key,
            ticket_ref: reference,
            source_path: path,
        })?),
        AttachmentCommand::List {
            reference,
            include_trash,
        } => serde_json::to_value(store.list_attachments(ListAttachments {
            ticket_ref: reference,
            include_trash,
        })?),
        AttachmentCommand::Get {
            reference,
            name,
            include_trash,
        } => serde_json::to_value(store.get_attachment(GetAttachment {
            ticket_ref: reference,
            name,
            include_trash,
        })?),
        AttachmentCommand::Remove {
            reference,
            name,
            request_key,
            confirm,
        } => serde_json::to_value(store.remove_attachment(RemoveAttachment {
            request_key,
            ticket_ref: reference,
            name,
            confirm,
        })?),
    }
    .map_err(CoreError::serialization)
}

fn run_comment(store: &ForgeStore, command: CommentCommand) -> forge_core::Result<Value> {
    match command {
        CommentCommand::Add {
            reference,
            input,
            request_key,
        } => serde_json::to_value(store.add_comment(AddComment {
            request_key,
            ticket_ref: reference,
            input: read_json_input::<CommentInput>(&input)?,
        })?),
        CommentCommand::List {
            reference,
            include_trash,
            cursor,
            limit,
        } => serde_json::to_value(store.list_comments(ListComments {
            ticket_ref: reference,
            include_trash,
            cursor,
            limit,
        })?),
        CommentCommand::Get {
            id,
            ticket,
            include_trash,
        } => serde_json::to_value(store.get_comment(&id, ticket.as_deref(), include_trash)?),
        CommentCommand::Update {
            id,
            ticket,
            input,
            if_revision,
            request_key,
        } => serde_json::to_value(store.update_comment(UpdateComment {
            request_key,
            id,
            ticket_ref: ticket,
            expected_revision: if_revision,
            input: read_json_input::<CommentInput>(&input)?,
        })?),
        CommentCommand::Delete {
            id,
            ticket,
            if_revision,
            request_key,
            confirm,
        } => serde_json::to_value(store.delete_comment(DeleteComment {
            request_key,
            id,
            ticket_ref: ticket,
            expected_revision: if_revision,
            confirm,
        })?),
    }
    .map_err(CoreError::serialization)
}

fn dependency_request(args: DependencyArgs) -> forge_core::Result<ChangeDependency> {
    let DependencyArgs {
        blocker: blocker_ref,
        dependent: dependent_ref,
        expected,
        request_key,
    } = args;
    let mut revisions = std::collections::HashMap::new();
    for guard in expected {
        let (reference, revision) = guard
            .split_once('=')
            .ok_or_else(|| CoreError::from_cli("Each --expect must use REF=REV."))?;
        if reference.is_empty()
            || revision.is_empty()
            || revisions
                .insert(reference.to_ascii_uppercase(), revision.to_owned())
                .is_some()
        {
            return Err(CoreError::from_cli(
                "Each endpoint must have exactly one non-empty --expect REF=REV guard.",
            ));
        }
    }
    let blocker_key = blocker_ref.trim().to_ascii_uppercase();
    let dependent_key = dependent_ref.trim().to_ascii_uppercase();
    let self_link = blocker_key == dependent_key;
    let required_guard_count = if self_link { 1 } else { 2 };
    if revisions.len() != required_guard_count {
        return Err(CoreError::from_cli(if self_link {
            "Supply one --expect REF=REV guard for the self-link endpoint."
        } else {
            "Supply exactly one --expect REF=REV guard for both endpoints."
        }));
    }
    let expected_blocker_revision = revisions
        .remove(&blocker_key)
        .ok_or_else(|| CoreError::from_cli("The blocker requires a matching --expect REF=REV guard."))?;
    let expected_dependent_revision = if self_link {
        expected_blocker_revision.clone()
    } else {
        revisions
            .remove(&dependent_key)
            .ok_or_else(|| CoreError::from_cli("The dependent requires a matching --expect REF=REV guard."))?
    };
    Ok(ChangeDependency {
        request_key,
        blocker_ref,
        dependent_ref,
        expected_blocker_revision,
        expected_dependent_revision,
    })
}

fn read_json_input<T: serde::de::DeserializeOwned>(source: &str) -> forge_core::Result<T> {
    let contents = if source == "-" {
        io::read_to_string(io::stdin())
    } else {
        fs::read_to_string(source)
    }
    .map_err(|error| CoreError::from_cli(format!("Could not read ticket input: {error}")))?;
    serde_json::from_str(&contents)
        .map_err(|error| CoreError::from_cli(format!("Ticket input must be valid JSON: {error}")))
}

// Adapt identifiers only, never user-authored strings. The business implementation is shared.
fn legacy_keys(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (current, old) in [
                ("ticket", "task"),
                ("tickets", "tasks"),
                ("direct_subticket_count", "direct_subtask_count"),
            ] {
                if let Some(value) = object.remove(current) {
                    object.insert(old.into(), value);
                }
            }
            for value in object.values_mut() {
                legacy_keys(value);
            }
        }
        Value::Array(values) => values.iter_mut().for_each(legacy_keys),
        _ => {}
    }
}

fn report_failure(error: &CoreError, legacy: bool) -> ExitCode {
    let mut value = serde_json::to_value(&Failure {
        schema_version: CLI_SCHEMA_VERSION,
        ok: false,
        error,
    })
    .expect("failure envelope serializes");
    if legacy {
        legacy_keys(&mut value);
        if value["error"]["code"] == "ticket_trashed" {
            value["error"]["code"] = json!("task_trashed");
        }
        if value["error"]["details"]["field"] == "tickets" {
            value["error"]["details"]["field"] = json!("tasks");
        }
    }
    println!("{}", value);
    if error.code() == ErrorCode::InvalidInput {
        ExitCode::from(2)
    } else {
        ExitCode::FAILURE
    }
}
