use collections::{HashMap, HashSet};
use editor::Editor;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window,
};
use i18n::t;
use language::Point;
use project::{Project, ProjectPath};
use theme::ActiveTheme;
use ui::{Color, Icon, IconName, IconSize, Label, LabelSize, h_flex, prelude::*, v_flex};
use util::ResultExt;
use workspace::Workspace;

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
    error_files: Vec<(ProjectPath, usize)>,
    warning_files: Vec<(ProjectPath, usize)>,
    total_errors: usize,
    total_warnings: usize,
    errors_expanded: bool,
    warnings_expanded: bool,
    expanded_error_files: HashSet<ProjectPath>,
    expanded_warning_files: HashSet<ProjectPath>,
    file_entries: HashMap<ProjectPath, Vec<ProblemItem>>,
    _subscription: Subscription,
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
        let subscription = cx.subscribe_in(&project, window, |this, _, event, _, cx| match event {
            project::Event::DiagnosticsUpdated { paths, .. } => {
                this.refresh_summaries(cx);
                for path in paths {
                    if this.expanded_error_files.contains(path)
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
                cx.notify();
            }
            _ => {}
        });

        let mut this = Self {
            project,
            workspace,
            focus_handle: cx.focus_handle(),
            error_files: Vec::new(),
            warning_files: Vec::new(),
            total_errors: 0,
            total_warnings: 0,
            errors_expanded: false,
            warnings_expanded: false,
            expanded_error_files: HashSet::default(),
            expanded_warning_files: HashSet::default(),
            file_entries: HashMap::default(),
            _subscription: subscription,
        };
        this.refresh_summaries(cx);
        this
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
                Icon::new(if expanded {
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
                Label::new(format!("({total})"))
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            );

        let mut section = v_flex().w_full().child(header);

        if expanded {
            for (file_ix, (path, count)) in files.iter().enumerate() {
                let file_expanded = expanded_files.contains(path);
                let toggle_path = path.clone();
                let file_label = path.path.as_unix_str().to_string();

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
                            .filter(|entry| entry.severity == severity)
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
        if self.total_errors == 0 && self.total_warnings == 0 {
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

        let errors_section = self.render_section(
            "errors",
            t!("Errors"),
            lsp::DiagnosticSeverity::ERROR,
            IconName::XCircle,
            Color::Error,
            self.total_errors,
            self.errors_expanded,
            &self.error_files,
            &self.expanded_error_files,
            cx,
        );

        let warnings_section = self.render_section(
            "warnings",
            t!("Warnings"),
            lsp::DiagnosticSeverity::WARNING,
            IconName::Warning,
            Color::Warning,
            self.total_warnings,
            self.warnings_expanded,
            &self.warning_files,
            &self.expanded_warning_files,
            cx,
        );

        v_flex()
            .id("problems-view")
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .bg(cx.theme().colors().panel_background)
            .p_1()
            .gap_0p5()
            .child(errors_section)
            .child(warnings_section)
            .into_any_element()
    }
}
