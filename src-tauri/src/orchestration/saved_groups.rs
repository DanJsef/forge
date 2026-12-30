//! Work groups saved in Forge's data folder (ADR 0020): a paused or stopped group is there again when Forge opens, and
//! one that was live when Forge ended comes back stopped. Nothing else reads or writes these files; `saving` decides when.
//!
//! `work-groups/<group>/group.json` holds the group and names its runs, each in `runs/<run>.json`. Runs are written
//! first, so the group file never names one that is missing.
use super::{
    AssignmentSnapshot, ConversationOutcome, GroupSnapshot, GroupStatus, RootState,
    process::Process,
    resume_checks::WorktreeStates,
    retained_work::RetainedCandidate,
    runtime::Group,
    workflow_engine::{StepRun, WorkflowInstance},
    workspaces::{Repository, RepositoryRecord},
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, hash_map::DefaultHasher},
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicBool},
    time::SystemTime,
};
use ts_rs::TS;

/// Raised when an older Forge could no longer read what this one writes.
const FORMAT: u32 = 1;
/// How the warning about a failed save starts. It is about the running app, so it is never saved itself.
pub(super) const SAVE_FAILED: &str = "The group could not be saved";
const CLOSED_UNEXPECTEDLY: &str = "Forge did not close normally while this group was live, so it came back stopped, as it was last saved. Continue work starts its unfinished tickets again from their first step.";

/// A saved group Forge cannot open. Its folder stays as it is until the operator dismisses it.
#[derive(Debug, Clone, Serialize, TS)]
pub struct UnreadableGroup {
    /// What Dismiss names it by.
    pub id: String,
    /// Null when what is left of the group does not tell its project.
    pub project_prefix: Option<String>,
    pub ticket_ref: Option<String>,
    pub title: Option<String>,
    pub feature_branch: Option<String>,
    pub reason: String,
}

impl UnreadableGroup {
    /// Reads what it can of the group in `folder`, in whatever format it is.
    fn of(folder: &Path, reason: String) -> Self {
        let group: Value = read(&folder.join("group.json")).unwrap_or_default();
        let parent = &group["snapshot"]["scope"]["parent"];
        let text = |value: &Value| value.as_str().map(String::from);
        Self {
            id: folder.file_name().unwrap_or_default().to_string_lossy().into(),
            project_prefix: text(&parent["project_prefix"]).or_else(|| project_of_runs(folder)),
            ticket_ref: text(&parent["ref"]),
            title: text(&parent["title"]),
            feature_branch: text(&group["snapshot"]["feature"]["reference"]),
            reason,
        }
    }
}

/// The project whose tickets a group's saved runs worked on.
fn project_of_runs(folder: &Path) -> Option<String> {
    fs::read_dir(folder.join("runs")).ok()?.flatten().find_map(|run| {
        let run: Value = read(&run.path()).ok()?;
        let (prefix, _) = run["snapshot"]["ticket_ref"].as_str()?.rsplit_once('-')?;
        Some(prefix.into())
    })
}

/// Read before the rest, whose shape depends on the format.
#[derive(Deserialize)]
struct Header {
    format: u32,
}

#[derive(Serialize, Deserialize)]
struct GroupFile {
    format: u32,
    /// Without its runs. What the snapshot keeps from the interface follows as fields of its own.
    snapshot: GroupSnapshot,
    workflow: forge_core::Workflow,
    workflow_instances: Vec<WorkflowInstance>,
    parent_stage_attempted: bool,
    parent_stage_revision: Option<String>,
    retained_candidates: BTreeMap<String, RetainedCandidate>,
    stage_revisions: BTreeMap<String, String>,
    blocked_tickets: BTreeSet<String>,
    repository: Option<RepositoryRecord>,
    /// As the pause left them, so that Resume sees what the operator changed even while Forge was closed.
    #[serde(default)]
    paused_worktrees: WorktreeStates,
    /// Whether its engine was running, so that Resume starts it again.
    has_worker: bool,
    /// Run IDs, oldest first.
    runs: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct RunFile {
    snapshot: AssignmentSnapshot,
    step: Option<StepRun>,
    session_id: Option<String>,
    #[serde(default)]
    process: Option<Process>,
    suspended: bool,
    run_messages_start: usize,
}

impl GroupFile {
    fn of(group: &Group, status: GroupStatus) -> Result<Self, String> {
        let s = &group.snapshot;
        let mut snapshot = s.view();
        snapshot.status = status;
        snapshot.assignment = None;
        snapshot.warnings.retain(|w| !w.starts_with(SAVE_FAILED));
        Ok(Self {
            format: FORMAT,
            snapshot,
            workflow: s.workflow.clone(),
            workflow_instances: s.workflow_instances.clone(),
            parent_stage_attempted: s.parent_stage_attempted,
            parent_stage_revision: s.parent_stage_revision.clone(),
            retained_candidates: s.retained_candidates.clone(),
            stage_revisions: group.stage_revisions.clone(),
            blocked_tickets: group.blocked_tickets.clone(),
            repository: group.repository.as_ref().map(|r| r.record()).transpose()?,
            paused_worktrees: group.paused_worktrees.clone(),
            has_worker: group.needs_worker || !group.worker_finished,
            runs: s.iter_assignments().map(|a| a.id.clone()).collect(),
        })
    }

    fn into_group(self, runs: Vec<AssignmentSnapshot>) -> Group {
        let mut snapshot = self.snapshot;
        snapshot.workflow = self.workflow;
        snapshot.workflow_instances = self.workflow_instances;
        snapshot.parent_stage_attempted = self.parent_stage_attempted;
        snapshot.parent_stage_revision = self.parent_stage_revision;
        snapshot.retained_candidates = self.retained_candidates;
        // Every session has exited; Resume gives those it opens again a stop of their own.
        let stops = runs.iter().map(|a| (a.id.clone(), Arc::new(AtomicBool::new(true))));
        let assignment_stops = stops.collect();
        for run in runs {
            snapshot.add_assignment(run);
        }
        let mut group = Group::new(snapshot);
        group.assignment_stops = assignment_stops;
        group.stage_revisions = self.stage_revisions;
        group.blocked_tickets = self.blocked_tickets;
        group.repository = self.repository.map(|r| Arc::new(Repository::restore(r)));
        group.paused_worktrees = self.paused_worktrees;
        group.worker_finished = true;
        group.needs_worker = self.has_worker;
        group
    }
}

impl RunFile {
    fn of(run: &AssignmentSnapshot) -> Self {
        Self {
            step: run.step.clone(),
            session_id: run.session_id.clone(),
            process: run.process.clone(),
            suspended: run.suspended,
            run_messages_start: run.run_messages_start,
            snapshot: run.clone(),
        }
    }

    fn into_run(self) -> AssignmentSnapshot {
        AssignmentSnapshot {
            step: self.step,
            session_id: self.session_id,
            process: self.process,
            suspended: self.suspended,
            run_messages_start: self.run_messages_start,
            ..self.snapshot
        }
    }
}

/// A copy of a group, taken under the runtime lock and written outside it.
pub(super) struct Copy {
    group: GroupFile,
    /// Without the runs that ended and have not changed since they were saved.
    runs: Vec<RunFile>,
    /// What each ended run in `runs` looks like, by its ID.
    ended: BTreeMap<String, u64>,
}

impl Copy {
    /// The group as `status`, which it may count as only once this is written.
    pub(super) fn of(group: &Group, status: GroupStatus) -> Result<Self, String> {
        let mut runs = vec![];
        let mut ended = BTreeMap::new();
        for run in group.snapshot.iter_assignments() {
            if run.root.is_released() {
                let look = look(run)?;
                if group.saved_runs.get(&run.id) == Some(&look) {
                    continue;
                }
                ended.insert(run.id.clone(), look);
            }
            runs.push(RunFile::of(run));
        }
        Ok(Self {
            group: GroupFile::of(group, status)?,
            runs,
            ended,
        })
    }
}

/// Tells whether an ended run changed. Its conversation, which can be large, only ever grew.
fn look(run: &AssignmentSnapshot) -> Result<u64, String> {
    let rest = serde_json::to_vec(&RunFile::of(&run.page(0, 0))).map_err(|e| e.to_string())?;
    let mut hasher = DefaultHasher::new();
    (rest, run.conversation.len()).hash(&mut hasher);
    Ok(hasher.finish())
}

/// The saved groups of one data folder.
#[derive(Clone)]
pub(super) struct SavedGroups {
    root: PathBuf,
    saving: Arc<Mutex<()>>,
}

impl SavedGroups {
    pub(super) fn of(store: &forge_core::ForgeStore) -> Self {
        Self {
            root: store.data_dir().unwrap_or(Path::new("")).join("work-groups"),
            saving: Arc::default(),
        }
    }

    /// Held from copying a group until its copy is written. Never wait for it while holding the runtime lock.
    pub(super) fn begin(&self) -> MutexGuard<'_, ()> {
        self.saving.lock().unwrap()
    }

    pub(super) fn is_saving(&self) -> bool {
        self.saving.try_lock().is_err()
    }

    /// Writes the copy, which also takes over from the group it continues. Returns what its ended runs look like.
    pub(super) fn save(&self, copy: Copy) -> Result<BTreeMap<String, u64>, String> {
        let folder = self.root.join(&copy.group.snapshot.id);
        let runs = folder.join("runs");
        let write = || {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(&runs)?;
            for run in &copy.runs {
                replace(&runs, &run.snapshot.id, run)?;
            }
            replace(&folder, "group", &copy.group)?;
            File::open(&self.root)?.sync_all()
        };
        write().map_err(|e| format!("{}: {e}", folder.display()))?;
        if let Some(source) = &copy.group.snapshot.source_group_id {
            self.delete(source)?;
        }
        Ok(copy.ended)
    }

    /// Records a saved group's new status, so that it does not come back as what it no longer is.
    pub(super) fn update_status(&self, group: &Group) -> Result<(), String> {
        let folder = self.root.join(&group.snapshot.id);
        if !folder.join("group.json").exists() {
            return Ok(());
        }
        let file = GroupFile::of(group, group.snapshot.status.clone())?;
        let write = || {
            // A run that started since the last save has no file yet.
            let runs = folder.join("runs");
            for run in group.snapshot.iter_assignments() {
                if !runs.join(format!("{}.json", run.id)).exists() {
                    replace(&runs, &run.id, &RunFile::of(run))?;
                }
            }
            replace(&folder, "group", &file)
        };
        write().map_err(|e: io::Error| format!("{}: {e}", folder.display()))
    }

    pub(super) fn delete(&self, id: &str) -> Result<(), String> {
        let folder = self.root.join(id);
        match fs::remove_dir_all(&folder) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", folder.display())),
            _ => Ok(()),
        }
    }

    /// Every saved group; one that was live comes back stopped. One that cannot be read is left where it is and holds up no
    /// other.
    pub(super) fn load(&self) -> (Vec<Group>, Vec<UnreadableGroup>) {
        let folders = match fs::read_dir(&self.root) {
            Ok(folders) => folders.flatten(),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("Forge could not read its saved work groups: {e}");
                }
                return (vec![], vec![]);
            }
        };
        let mut groups = vec![];
        let mut unreadable = vec![];
        for folder in folders.map(|f| f.path()).filter(|path| path.is_dir()) {
            match load(&folder) {
                Ok(group) => groups.extend(group),
                Err(reason) => unreadable.push(UnreadableGroup::of(&folder, reason)),
            }
        }
        // Forge ended after saving a group and before deleting the one it continues.
        let continued: BTreeSet<_> = groups
            .iter()
            .filter_map(|g| g.snapshot.source_group_id.clone())
            .collect();
        groups.retain(|g| !continued.contains(&g.snapshot.id));
        unreadable.retain(|g| !continued.contains(&g.id));
        unreadable.sort_by(|a, b| a.id.cmp(&b.id));
        (groups, unreadable)
    }
}

/// The group in `folder`, unless it had completed or was rejected and only its deletion is missing.
fn load(folder: &Path) -> Result<Option<Group>, String> {
    let path = folder.join("group.json");
    let Header { format } = read(&path)?;
    if format > FORMAT {
        return Err(format!(
            "A newer Forge saved it, in format {format}. This one reads up to format {FORMAT}."
        ));
    }
    let file: GroupFile = read(&path)?;
    // Its ID names the folder that deleting it removes.
    if folder.file_name() != Some(file.snapshot.id.as_ref()) {
        return Err("Its group.json belongs to another group.".into());
    }
    let status = file.snapshot.status.clone();
    if matches!(status, GroupStatus::Completed | GroupStatus::Rejected) {
        if let Err(e) = fs::remove_dir_all(folder) {
            eprintln!("Forge could not delete the ended work group {}: {e}", folder.display());
        }
        return Ok(None);
    }
    let runs = file
        .runs
        .iter()
        .map(|id| Ok(read::<RunFile>(&folder.join("runs").join(format!("{id}.json")))?.into_run()))
        .collect::<Result<_, String>>()?;
    let mut group = file.into_group(runs);
    if status != GroupStatus::Paused {
        end(
            &mut group,
            status != GroupStatus::Stopped,
            fs::metadata(&path)
                .and_then(|m| m.modified())
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(Some(group))
}

/// Brings a group back as stopped. One that was live was last saved at `saved`, with work under way that has ended.
fn end(group: &mut Group, was_live: bool, saved: SystemTime) {
    group.needs_worker = false;
    if was_live {
        group.stop();
        let s = &mut group.snapshot;
        s.closed_unexpectedly = true;
        s.attention.push(CLOSED_UNEXPECTEDLY.into());
        s.ended_at = Some(DateTime::<Utc>::from(saved).to_rfc3339_opts(SecondsFormat::Micros, true));
        s.idle_since = None;
        s.integration_slot = None;
        s.native_cleanup_pending = false;
    }
    let s = &mut group.snapshot;
    for a in s.assignment.iter_mut().chain(&mut s.retained_assignments) {
        if !a.root.is_released() {
            a.root = RootState::Exited;
            a.activity = "root exited".into();
            a.end_calls("Interrupted when Forge closed.");
            for entry in &mut a.conversation {
                if entry.kind == "assistant" && !entry.completed && entry.outcome.is_none() {
                    entry.outcome = Some(ConversationOutcome::Interrupted);
                }
            }
        }
    }
}

/// Reads a saved file; the error is a sentence for the operator.
fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let name = path.file_name().unwrap_or_default().display();
    let bytes = fs::read(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => format!("Its {name} is missing."),
        _ => format!("Its {name} could not be read: {e}."),
    })?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Its {name} is damaged: {e}."))
}

/// Replaces `<name>.json` in one step, readable only by the owner; an unchanged one is left alone.
fn replace(folder: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let path = folder.join(format!("{name}.json"));
    let bytes = serde_json::to_vec(value)?;
    if fs::read(&path).is_ok_and(|saved| saved == bytes) {
        return Ok(());
    }
    // A temporary file is created with mode 0600.
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(&path)?;
    File::open(folder)?.sync_all()
}
