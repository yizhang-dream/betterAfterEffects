//! History: the list of committed steps with their authors (users, collaborators,
//! agents), shown by the History panel (AE: Edit > History).
//!
//! The shell owns an `Arc<HistoryLog>` app resource and feeds it from
//! `Stage::subscribe` ([`HistoryLog::record`]); command labels come from
//! [`HistoryLog::label_next`], called just before a command runs (the stage event
//! itself carries no label yet — see the request to 02 in its task book).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::SystemTime;

use bae_model::{AuthorId, EventOrigin, Stage, StageEvent, SublayerId};
use egui::{Color32, RichText, Ui};

use crate::action::ids;
use crate::i18n::tr;
use crate::panel::{Panel, PanelContext};
use crate::theme::color;

/// One committed step.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    /// Sequence number (monotonic, starting at 1).
    pub seq: u64,
    /// Command title (English) or a description of the change.
    pub label: String,
    /// `None` for changes imported from collaborators without author info.
    pub author: Option<AuthorId>,
    pub origin: EventOrigin,
    /// Number of changed prims / attributes.
    pub changes: usize,
    pub time: SystemTime,
    /// The step to undo ([`bae_model::StageEvent::step`]).
    pub step: Option<u64>,
}

/// A bounded, thread-safe log of stage events (an app resource, `Arc<HistoryLog>`).
#[derive(Debug)]
pub struct HistoryLog {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    entries: VecDeque<HistoryEntry>,
    next_label: Option<String>,
    /// The undo group of the next event ([`HistoryLog::group_next`]).
    next_group: Option<u64>,
    /// The undo group of the newest entry.
    last_group: Option<u64>,
    seq: u64,
}

impl Default for HistoryLog {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryLog {
    /// Oldest entries are dropped beyond this many.
    pub const CAPACITY: usize = 1000;

    pub fn new() -> Self {
        HistoryLog {
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Label for the next recorded event (the command about to run).
    pub fn label_next(&self, label: impl Into<String>) {
        self.lock().next_label = Some(label.into());
    }

    /// The next event is a step of undo group `group` (one of the commands of
    /// a dialog's OK): it replaces the newest entry when that is of the same
    /// group, so the dialog shows as one entry.
    pub fn group_next(&self, group: u64) {
        self.lock().next_group = Some(group);
    }

    /// Record a stage event (call from `Stage::subscribe`). Empty events, layer
    /// stack changes without changes and a dialog's preview are skipped.
    pub fn record(&self, event: &StageEvent) {
        if event.origin == EventOrigin::Preview {
            // The label of the step that takes the preview back stays for it.
            return;
        }
        let mut inner = self.lock();
        let label = inner.next_label.take();
        let group = inner.next_group.take();
        if event.is_empty() {
            return;
        }
        if event.author.as_ref() == Some(&AuthorId::system()) {
            // What a save notes about the footage: nobody's step.
            inner.seq += 1;
            return;
        }
        if group.is_some() && inner.last_group == group {
            inner.seq += 1;
            let seq = inner.seq;
            if let Some(last) = inner.entries.back_mut() {
                last.seq = seq;
                last.changes = event.changes.len();
                last.time = SystemTime::now();
                if let Some(label) = label {
                    last.label = label;
                }
            }
            return;
        }
        let label = label.unwrap_or_else(|| describe(event));
        inner.seq += 1;
        let entry = HistoryEntry {
            seq: inner.seq,
            label,
            author: event.author.clone(),
            origin: event.origin,
            changes: event.changes.len(),
            time: SystemTime::now(),
            step: event.step,
        };
        inner.entries.push_back(entry);
        inner.last_group = group;
        while inner.entries.len() > Self::CAPACITY {
            inner.entries.pop_front();
        }
    }

    /// All entries, oldest first.
    pub fn entries(&self) -> Vec<HistoryEntry> {
        self.lock().entries.iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sequence number of the newest entry (0 when empty); cheap change check.
    pub fn last_seq(&self) -> u64 {
        self.lock().seq
    }

    /// Forget every entry (another project was opened). The sequence number still
    /// advances, so readers that compare [`HistoryLog::last_seq`] see a change.
    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.entries.clear();
        inner.next_label = None;
        inner.next_group = None;
        inner.last_group = None;
        inner.seq += 1;
    }
}

/// A label for events without a command title (remote imports, layer stack).
fn describe(event: &StageEvent) -> String {
    let what = match event.origin {
        EventOrigin::Remote => "Remote change",
        EventOrigin::Stack => "Layer stack change",
        EventOrigin::Undo => "Undo",
        EventOrigin::Redo => "Redo",
        EventOrigin::Local | EventOrigin::Preview => "Change",
    };
    // Translated here (the language is fixed at startup): the panel shows labels
    // through `tr`, which cannot translate a word followed by a path.
    let what = crate::i18n::tr(what);
    match event.changes.first() {
        Some(c) => format!("{what} {}", c.path()),
        None => what.to_owned(),
    }
}

/// The names people go by, by author (an app resource the shell keeps up
/// to date): what each recorded in the project's history (their
/// preferences' name for collaborators), else what their presence says
/// while they are online. People not in it show by their account name.
#[derive(Clone, Debug, Default)]
pub struct AuthorNames(
    std::sync::Arc<std::sync::RwLock<std::collections::BTreeMap<AuthorId, String>>>,
);

impl AuthorNames {
    /// Replace the names; whether they changed.
    pub fn set(&self, names: std::collections::BTreeMap<AuthorId, String>) -> bool {
        let mut current = self.0.write().unwrap();
        if *current == names {
            return false;
        }
        *current = names;
        true
    }

    pub fn get(&self, author: &AuthorId) -> Option<String> {
        self.0.read().unwrap().get(author).cloned()
    }

    /// The names of `resources` (none without the resource).
    pub fn of(resources: &bae_app::Resources) -> Self {
        resources.get::<AuthorNames>().cloned().unwrap_or_default()
    }
}

/// How an author is shown: "You", "Agent claude-01", or the user name.
pub fn author_label(author: Option<&AuthorId>, me: &AuthorId) -> (String, Color32) {
    author_label_named(author, me, None)
}

/// [`author_label`], people by the name they go by ([`AuthorNames`]) when
/// it is known, else by their account name.
pub fn author_label_named(
    author: Option<&AuthorId>,
    me: &AuthorId,
    names: Option<&AuthorNames>,
) -> (String, Color32) {
    if let Some(a) = author
        && a != me
        && !a.is_agent()
        && let Some(name) = names.and_then(|n| n.get(a))
    {
        return (name, color::TEXT_STRONG);
    }
    match author {
        None => (tr("Collaborator").to_owned(), color::TEXT_DIM),
        Some(a) if a == me => (tr("You").to_owned(), color::TEXT),
        Some(a) if a.is_agent() => (
            format!(
                "{} {}",
                tr("Agent"),
                a.as_str().trim_start_matches("agent:")
            ),
            color::ACCENT,
        ),
        Some(a) => (
            a.as_str().trim_start_matches("user:").to_owned(),
            color::TEXT_STRONG,
        ),
    }
}

/// The History panel (`"history"`): what everybody did, or one of them; an
/// agent's steps can be taken back one by one, and its sublayer turned off,
/// taken away or accepted.
#[derive(Default)]
pub struct HistoryPanel {
    /// Whose steps to show (`None`: everybody's).
    whose: Option<Whose>,
    last_seq: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Whose {
    Mine,
    Of(AuthorId),
}

/// A row: what was done, by whom, and the step to take it back.
struct Row<'a> {
    label: String,
    author: Option<&'a AuthorId>,
    step: Option<u64>,
}

impl Panel for HistoryPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(log) = cx.resources.get::<std::sync::Arc<HistoryLog>>() else {
            ui.weak(tr("No history."));
            return;
        };
        let entries = log.entries();
        let stage = cx.stage;
        let me = cx.author.clone();
        let names = AuthorNames::of(cx.resources);
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let undo = stage.can_undo(&me);
                    let redo = stage.can_redo(&me);
                    if ui
                        .add_enabled(undo, egui::Button::new(tr("Undo")))
                        .clicked()
                    {
                        cx.invoke(ids::UNDO);
                    }
                    if ui
                        .add_enabled(redo, egui::Button::new(tr("Redo")))
                        .clicked()
                    {
                        cx.invoke(ids::REDO);
                    }
                    ui.add_space(8.0);
                    self.choose(ui, &entries, stage, &me, &names);
                });
                let agent = match &self.whose {
                    Some(Whose::Of(who)) => agent_sublayer(stage, who),
                    _ => None,
                };
                if let Some(sublayer) = agent {
                    sublayer_row(ui, cx, &sublayer);
                }
                ui.add_space(4.0);
                let rows = self.rows(&entries, stage, &me);
                if rows.is_empty() {
                    ui.weak(tr("No history."));
                    return;
                }
                let stick = log.last_seq() != self.last_seq;
                self.last_seq = log.last_seq();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(stick)
                    .show(ui, |ui| {
                        for row in &rows {
                            entry_row(ui, cx, row, &me, &names);
                        }
                    });
            });
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        // (An agent is gone the next time; what is one's own is not.)
        Some(serde_json::json!({ "mine_only": self.whose == Some(Whose::Mine) }))
    }
}

impl HistoryPanel {
    pub fn from_state(state: Option<&serde_json::Value>) -> Self {
        let mine = state.is_some_and(|s| s["mine_only"] == true);
        HistoryPanel {
            whose: mine.then_some(Whose::Mine),
            last_seq: 0,
        }
    }

    /// Whose steps to show: everybody's, one's own, or those of one of the others.
    fn choose(
        &mut self,
        ui: &mut Ui,
        entries: &[HistoryEntry],
        stage: &Stage,
        me: &AuthorId,
        names: &AuthorNames,
    ) {
        let seen = entries.iter().filter_map(|e| e.author.as_ref());
        let agents = stage.layer_stack().iter().filter_map(agent_of);
        let others = seen.chain(stage.with_steps()).cloned().chain(agents);
        let mut others: Vec<AuthorId> = others
            .filter(|a| a != me && *a != AuthorId::system())
            .collect();
        others.sort();
        others.dedup();
        let label = |whose: &Option<Whose>| match whose {
            None => tr("Everyone").to_owned(),
            Some(Whose::Mine) => tr("You").to_owned(),
            Some(Whose::Of(who)) => author_label_named(Some(who), me, Some(names)).0,
        };
        let all = [None, Some(Whose::Mine)].into_iter();
        let all = all.chain(others.into_iter().map(|a| Some(Whose::Of(a))));
        let chosen = label(&self.whose);
        egui::ComboBox::from_id_salt("history_whose")
            .selected_text(chosen)
            .show_ui(ui, |ui| {
                for whose in all {
                    let text = label(&whose);
                    ui.selectable_value(&mut self.whose, whose, text);
                }
            });
    }

    fn rows<'a>(
        &'a self,
        entries: &'a [HistoryEntry],
        stage: &'a Stage,
        me: &'a AuthorId,
    ) -> Vec<Row<'a>> {
        let undoable = |author: Option<&AuthorId>, step: Option<u64>| {
            let author = author.filter(|a| a.is_agent())?;
            step.filter(|step| stage.undo_steps(author).any(|s| s == *step))
        };
        let of = match &self.whose {
            // What an agent can still take back, and the user with it.
            Some(Whose::Of(who)) if who.is_agent() => {
                let steps = stage.steps_by(who);
                let row = |(step, label): (u64, &str)| Row {
                    label: tr(label).to_owned(),
                    author: Some(who),
                    step: Some(step),
                };
                return steps.map(row).collect();
            }
            Some(Whose::Of(who)) => Some(who),
            Some(Whose::Mine) => Some(me),
            None => None,
        };
        let shown = entries
            .iter()
            .filter(|e| of.is_none() || e.author.as_ref() == of);
        let row = |e: &'a HistoryEntry| Row {
            label: match e.origin {
                EventOrigin::Undo => format!("{} {}", tr("Undo"), tr(&e.label)),
                EventOrigin::Redo => format!("{} {}", tr("Redo"), tr(&e.label)),
                _ => tr(&e.label).to_owned(),
            },
            author: e.author.as_ref(),
            step: undoable(e.author.as_ref(), e.step),
        };
        shown.map(row).collect()
    }
}

/// The agent that writes `id`.
fn agent_of(id: &SublayerId) -> Option<AuthorId> {
    let name = id.as_str().strip_prefix("agent/")?;
    AuthorId::new(&format!("agent:{}", name.split('/').next()?)).ok()
}

/// The sublayer `agent` writes, if there is something in it.
fn agent_sublayer(stage: &Stage, agent: &AuthorId) -> Option<SublayerId> {
    let name = agent.as_str().strip_prefix("agent:")?;
    let id = SublayerId::new(&format!("agent/{}", name.to_ascii_lowercase())).ok()?;
    stage.sublayer(&id).filter(|l| !l.is_empty()).map(|_| id)
}

/// All an agent did at once: turned off (as if it were not there, until turned
/// on again), taken away, or accepted into the user's own.
fn sublayer_row(ui: &mut Ui, cx: &mut PanelContext<'_>, id: &SublayerId) {
    let hidden = cx.stage.is_hidden(id);
    ui.horizontal(|ui| {
        let (text, tip) = match hidden {
            false => (
                "Turn Off",
                "Show, render and export the project as if the agent had done nothing, until it is turned on again",
            ),
            true => ("Turn On", "Show what the agent did again"),
        };
        if ui.button(tr(text)).on_hover_text(tr(tip)).clicked() {
            let params = serde_json::json!({ "sublayer": id, "hide": !hidden });
            cx.invoke_with(ids::HIDE_SUBLAYER, params);
        }
        let all = serde_json::json!({ "sublayer": id });
        let tip = tr("Take away everything in the agent’s sublayer. Undo brings it back.");
        if ui.button(tr("Reject All")).on_hover_text(tip).clicked() {
            cx.invoke_with(crate::agent::ids::REJECT, all.clone());
        }
        let tip = tr("Make everything in the agent’s sublayer yours");
        if ui.button(tr("Accept All")).on_hover_text(tip).clicked() {
            cx.invoke_with(crate::agent::ids::ACCEPT, all);
        }
    });
}

fn entry_row(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    row: &Row<'_>,
    me: &AuthorId,
    names: &AuthorNames,
) {
    let (who, who_color) = author_label_named(row.author, me, Some(names));
    ui.horizontal(|ui| {
        ui.label(RichText::new(&row.label).color(color::TEXT));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let (Some(step), Some(author)) = (row.step, row.author) {
                let tip = tr(
                    "Take back this step alone. What was changed since stays; Undo gives it back.",
                );
                let button = ui.small_button(tr("Undo This Step"));
                if button.on_hover_text(tip).clicked() {
                    let params = serde_json::json!({ "author": author, "step": step });
                    cx.invoke_with(ids::UNDO_STEP, params);
                }
            }
            ui.label(RichText::new(who).size(10.5).color(who_color));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::CommandRegistry;

    #[test]
    fn records_labels_authors_and_origins() {
        let log = std::sync::Arc::new(HistoryLog::new());
        let mut stage = Stage::new();
        {
            let log = log.clone();
            stage.subscribe(move |e| log.record(e));
        }
        let registry = CommandRegistry::with_builtins();
        let agent = AuthorId::new("agent:claude-01").unwrap();
        let me = AuthorId::new("user:me").unwrap();
        log.label_next("New Composition");
        registry
            .execute(
                &mut stage,
                &me,
                "prim.create",
                serde_json::json!({ "path": "/Comp1", "prim_type": "Comp" }),
            )
            .unwrap();
        registry
            .execute(
                &mut stage,
                &agent,
                "prim.create",
                serde_json::json!({ "path": "/Comp2", "prim_type": "Comp" }),
            )
            .unwrap();
        stage.undo(&me);
        let entries = log.entries();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].label, "New Composition");
        assert_eq!(entries[0].author.as_ref(), Some(&me));
        assert_eq!(entries[1].author.as_ref(), Some(&agent));
        assert!(entries[1].label.contains("/Comp2"), "{}", entries[1].label);
        assert_eq!(entries[2].origin, EventOrigin::Undo);
        assert_eq!(author_label(Some(&agent), &me).0, "Agent claude-01");
        assert_eq!(author_label(Some(&me), &me).0, "You");
        // Opening another project clears the log; the sequence still advances.
        let seq = log.last_seq();
        log.label_next("dangling");
        log.clear();
        assert!(log.is_empty());
        assert!(log.last_seq() > seq);
        stage.undo(&agent);
        assert_ne!(log.entries()[0].label, "dangling");
    }

    /// Everybody's steps, or one's: an agent's that it can still undo have a
    /// button, the user's have not (they have Undo).
    #[test]
    fn an_agents_steps_can_be_taken_back_one_by_one() {
        let log = std::sync::Arc::new(HistoryLog::new());
        let mut stage = Stage::new();
        let own = SublayerId::new("agent/claude").unwrap();
        stage.create_sublayer(own.clone(), 0).unwrap();
        {
            let log = log.clone();
            stage.subscribe(move |e| log.record(e));
        }
        let registry = CommandRegistry::with_builtins();
        let agent = AuthorId::new("agent:claude").unwrap();
        let me = AuthorId::new("user:me").unwrap();
        for (who, path) in [(&agent, "/A"), (&me, "/B"), (&agent, "/C")] {
            let target = if who.is_agent() {
                own.clone()
            } else {
                SublayerId::root()
            };
            stage.set_edit_target(&target).unwrap();
            let params = serde_json::json!({ "path": path, "prim_type": "Comp" });
            registry
                .execute(&mut stage, who, "prim.create", params)
                .unwrap();
        }
        let mut panel = HistoryPanel::default();
        let rows = |panel: &HistoryPanel, stage: &Stage| -> Vec<Option<u64>> {
            let entries = log.entries();
            let rows = panel.rows(&entries, stage, &me);
            rows.iter().map(|r| r.step).collect()
        };
        let steps: Vec<u64> = stage.undo_steps(&agent).collect();
        assert_eq!(rows(&panel, &stage), [Some(steps[0]), None, Some(steps[1])]);
        panel.whose = Some(Whose::Of(agent.clone()));
        assert_eq!(rows(&panel, &stage), [Some(steps[0]), Some(steps[1])]);
        assert_eq!(agent_sublayer(&stage, &agent), Some(own.clone()));
        assert_eq!(agent_of(&own), Some(agent.clone()));
        stage.undo_step(&me, "one", &agent, steps[0]).unwrap();
        assert_eq!(rows(&panel, &stage), [Some(steps[1])]);
        panel.whose = Some(Whose::Mine);
        assert_eq!(rows(&panel, &stage), [None, None]);
        assert_eq!(panel.save_state().unwrap()["mine_only"], true);
        panel.whose = None;
        assert_eq!(rows(&panel, &stage), [None, None, Some(steps[1]), None]);
    }

    /// The commands of a dialog's OK are one entry, named by the command; its
    /// live preview is none, cancelled or not.
    #[test]
    fn a_dialog_is_one_entry_and_its_preview_none() {
        let log = std::sync::Arc::new(HistoryLog::new());
        let mut stage = Stage::new();
        {
            let log = log.clone();
            stage.subscribe(move |e| log.record(e));
        }
        let registry = CommandRegistry::with_builtins();
        let me = AuthorId::new("user:me").unwrap();
        let group = bae_model::UndoGroup::new();
        let id = serde_json::to_value(group).unwrap().as_u64().unwrap();
        let mut preview = serde_json::json!({ "path": "/P", "prim_type": "Comp" });
        preview[bae_model::PREVIEW] = true.into();
        for _ in 0..2 {
            registry
                .execute(&mut stage, &me, "prim.create", preview.clone())
                .unwrap();
            stage.end_preview().unwrap();
        }
        assert!(log.is_empty(), "{:?}", log.entries());
        // Left open: OK's first command takes it back.
        registry
            .execute(&mut stage, &me, "prim.create", preview)
            .unwrap();
        let mut create = |path: &str| {
            log.label_next("Camera Settings");
            log.group_next(id);
            let mut params = serde_json::json!({ "path": path, "prim_type": "Comp" });
            params[bae_model::UNDO_GROUP] = serde_json::json!(group);
            registry
                .execute(&mut stage, &me, "prim.create", params)
                .unwrap();
        };
        create("/A");
        create("/B");
        assert_eq!(log.len(), 1);
        assert_eq!(log.entries()[0].label, "Camera Settings");
        stage.undo(&me).unwrap();
        assert!(!stage.can_undo(&me), "one step");
    }
}
