use collections::{HashMap, HashSet};
use editor::{Editor, EditorEvent};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window,
};
use i18n::t;
use language::Point;
use project::{Project, ProjectPath};
use theme::ActiveTheme;
use ui::{
    Button, ButtonSize, ButtonStyle, Color, Icon, IconButton, IconName, IconSize, Label, LabelSize,
    Tooltip, h_flex, prelude::*, v_flex,
};
use util::ResultExt;
use workspace::{Event as WorkspaceEvent, Workspace};

#[derive(Clone)]
struct ProblemItem {
    severity: lsp::DiagnosticSeverity,
    message: String,
    row: u32,
    column: u32,
}

pub struct ProblemsView {
    project: Entity<Project>,
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    filter_editor: Entity<Editor>,
    filter_query: String,
    show_errors: bool,
    show_warnings: bool,
    active_file_only: bool,
    active_file_path: Option<ProjectPath>,
    error_files: Vec<(ProjectPath, usize)>,
    warning_files: Vec<(ProjectPath, usize)>,
    total_errors: usize,
    total_warnings: usize,
    errors_expanded: bool,
    warnings_expanded: bool,
    expanded_error_files: HashSet<ProjectPath>,
    expanded_warning_files: HashSet<ProjectPath>,
    file_entries: HashMap<ProjectPath, Vec<ProblemItem>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for ProblemsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ProblemsView {
    pub fn new(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_editor = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text(&t!("Filter problems (file or message)…"), window, cx);
            editor
        });

        let mut subscriptions = Vec::new();

        subscriptions.push(cx.subscribe_in(
            &project,
            window,
            |this, _, event, _, cx| match event {
                project::Event::DiagnosticsUpdated { paths, .. } => {
                    this.refresh_summaries(cx);
                    let searching = !this.filter_query.is_empty();
                    for path in paths {
                        if searching
                            || this.expanded_error_files.contains(path)
                            || this.expanded_warning_files.contains(path)
                        {
                            this.load_file_diagnostics(path.clone(), cx);
                        } else {
                            this.file_entries.remove(path);
                        }
                    }
                    cx.notify();
                }
                project::Event::DiskBasedDiagnosticsFinished { .. } => {
                    this.refresh_summaries(cx);
                    if !this.filter_query.is_empty() {
                        this.ensure_diagnostics_loaded(cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe(&filter_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                let query = editor.read(cx).text(cx).trim().to_lowercase();
                if this.filter_query != query {
                    this.filter_query = query;
                    if !this.filter_query.is_empty() {
                        this.ensure_diagnostics_loaded(cx);
                    }
                    cx.notify();
                }
            }
        }));

        let active_file_path = if let Some(workspace_entity) = workspace.upgrade() {
            subscriptions.push(cx.subscribe_in(
                &workspace_entity,
                window,
                |this, workspace, event, _, cx| {
                    if matches!(event, WorkspaceEvent::ActiveItemChanged) {
                        let next_path = workspace
                            .read(cx)
                            .active_item(cx)
                            .and_then(|item| item.project_path(cx));
                        if this.active_file_path != next_path {
                            this.active_file_path = next_path;
                            if this.active_file_only && !this.filter_query.is_empty() {
                                this.ensure_diagnostics_loaded(cx);
                            }
                            cx.notify();
                        }
                    }
                },
            ));
            workspace_entity
                .read(cx)
                .active_item(cx)
                .and_then(|item| item.project_path(cx))
        } else {
            None
        };

        let mut this = Self {
            project,
            workspace,
            focus_handle: cx.focus_handle(),
            filter_editor,
            filter_query: String::new(),
            show_errors: true,
            show_warnings: true,
            active_file_only: false,
            active_file_path,
            error_files: Vec::new(),
            warning_files: Vec::new(),
            total_errors: 0,
            total_warnings: 0,
            errors_expanded: false,
            warnings_expanded: false,
            expanded_error_files: HashSet::default(),
            expanded_warning_files: HashSet::default(),
            file_entries: HashMap::default(),
            _subscriptions: subscriptions,
        };
        this.refresh_summaries(cx);
        this
    }

    pub fn set_filter_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_editor.update(cx, |editor, cx| {
            editor.set_text(query, window, cx);
        });
        let normalized = query.trim().to_lowercase();
        if self.filter_query != normalized {
            self.filter_query = normalized;
            if !self.filter_query.is_empty() {
                self.ensure_diagnostics_loaded(cx);
            }
            cx.notify();
        }
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_errors = true;
        self.show_warnings = true;
        self.active_file_only = false;
        self.set_filter_query("", window, cx);
        cx.notify();
    }

    pub fn toggle_errors(&mut self, cx: &mut Context<Self>) {
        self.show_errors = !self.show_errors;
        cx.notify();
    }

    pub fn toggle_warnings(&mut self, cx: &mut Context<Self>) {
        self.show_warnings = !self.show_warnings;
        cx.notify();
    }

    pub fn toggle_active_file_only(&mut self, cx: &mut Context<Self>) {
        self.active_file_only = !self.active_file_only;
        if let Some(workspace_entity) = self.workspace.upgrade() {
            self.active_file_path = workspace_entity
                .read(cx)
                .active_item(cx)
                .and_then(|item| item.project_path(cx));
        }
        if !self.filter_query.is_empty() {
            self.ensure_diagnostics_loaded(cx);
        }
        cx.notify();
    }

    pub fn toggle_expand_all(&mut self, cx: &mut Context<Self>) {
        if self.any_section_expanded() {
            self.errors_expanded = false;
            self.warnings_expanded = false;
            self.expanded_error_files.clear();
            self.expanded_warning_files.clear();
        } else {
            let error_files = self.filtered_files(lsp::DiagnosticSeverity::ERROR);
            let warning_files = self.filtered_files(lsp::DiagnosticSeverity::WARNING);

            if self.show_errors && !error_files.is_empty() {
                self.errors_expanded = true;
                for (path, _) in error_files {
                    self.expanded_error_files.insert(path.clone());
                    if !self.file_entries.contains_key(&path) {
                        self.load_file_diagnostics(path, cx);
                    }
                }
            }
            if self.show_warnings && !warning_files.is_empty() {
                self.warnings_expanded = true;
                for (path, _) in warning_files {
                    self.expanded_warning_files.insert(path.clone());
                    if !self.file_entries.contains_key(&path) {
                        self.load_file_diagnostics(path, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn filtered_counts(&self) -> (usize, usize) {
        let errors = if self.show_errors {
            self.filtered_files(lsp::DiagnosticSeverity::ERROR)
                .iter()
                .map(|(_, count)| *count)
                .sum()
        } else {
            0
        };
        let warnings = if self.show_warnings {
            self.filtered_files(lsp::DiagnosticSeverity::WARNING)
                .iter()
                .map(|(_, count)| *count)
                .sum()
        } else {
            0
        };
        (errors, warnings)
    }

    fn has_active_filters(&self) -> bool {
        !self.filter_query.is_empty()
            || !self.show_errors
            || !self.show_warnings
            || self.active_file_only
    }

    fn any_section_expanded(&self) -> bool {
        (self.show_errors && self.errors_expanded)
            || (self.show_warnings && self.warnings_expanded)
            || !self.expanded_error_files.is_empty()
            || !self.expanded_warning_files.is_empty()
    }

    fn ensure_diagnostics_loaded(&mut self, cx: &mut Context<Self>) {
        let mut paths_to_load = Vec::new();
        for (path, _) in self.error_files.iter().chain(self.warning_files.iter()) {
            if self.active_file_only && self.active_file_path.as_ref() != Some(path) {
                continue;
            }
            if !self.file_entries.contains_key(path) && !paths_to_load.contains(path) {
                paths_to_load.push(path.clone());
            }
        }
        for path in paths_to_load {
            self.load_file_diagnostics(path, cx);
        }
    }

    fn path_matches_query(&self, path: &ProjectPath) -> bool {
        !self.filter_query.is_empty()
            && path
                .path
                .as_unix_str()
                .to_lowercase()
                .contains(&self.filter_query)
    }

    fn filtered_files(&self, severity: lsp::DiagnosticSeverity) -> Vec<(ProjectPath, usize)> {
        let source = if severity == lsp::DiagnosticSeverity::ERROR {
            &self.error_files
        } else {
            &self.warning_files
        };

        source
            .iter()
            .filter_map(|(path, count)| {
                if self.active_file_only && self.active_file_path.as_ref() != Some(path) {
                    return None;
                }
                if self.filter_query.is_empty() || self.path_matches_query(path) {
                    return Some((path.clone(), *count));
                }
                let entries = self.file_entries.get(path)?;
                let matched = entries
                    .iter()
                    .filter(|entry| {
                        entry.severity == severity
                            && entry.message.to_lowercase().contains(&self.filter_query)
                    })
                    .count();
                (matched > 0).then(|| (path.clone(), matched))
            })
            .collect()
    }

    fn refresh_summaries(&mut self, cx: &App) {
        let mut error_files = Vec::new();
        let mut warning_files = Vec::new();
        let mut total_errors = 0;
        let mut total_warnings = 0;

        for (path, _, summary) in self.project.read(cx).diagnostic_summaries(false, cx) {
            if summary.error_count > 0 {
                total_errors += summary.error_count;
                error_files.push((path.clone(), summary.error_count));
            }
            if summary.warning_count > 0 {
                total_warnings += summary.warning_count;
                warning_files.push((path, summary.warning_count));
            }
        }

        error_files.sort_by(|a, b| a.0.path.cmp(&b.0.path));
        warning_files.sort_by(|a, b| a.0.path.cmp(&b.0.path));

        self.error_files = error_files;
        self.warning_files = warning_files;
        self.total_errors = total_errors;
        self.total_warnings = total_warnings;
    }

    fn load_file_diagnostics(&mut self, path: ProjectPath, cx: &mut Context<Self>) {
        let project = self.project.clone();
        cx.spawn(async move |this, cx| {
            let buffer = project
                .update(cx, |project, cx| project.open_buffer(path.clone(), cx))
                .await
                .log_err()?;
            let items = buffer.read_with(cx, |buffer, _| {
                let snapshot = buffer.snapshot();
                snapshot
                    .diagnostics_in_range::<_, Point>(Point::zero()..snapshot.max_point(), false)
                    .filter(|entry| {
                        entry.diagnostic.is_primary
                            && matches!(
                                entry.diagnostic.severity,
                                lsp::DiagnosticSeverity::ERROR | lsp::DiagnosticSeverity::WARNING
                            )
                    })
                    .map(|entry| ProblemItem {
                        severity: entry.diagnostic.severity,
                        message: entry
                            .diagnostic
                            .message
                            .as_str()
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .trim()
                            .to_string(),
                        row: entry.range.start.row,
                        column: entry.range.start.column,
                    })
                    .collect::<Vec<_>>()
            });
            this.update(cx, |this, cx| {
                this.file_entries.insert(path, items);
                cx.notify();
            })
            .ok();
            Some(())
        })
        .detach();
    }

    fn open_problem(
        &self,
        path: ProjectPath,
        row: u32,
        column: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        cx.spawn_in(window, async move |_, cx| {
            let item = workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.open_path(path, None, true, window, cx)
                })?
                .await?;
            if let Some(editor) = item.downcast::<Editor>() {
                editor
                    .update_in(cx, |editor, window, cx| {
                        editor.go_to_singleton_buffer_point(Point::new(row, column), window, cx);
                    })
                    .ok();
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = cx.theme().colors();
        let border_color = colors.border_variant;
        let selected_bg = colors.element_selected;
        let hover_bg = colors.element_hover;
        let any_expanded = self.any_section_expanded();

        let filter_box = h_flex()
            .flex_1()
            .min_w_0()
            .px_1p5()
            .py_0p5()
            .gap_1()
            .items_center()
            .rounded_sm()
            .border_1()
            .border_color(border_color)
            .bg(colors.editor_background)
            .child(
                Icon::new(IconName::Filter)
                    .size(IconSize::XSmall)
                    .color(Color::Muted),
            )
            .child(div().flex_1().min_w_0().child(self.filter_editor.clone()))
            .when(!self.filter_query.is_empty(), |this| {
                this.child(
                    IconButton::new("problems-clear-filter", IconName::Close)
                        .icon_size(IconSize::XSmall)
                        .tooltip(Tooltip::text(t!("Clear Filter")))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_filter_query("", window, cx);
                        })),
                )
            });

        let errors_toggle =
            h_flex()
                .id("problems-toggle-errors")
                .px_1p5()
                .py_0p5()
                .gap_1()
                .items_center()
                .rounded_sm()
                .cursor_pointer()
                .when(self.show_errors, |this| this.bg(selected_bg))
                .hover(move |style| style.bg(hover_bg))
                .tooltip(Tooltip::text(t!("Toggle Errors")))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_errors(cx);
                }))
                .child(Icon::new(IconName::XCircle).size(IconSize::XSmall).color(
                    if self.show_errors {
                        Color::Error
                    } else {
                        Color::Muted
                    },
                ))
                .child(
                    Label::new(format!("{}", self.total_errors))
                        .size(LabelSize::XSmall)
                        .color(if self.show_errors {
                            Color::Default
                        } else {
                            Color::Muted
                        }),
                );

        let warnings_toggle = h_flex()
            .id("problems-toggle-warnings")
            .px_1p5()
            .py_0p5()
            .gap_1()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .when(self.show_warnings, |this| this.bg(selected_bg))
            .hover(move |style| style.bg(hover_bg))
            .tooltip(Tooltip::text(t!("Toggle Warnings")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_warnings(cx);
            }))
            .child(Icon::new(IconName::Warning).size(IconSize::XSmall).color(
                if self.show_warnings {
                    Color::Warning
                } else {
                    Color::Muted
                },
            ))
            .child(
                Label::new(format!("{}", self.total_warnings))
                    .size(LabelSize::XSmall)
                    .color(if self.show_warnings {
                        Color::Default
                    } else {
                        Color::Muted
                    }),
            );

        let active_file_toggle = IconButton::new("problems-active-file-only", IconName::File)
            .icon_size(IconSize::Small)
            .toggle_state(self.active_file_only)
            .tooltip(Tooltip::text(t!("Show Active File Only")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_active_file_only(cx);
            }));

        let expand_collapse_button = IconButton::new(
            "problems-expand-collapse-all",
            if any_expanded {
                IconName::ListCollapse
            } else {
                IconName::ExpandVertical
            },
        )
        .icon_size(IconSize::Small)
        .tooltip(Tooltip::text(if any_expanded {
            t!("Collapse All")
        } else {
            t!("Expand All")
        }))
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_expand_all(cx);
        }));

        h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(border_color)
            .child(filter_box)
            .child(errors_toggle)
            .child(warnings_toggle)
            .child(active_file_toggle)
            .child(expand_collapse_button)
    }

    fn render_section(
        &self,
        id_prefix: &'static str,
        title: SharedString,
        severity: lsp::DiagnosticSeverity,
        icon: IconName,
        color: Color,
        total: usize,
        expanded: bool,
        files: &[(ProjectPath, usize)],
        expanded_files: &HashSet<ProjectPath>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_error = severity == lsp::DiagnosticSeverity::ERROR;
        let hover_bg = cx.theme().colors().element_hover;
        let searching = !self.filter_query.is_empty();
        let section_expanded = expanded || searching;

        let header = h_flex()
            .id(SharedString::from(format!("{id_prefix}-section-header")))
            .w_full()
            .px_2()
            .py_1()
            .gap_1p5()
            .items_center()
            .rounded_sm()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |this, _, _, cx| {
                if is_error {
                    this.errors_expanded = !this.errors_expanded;
                } else {
                    this.warnings_expanded = !this.warnings_expanded;
                }
                cx.notify();
            }))
            .child(
                Icon::new(if section_expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(IconSize::XSmall)
                .color(Color::Muted),
            )
            .child(Icon::new(icon).size(IconSize::Small).color(color))
            .child(Label::new(title).size(LabelSize::Small))
            .child(
                Label::new(format!("{total}"))
                    .size(LabelSize::XSmall)
                    .color(Color::Muted),
            );

        let mut section = v_flex().w_full().child(header);

        if section_expanded {
            for (file_ix, (path, count)) in files.iter().enumerate() {
                let file_expanded = searching || expanded_files.contains(path);
                let toggle_path = path.clone();
                let file_label = path.path.as_unix_str().to_string();
                let path_matches = self.path_matches_query(path);

                let file_row = h_flex()
                    .id(SharedString::from(format!("{id_prefix}-file-{file_ix}")))
                    .w_full()
                    .pl_5()
                    .pr_2()
                    .py_0p5()
                    .gap_1p5()
                    .items_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let set = if is_error {
                            &mut this.expanded_error_files
                        } else {
                            &mut this.expanded_warning_files
                        };
                        if set.contains(&toggle_path) {
                            set.remove(&toggle_path);
                        } else {
                            set.insert(toggle_path.clone());
                            this.load_file_diagnostics(toggle_path.clone(), cx);
                        }
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if file_expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(IconSize::XSmall)
                        .color(Color::Muted),
                    )
                    .child(Label::new(file_label).size(LabelSize::Small))
                    .child(
                        Label::new(format!("{count}"))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    );

                section = section.child(file_row);

                if file_expanded {
                    if let Some(entries) = self.file_entries.get(path) {
                        for (item_ix, item) in entries
                            .iter()
                            .filter(|entry| {
                                entry.severity == severity
                                    && (!searching
                                        || path_matches
                                        || entry
                                            .message
                                            .to_lowercase()
                                            .contains(&self.filter_query))
                            })
                            .enumerate()
                        {
                            let open_path = path.clone();
                            let row = item.row;
                            let column = item.column;
                            let item_row = h_flex()
                                .id(SharedString::from(format!(
                                    "{id_prefix}-item-{file_ix}-{item_ix}"
                                )))
                                .w_full()
                                .pl_9()
                                .pr_2()
                                .py_0p5()
                                .gap_1p5()
                                .items_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_problem(open_path.clone(), row, column, window, cx);
                                }))
                                .child(Icon::new(icon).size(IconSize::XSmall).color(color))
                                .child(
                                    Label::new(item.message.clone())
                                        .size(LabelSize::Small)
                                        .truncate(),
                                )
                                .child(
                                    Label::new(format!("Ln {}, Col {}", row + 1, column + 1))
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted),
                                );
                            section = section.child(item_row);
                        }
                    } else {
                        section = section.child(
                            h_flex().pl_9().py_0p5().child(
                                Label::new(t!("Loading…"))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            ),
                        );
                    }
                }
            }
        }

        section
    }
}

impl Render for ProblemsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.total_errors == 0 && self.total_warnings == 0 && !self.has_active_filters() {
            return v_flex()
                .id("problems-view-empty")
                .track_focus(&self.focus_handle)
                .size_full()
                .justify_center()
                .items_center()
                .bg(cx.theme().colors().panel_background)
                .child(Label::new(t!("No problems in workspace")).color(Color::Muted))
                .into_any_element();
        }

        let error_files = if self.show_errors {
            self.filtered_files(lsp::DiagnosticSeverity::ERROR)
        } else {
            Vec::new()
        };
        let warning_files = if self.show_warnings {
            self.filtered_files(lsp::DiagnosticSeverity::WARNING)
        } else {
            Vec::new()
        };
        let filtered_errors: usize = error_files.iter().map(|(_, count)| *count).sum();
        let filtered_warnings: usize = warning_files.iter().map(|(_, count)| *count).sum();

        let toolbar = self.render_toolbar(cx);

        let body = if filtered_errors == 0 && filtered_warnings == 0 {
            v_flex()
                .flex_1()
                .w_full()
                .justify_center()
                .items_center()
                .gap_1p5()
                .child(Label::new(t!("No matching problems")).color(Color::Muted))
                .when(self.has_active_filters(), |this| {
                    this.child(
                        Button::new("problems-reset-filters", t!("Clear Filters"))
                            .size(ButtonSize::Compact)
                            .style(ButtonStyle::Subtle)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_filters(window, cx);
                            })),
                    )
                })
                .into_any_element()
        } else {
            v_flex()
                .id("problems-view-list")
                .flex_1()
                .w_full()
                .overflow_y_scroll()
                .p_1()
                .gap_0p5()
                .when(filtered_errors > 0, |this| {
                    this.child(self.render_section(
                        "errors",
                        t!("Errors"),
                        lsp::DiagnosticSeverity::ERROR,
                        IconName::XCircle,
                        Color::Error,
                        filtered_errors,
                        self.errors_expanded,
                        &error_files,
                        &self.expanded_error_files,
                        cx,
                    ))
                })
                .when(filtered_warnings > 0, |this| {
                    this.child(self.render_section(
                        "warnings",
                        t!("Warnings"),
                        lsp::DiagnosticSeverity::WARNING,
                        IconName::Warning,
                        Color::Warning,
                        filtered_warnings,
                        self.warnings_expanded,
                        &warning_files,
                        &self.expanded_warning_files,
                        cx,
                    ))
                })
                .into_any_element()
        };

        v_flex()
            .id("problems-view")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().panel_background)
            .child(toolbar)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lsp::LanguageServerId;
    use project::FakeFs;
    use serde_json::json;
    use settings::SettingsStore;
    use util::path;
    use workspace::MultiWorkspace;

    fn init_problems_test(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings_store = SettingsStore::test(cx);
            cx.set_global(settings_store);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            crate::init(cx);
            editor::init(cx);
        });
    }

    #[gpui::test]
    async fn test_problems_view_filtering_and_toggles(cx: &mut TestAppContext) {
        init_problems_test(cx);

        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(
            path!("/project"),
            json!({
                "main.go": "package main
func main() {
	unused := 1
	badCall()
}
",
                "util.go": "package main
func helper() {
	deprecated()
}
",
            }),
        )
        .await;

        let project = Project::test(fs.clone(), [path!("/project").as_ref()], cx).await;
        let lsp_store = project.read_with(cx, |project, _| project.lsp_store());
        let window =
            cx.add_window(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        let workspace = window
            .read_with(cx, |multi_workspace, _| multi_workspace.workspace().clone())
            .unwrap();

        let main_uri = lsp::Uri::from_file_path(path!("/project/main.go")).unwrap();
        let util_uri = lsp::Uri::from_file_path(path!("/project/util.go")).unwrap();
        let server_id = LanguageServerId(0);

        lsp_store.update(cx, |lsp_store, cx| {
            lsp_store
                .update_diagnostics(
                    server_id,
                    lsp::PublishDiagnosticsParams {
                        uri: main_uri,
                        diagnostics: vec![
                            lsp::Diagnostic {
                                range: lsp::Range::new(
                                    lsp::Position::new(3, 1),
                                    lsp::Position::new(3, 8),
                                ),
                                severity: Some(lsp::DiagnosticSeverity::ERROR),
                                message: lsp::DiagnosticMessage::from("undefined: badCall"),
                                ..Default::default()
                            },
                            lsp::Diagnostic {
                                range: lsp::Range::new(
                                    lsp::Position::new(2, 1),
                                    lsp::Position::new(2, 7),
                                ),
                                severity: Some(lsp::DiagnosticSeverity::WARNING),
                                message: lsp::DiagnosticMessage::from("unused variable"),
                                ..Default::default()
                            },
                        ],
                        version: None,
                    },
                    None,
                    language::DiagnosticSourceKind::Pushed,
                    &[],
                    cx,
                )
                .unwrap();
            lsp_store
                .update_diagnostics(
                    server_id,
                    lsp::PublishDiagnosticsParams {
                        uri: util_uri,
                        diagnostics: vec![lsp::Diagnostic {
                            range: lsp::Range::new(
                                lsp::Position::new(2, 1),
                                lsp::Position::new(2, 11),
                            ),
                            severity: Some(lsp::DiagnosticSeverity::WARNING),
                            message: lsp::DiagnosticMessage::from("deprecated helper call"),
                            ..Default::default()
                        }],
                        version: None,
                    },
                    None,
                    language::DiagnosticSourceKind::Pushed,
                    &[],
                    cx,
                )
                .unwrap();
        });
        cx.run_until_parked();

        let problems_view = cx.new_window_entity(|window, cx| {
            ProblemsView::new(project.clone(), workspace.downgrade(), window, cx)
        });

        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (1, 2));
        });

        problems_view.update(cx, |view, cx| view.toggle_warnings(cx));
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (1, 0));
        });

        problems_view.update(cx, |view, cx| {
            view.toggle_warnings(cx);
            view.toggle_errors(cx);
        });
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (0, 2));
        });

        problems_view.update_in(cx, |view, window, cx| {
            view.toggle_errors(cx);
            view.set_filter_query("DEPRECATED", window, cx);
        });
        cx.run_until_parked();
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (0, 1));
        });

        problems_view.update_in(cx, |view, window, cx| {
            view.set_filter_query("main.go", window, cx);
        });
        cx.run_until_parked();
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (1, 1));
        });

        problems_view.update_in(cx, |view, window, cx| {
            view.clear_filters(window, cx);
        });
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (1, 2));
        });

        let worktree_id = project.read_with(cx, |project, cx| {
            project.worktrees(cx).next().unwrap().read(cx).id()
        });
        let util_path = ProjectPath {
            worktree_id,
            path: util::rel_path::rel_path("util.go").into(),
        };
        workspace
            .update_in(cx, |workspace, window, cx| {
                workspace.open_path(util_path, None, true, window, cx)
            })
            .await
            .unwrap();
        cx.run_until_parked();

        problems_view.update(cx, |view, cx| view.toggle_active_file_only(cx));
        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (0, 1));
        });

        let main_path = ProjectPath {
            worktree_id,
            path: util::rel_path::rel_path("main.go").into(),
        };
        workspace
            .update_in(cx, |workspace, window, cx| {
                workspace.open_path(main_path, None, true, window, cx)
            })
            .await
            .unwrap();
        cx.run_until_parked();

        problems_view.read_with(cx, |view, _| {
            assert_eq!(view.filtered_counts(), (1, 1));
        });

        problems_view.update(cx, |view, cx| view.toggle_expand_all(cx));
        cx.run_until_parked();
        problems_view.read_with(cx, |view, _| {
            assert!(view.errors_expanded);
            assert!(view.warnings_expanded);
            assert_eq!(view.expanded_error_files.len(), 1);
            assert_eq!(view.expanded_warning_files.len(), 1);
        });

        problems_view.update(cx, |view, cx| view.toggle_expand_all(cx));
        problems_view.read_with(cx, |view, _| {
            assert!(!view.errors_expanded);
            assert!(!view.warnings_expanded);
            assert!(view.expanded_error_files.is_empty());
            assert!(view.expanded_warning_files.is_empty());
        });
    }
}
