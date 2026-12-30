//! Workflow engine: ticket workflows driven through the runtime-neutral session protocol, with scripted
//! agents, a real store and real Git.
use super::super::scripted_session::{ScriptedWire, events};
use super::super::session_protocol::*;
use super::neutral::NeutralFixture;
use super::*;
use forge_core::{StepOutcome, StepRole, StepSession, StepTarget, Workflow, WorkflowStep};

pub(super) fn step(name: &str, role: StepRole, target: &str, outcomes: &[(&str, Option<&str>)]) -> WorkflowStep {
    WorkflowStep {
        name: name.into(),
        role,
        targets: vec![StepTarget {
            name: String::new(),
            target: target.into(),
            agent: None,
        }],
        runtime: Default::default(),
        model: None,
        reasoning: None,
        max_runs: 3,
        outcomes: outcomes
            .iter()
            .map(|(name, next)| StepOutcome {
                name: (*name).into(),
                hint: format!("Report {name} when it applies."),
                next: next.map(Into::into),
                session: StepSession::Fresh,
            })
            .collect(),
        command: None,
    }
}

/// Implement → Review → done, with Review able to send the ticket back.
pub(super) fn implement_and_review() -> Vec<WorkflowStep> {
    vec![
        step(
            "Implement",
            StepRole::Implementer,
            "Implement the ticket with /tdd.",
            &[("done", Some("Review"))],
        ),
        step(
            "Review",
            StepRole::Reviewer,
            "Review the branch against the ticket.",
            &[("approved", None), ("changes_required", Some("Implement"))],
        ),
    ]
}

pub(super) struct Engine(pub NeutralFixture);

impl std::ops::Deref for Engine {
    type Target = NeutralFixture;
    fn deref(&self) -> &NeutralFixture {
        &self.0
    }
}
impl std::ops::DerefMut for Engine {
    fn deref_mut(&mut self) -> &mut NeutralFixture {
        &mut self.0
    }
}

impl Engine {
    /// A project whose ticket workflow is `ticket`, run on the workflow engine with the default continuation budget.
    pub fn new(ticket: Vec<WorkflowStep>) -> Self {
        let f = NeutralFixture::new();
        set_ticket_workflow(&f.store, ticket);
        {
            let mut live = f.runtime.live.lock().unwrap();
            live.automatic_continuation_limit = None;
        }
        Self(f)
    }
    /// Adds another included subticket of the parent.
    pub fn add_child(&self, title: &str) -> String {
        let parent = self.request.scope.parent_ref.clone();
        self.store
            .create_ticket(CreateTicket {
                request_key: title.into(),
                project_prefix: "RT".into(),
                title: title.into(),
                description: Some(format!("{title} requirements")),
                stage: Some(Stage::Todo),
                parent_ref: Some(parent),
                label_ids: None,
            })
            .unwrap()
            .ticket
            .reference
    }
    pub fn repository(&self) -> &Path {
        Path::new(&self.request.scope.git.as_ref().unwrap().repository)
    }
    /// Read through the feature ref: completion disposes of the feature worktree but keeps its branch.
    pub fn feature_tip(&self) -> String {
        let group = self.runtime.snapshot().unwrap();
        git(self.repository(), &["rev-parse", &group.feature.unwrap().reference])
    }
    pub fn feature_has(&self, file: &str) -> bool {
        let group = self.runtime.snapshot().unwrap();
        let reference = group.feature.unwrap().reference;
        !git(self.repository(), &["ls-tree", "--name-only", &reference, "--", file]).is_empty()
    }
    /// Waits for completion disposal, then asserts it removed every managed worktree and ticket branch.
    pub fn disposed(&self) -> GroupSnapshot {
        let done = self.until(|s| s.status == GroupStatus::Completed && !s.finishing_cleanup);
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
        let feature = done.feature.as_ref().unwrap();
        assert_eq!(
            git(self.repository(), &["rev-parse", &feature.reference]).trim(),
            feature.commit
        );
        assert_eq!(
            git(self.repository(), &["for-each-ref", "refs/heads/forge/"]),
            "",
            "ticket branches deleted"
        );
        let listed = git(self.repository(), &["worktree", "list", "--porcelain"]);
        assert_eq!(
            listed.matches("worktree ").count(),
            1,
            "only the operator checkout remains: {listed}"
        );
        assert!(!Path::new(&feature.path).exists());
        done
    }
}

pub(super) fn set_ticket_workflow(store: &ForgeStore, ticket: Vec<WorkflowStep>) {
    let settings = store.project_execution_settings("RT").unwrap();
    store
        .update_project_execution_settings(forge_core::UpdateProjectExecutionSettings {
            project_prefix: "RT".into(),
            workflow_id: store.default_workflow("RT").unwrap().id,
            request_key: super::super::runtime::identity(),
            expected_revision: settings.revision,
            workflow: Workflow {
                ticket,
                combined: vec![],
                ..Workflow::default()
            },
        })
        .unwrap();
}

pub(super) fn report(outcome: &str, summary: &str) -> Value {
    json!({"outcome": outcome, "summary": summary})
}

/// The worktree a briefing names.
pub(super) fn worktree(briefing: &str) -> std::path::PathBuf {
    briefing
        .lines()
        .find_map(|line| line.strip_prefix("Worktree: "))
        .unwrap_or_else(|| panic!("briefing names its worktree: {briefing}"))
        .into()
}

pub(super) fn commit(worktree: &Path, file: &str, contents: &str) {
    std::fs::write(worktree.join(file), contents).unwrap();
    git(worktree, &["add", file]);
    git(worktree, &["commit", "-qm", file]);
}

/// One agent turn: takes the loop's next input, does `work` in the briefed worktree, optionally reports,
/// ends the turn and confirms it idle. Returns the delivered text.
#[track_caller]
pub(super) fn turn(agent: &ScriptedWire, briefing: &str, report: Option<Value>, work: impl FnOnce(&Path)) -> String {
    play(agent, input(agent), briefing, report, work)
}

/// The loop's next input to `agent`: its id and text.
#[track_caller]
pub(super) fn input(agent: &ScriptedWire) -> (String, String) {
    match agent.command() {
        SessionCommand::StartTurn { input, text } | SessionCommand::Steer { input, text } => (input, text),
        other => panic!("expected input, got {other:?}"),
    }
}

/// `turn`, for input already taken.
#[track_caller]
pub(super) fn play(
    agent: &ScriptedWire,
    (input, text): (String, String),
    briefing: &str,
    report: Option<Value>,
    work: impl FnOnce(&Path),
) -> String {
    agent.emit(events::ack(&input, Disposition::Started));
    agent.emit(SessionEvent::TurnStarted);
    agent.emit(events::user_input(&text));
    work(&worktree(if briefing.is_empty() { &text } else { briefing }));
    if let Some(report) = report {
        for event in events::report(&format!("report-{input}"), report) {
            agent.emit(event);
        }
    }
    agent.emit(SessionEvent::TurnEnded {
        aborted: false,
        reason: Some("completed".into()),
    });
    let SessionCommand::QueryState { request } = agent.command() else {
        panic!("settlement must be reconciled")
    };
    agent.emit(events::idle(&request));
    text
}

/// The loop releases the session; the agent exits.
#[track_caller]
pub(super) fn released(agent: &ScriptedWire) {
    assert_eq!(
        agent.command(),
        SessionCommand::CancelQueued {
            request: "clear".into()
        }
    );
    assert_eq!(
        agent.command(),
        SessionCommand::Interrupt {
            request: "abort".into()
        }
    );
    assert_eq!(agent.command(), SessionCommand::CloseInput);
    agent.exit();
}

#[test]
fn ticket_workflow_routes_each_outcome_to_its_next_step_and_integrates_at_done() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    let group = f.start();

    let briefing = turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let ticket_tip = git(&worktree(&briefing), &["rev-parse", "HEAD"]);

    let review = turn(&reviewer, "", Some(report("approved", "Looks right.")), |_| {});
    assert_eq!(
        worktree(&review),
        worktree(&briefing),
        "every step runs in the ticket's worktree"
    );
    assert!(
        review.contains("Added feature.txt."),
        "the routed summary is forwarded: {review}"
    );
    released(&implementer);
    released(&reviewer);

    let done = f.until(|s| s.status == GroupStatus::Completed);
    assert_eq!(done.id, group.id);
    assert_eq!(done.integrated.len(), 1);
    assert_eq!(f.feature_tip(), ticket_tip, "done fast-forwards the feature branch");
    assert_eq!(f.store.get_ticket("RT-2").unwrap().ticket.stage, Stage::Done);
    assert_eq!(
        f.agents
            .launches()
            .iter()
            .map(|(_, role)| role.as_str())
            .collect::<Vec<_>>(),
        ["Implement", "Review"],
        "one run per step, in route order"
    );
}

#[test]
fn briefing_holds_only_the_step_template_and_report_context_holds_its_outcomes() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();

    let briefing = turn(&implementer, "", Some(report("done", "Added feature.txt.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let path = worktree(&briefing);
    for expected in [
        "Step: Implement",
        "Ticket: RT-2",
        "Work group: RT-1 Parent",
        "`forge ticket get RT-2`",
        "`forge ticket comment list RT-2`",
        &format!("Worktree: {}", path.display()),
        "Branch: forge/",
        "Implement the ticket with /tdd.",
        "- done: Report done when it applies.",
        "- needs_attention:",
        "Finish all work in this turn, then call forge_report_result",
    ] {
        assert!(briefing.contains(expected), "missing {expected:?} in {briefing}");
    }
    for removed in [
        "report protocol",
        "SKILL.md",
        "Do not reset",
        "obligation",
        "full suite",
        "capacity",
        "integration tip",
        "Summary from the previous step",
    ] {
        assert!(
            !briefing.to_lowercase().contains(&removed.to_lowercase()),
            "{removed:?} leaked into {briefing}"
        );
    }
    assert_eq!(
        *implementer.reports.lock().unwrap(),
        [json!({"outcomes": ["done", "needs_attention"]})]
    );

    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(review.contains("Step: Review"));
    assert!(
        review.contains("Summary from the previous step:\nAdded feature.txt.\n"),
        "{review}"
    );
    assert_eq!(
        reviewer.reports.lock().unwrap()[0]["outcomes"],
        json!(["approved", "changes_required", "needs_attention"])
    );
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn routing_past_a_steps_max_runs_needs_attention_instead() {
    let mut steps = implement_and_review();
    steps[0].max_runs = 1;
    let f = Engine::new(steps);
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "First try.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    turn(&reviewer, "", Some(report("changes_required", "Rename it.")), |_| {});

    let attention = f.until(|s| s.status == GroupStatus::Attention);
    assert!(attention.integrated.is_empty());
    assert!(
        inspect_attention(&f)
            .iter()
            .any(|m| m.contains("Implement") && m.contains("max runs (1)")),
        "{:?}",
        inspect_attention(&f)
    );
    assert_eq!(f.agents.launches().len(), 2, "no third run is launched");
    stop(&f, &[&implementer, &reviewer]);
}

#[test]
fn needs_attention_puts_the_ticket_in_needs_attention_with_its_question() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(
        &implementer,
        "",
        Some(report("needs_attention", "Which seam may I test at?")),
        |_| {},
    );
    f.until(|s| s.status == GroupStatus::Attention);
    assert!(
        inspect_attention(&f)
            .iter()
            .any(|m| m.contains("Which seam may I test at?")),
        "{:?}",
        inspect_attention(&f)
    );
    assert_eq!(f.agents.launches().len(), 1, "nothing is routed");
    assert!(
        implementer.try_command().is_none(),
        "the session stays open for the operator"
    );
    f.stop(&implementer);
}

#[test]
fn a_turn_without_a_report_gets_two_automatic_continuations_then_needs_attention() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    let briefing = turn(&implementer, "", None, |_| {});
    for n in 1..=2 {
        let continuation = turn(&implementer, &briefing, None, |_| {});
        assert!(
            continuation.starts_with(&format!("Forge automatic continuation {n} of 2")),
            "{continuation}"
        );
        assert!(
            continuation.contains("without a valid forge_report_result report"),
            "{continuation}"
        );
    }
    f.until(|s| s.status == GroupStatus::Attention);
    assert!(implementer.try_command().is_none(), "no third continuation");
    assert!(
        inspect_attention(&f)
            .iter()
            .any(|m| m.contains("without a valid forge_report_result"))
    );
    f.stop(&implementer);
}

#[test]
fn an_implementer_leaving_uncommitted_changes_is_continued_until_its_worktree_is_clean() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Wrote it.")), |w| {
        std::fs::write(w.join("feature.txt"), "uncommitted\n").unwrap()
    });
    let continuation = turn(&implementer, &briefing, Some(report("done", "Committed it.")), |w| {
        git(w, &["add", "feature.txt"]);
        git(w, &["commit", "-qm", "feature"]);
    });
    assert!(continuation.contains("uncommitted changes"), "{continuation}");
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(
        review.contains("Committed it."),
        "the accepted report's summary is forwarded"
    );
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

#[test]
fn a_reviewer_moving_head_is_rejected_by_git_observation() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |w| {
        commit(w, "review-notes.txt", "notes\n")
    });
    let continuation = turn(&reviewer, &review, None, |_| {});
    assert!(
        continuation.contains("a Reviewer must leave HEAD at the commit it started from"),
        "{continuation}"
    );
    assert!(f.runtime.snapshot().unwrap().integrated.is_empty());
    stop(&f, &[&implementer, &reviewer]);
}

#[test]
fn an_outcome_the_step_does_not_declare_is_never_routed() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    f.start();
    turn(&implementer, "", Some(report("approved", "Skipping review.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    f.until(|s| s.status == GroupStatus::Attention);
    assert!(
        inspect_attention(&f)
            .iter()
            .any(|m| m.contains("not an outcome of step Implement")),
        "{:?}",
        inspect_attention(&f)
    );
    assert_eq!(f.agents.launches().len(), 1);
    f.stop(&implementer);
}

#[test]
fn a_started_group_runs_its_frozen_workflow_despite_later_edits() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", None, |_| {});
    set_ticket_workflow(
        &f.store,
        vec![step(
            "Implement",
            StepRole::Implementer,
            "Edited target.",
            &[("done", None)],
        )],
    );
    turn(&implementer, &briefing, Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n")
    });
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(review.contains("Review the branch against the ticket."));
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}

/// Stops the group; every open session is released.
#[track_caller]
pub(super) fn stop(f: &Engine, agents: &[&ScriptedWire]) {
    let group_id = f.runtime.snapshot().unwrap().id;
    f.runtime.stop_group(GroupTarget { group_id }).unwrap();
    for agent in agents {
        released(agent);
    }
    f.until(|s| s.status == GroupStatus::Stopped);
}

/// Every attention message on the group and its assignments.
pub(super) fn inspect_attention(f: &Engine) -> Vec<String> {
    let state = f.runtime.live.lock().unwrap();
    let group = &state.current().unwrap().snapshot;
    group
        .attention
        .iter()
        .chain(group.iter_assignments().flat_map(|a| &a.attention))
        .cloned()
        .collect()
}

fn implement_only() -> Vec<WorkflowStep> {
    vec![step(
        "Implement",
        StepRole::Implementer,
        "Implement the ticket.",
        &[("done", None)],
    )]
}

#[test]
fn independent_tickets_run_in_parallel_and_integrate_one_at_a_time_by_clean_merge() {
    let f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let second = f.agents.wire(Some("RT-2:Implement"));
    let sibling = f.agents.wire(Some(&format!("{third}:Implement")));
    f.start();
    // Both tickets are briefed before either reports.
    let second_input = input(&second);
    let sibling_input = input(&sibling);

    play(&second, second_input, "", Some(report("done", "a")), |w| {
        commit(w, "a.txt", "a\n")
    });
    f.until(|s| s.integrated.len() == 1);
    released(&second);
    play(&sibling, sibling_input, "", Some(report("done", "b")), |w| {
        commit(w, "b.txt", "b\n")
    });
    released(&sibling);

    let done = f.disposed();
    assert_eq!(done.integrated.len(), 2);
    assert!(f.feature_has("a.txt") && f.feature_has("b.txt"));
    assert_eq!(
        git(
            f.repository(),
            &["rev-list", "--parents", "-n1", &done.feature.unwrap().reference]
        )
        .split(' ')
        .count(),
        3,
        "the ticket behind the tip integrates through Forge's clean merge"
    );
}

#[test]
fn completion_disposes_of_every_ticket_and_keeps_a_pushed_branch_on_its_remote() {
    let f = Engine::new(implement_only());
    let third = f.add_child("Sibling");
    let fourth = f.add_child("Another");
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare"]);
    let mut pushed = String::new();
    let tickets = [("RT-2", "a.txt"), (third.as_str(), "b.txt"), (fourth.as_str(), "c.txt")];
    let agents: Vec<_> = tickets
        .iter()
        .map(|(ticket, _)| f.agents.wire(Some(&format!("{ticket}:Implement"))))
        .collect();
    f.start();
    for ((ticket, file), agent) in tickets.into_iter().zip(agents) {
        turn(&agent, "", Some(report("done", file)), |w| {
            commit(w, file, "x\n");
            if ticket == "RT-2" {
                pushed = git(w, &["symbolic-ref", "HEAD"]).trim().to_string();
                git(
                    w,
                    &["push", "-q", remote.path().to_str().unwrap(), &format!("HEAD:{pushed}")],
                );
            }
        });
        f.until(|s| s.integrated.iter().any(|i| i.ticket_ref == ticket));
        released(&agent);
    }

    let done = f.disposed();
    assert_eq!(done.integrated.len(), 3);
    assert!(["a.txt", "b.txt", "c.txt"].iter().all(|file| f.feature_has(file)));
    assert_eq!(
        git(remote.path(), &["for-each-ref", "--format=%(refname)"]).trim(),
        pushed,
        "the remote ref remains"
    );
}

#[test]
fn conflicting_step_reports_in_one_turn_are_void_and_the_agent_reports_again() {
    let f = Engine::new(implement_and_review());
    let implementer = f.agents.wire(Some("RT-2:Implement"));
    let reviewer = f.agents.wire(Some("RT-2:Review"));
    f.start();
    let briefing = turn(&implementer, "", Some(report("done", "Done.")), |w| {
        commit(w, "feature.txt", "feature\n");
        for event in events::report("other", report("needs_attention", "Actually, help.")) {
            implementer.emit(event);
        }
    });
    let continuation = turn(&implementer, &briefing, Some(report("done", "Done, once.")), |_| {});
    assert!(
        continuation.contains("without a valid forge_report_result report"),
        "{continuation}"
    );
    let review = turn(&reviewer, "", Some(report("approved", "Fine.")), |_| {});
    assert!(review.contains("Done, once."));
    released(&implementer);
    released(&reviewer);
    f.until(|s| s.status == GroupStatus::Completed);
}
