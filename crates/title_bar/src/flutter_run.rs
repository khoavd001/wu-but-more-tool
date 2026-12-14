use std::path::{Path, PathBuf};

use gpui::{AnyElement, App, Context, IntoElement, ParentElement, Styled, Window, div};
use i18n::t;
use task::{DebugScenario, SharedTaskContext};
use ui::{
    Button, Color, ContextMenu, ContextMenuEntry, IconButton, IconName, IconPosition, IconSize,
    LabelSize, PopoverMenu, Tooltip, prelude::*,
};

use crate::TitleBar;

impl TitleBar {
    pub(crate) fn load_run_configs(&mut self, cx: &App) {
        let Some((_, root)) = self.run_worktree(cx) else {
            self.run_labels.clear();
            self.run_configs_loaded = true;
            return;
        };
        let scenarios = read_scenarios(&root);
        self.run_labels = scenarios
            .iter()
            .map(|scenario| scenario.label.to_string())
            .collect();
        let saved = read_run_label();
        self.run_selected = saved
            .filter(|label| self.run_labels.iter().any(|item| item == label))
            .or_else(|| self.run_labels.first().cloned());
        self.run_configs_loaded = true;
    }

    pub(crate) fn render_flutter_run(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.run_configs_loaded {
            self.load_run_configs(cx);
        }
        if self.run_labels.is_empty() {
            return div().into_any_element();
        }
        let selected = self
            .run_selected
            .clone()
            .unwrap_or_else(|| "Run config".to_string());
        let labels = self.run_labels.clone();
        let current = self.run_selected.clone();
        let this = cx.weak_entity();
        h_flex()
            .gap_1()
            .child(
                IconButton::new("run-selected", IconName::PlayFilled)
                    .icon_size(IconSize::Small)
                    .icon_color(Color::Success)
                    .tooltip(Tooltip::text("Run"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_selected_run(window, cx);
                    })),
            )
            .child(
                PopoverMenu::new("run-config")
                    .menu(move |window, cx| {
                        let this = this.clone();
                        let labels = labels.clone();
                        let current = current.clone();
                        Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                            for label in labels {
                                let chosen = current.as_deref() == Some(label.as_str());
                                let this = this.clone();
                                let stored = label.clone();
                                menu = menu.item(
                                    ContextMenuEntry::new(label)
                                        .toggle(IconPosition::Start, chosen)
                                        .handler(move |_window, cx| {
                                            this.update(cx, |this, cx| {
                                                this.run_selected = Some(stored.clone());
                                                write_run_label(&stored);
                                                cx.notify();
                                            });
                                        }),
                                );
                            }
                            menu
                        }))
                    })
                    .anchor(gpui::Anchor::BottomRight)
                    .trigger(
                        Button::new("run-config-trigger", format!("{selected}  ▾"))
                            .label_size(LabelSize::Small),
                    ),
            )
            .into_any_element()
    }

    fn start_selected_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_run_configs(cx);
        let Some(label) = self.run_selected.clone() else {
            return;
        };
        let Some((worktree_id, root)) = self.run_worktree(cx) else {
            return;
        };
        let Some(scenario) = read_scenarios(&root)
            .into_iter()
            .find(|scenario| scenario.label.as_ref() == label)
        else {
            return;
        };
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        workspace.update(cx, |workspace, cx| {
            workspace.show_corner_progress(t!("Running…"), cx);
            workspace.start_debug_session(
                scenario,
                SharedTaskContext::default(),
                None,
                Some(worktree_id),
                window,
                cx,
            );
        });
    }

    fn run_worktree(&self, cx: &App) -> Option<(project::WorktreeId, PathBuf)> {
        self.project
            .read(cx)
            .visible_worktrees(cx)
            .find_map(|worktree| {
                let path = worktree.read(cx).abs_path().to_path_buf();
                debug_config(&path).map(|_| (worktree.read(cx).id(), path))
            })
    }
}

fn debug_config(root: &Path) -> Option<PathBuf> {
    [".wu/debug.json", ".zed/debug.json", ".vscode/launch.json"]
        .into_iter()
        .map(|relative| root.join(relative))
        .find(|path| path.is_file())
}

fn read_scenarios(root: &Path) -> Vec<DebugScenario> {
    let Some(path) = debug_config(root) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    if path.ends_with("launch.json") {
        return serde_json::from_str::<task::VsCodeDebugTaskFile>(&text)
            .ok()
            .and_then(|file| task::DebugTaskFile::try_from(file).ok())
            .map(|file| file.0)
            .unwrap_or_default();
    }
    serde_json::from_str(&text).unwrap_or_default()
}

fn run_label_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/wu/flutter-run.label"))
}

fn read_run_label() -> Option<String> {
    let text = std::fs::read_to_string(run_label_path()?).ok()?;
    let label = text.trim();
    if label.is_empty() {
        None
    } else {
        Some(label.to_string())
    }
}

fn write_run_label(label: &str) {
    let Some(path) = run_label_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, label);
}
