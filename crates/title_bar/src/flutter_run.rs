use std::path::{Path, PathBuf};

use gpui::{AnyElement, App, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use task::{DebugScenario, SharedTaskContext};
use ui::{Button, ContextMenu, LabelSize, PopoverMenu, prelude::*};

use crate::TitleBar;

impl TitleBar {
    pub(crate) fn load_run_configs(&mut self, cx: &App) {
        let Some(root) = self.flutter_root(cx) else {
            return;
        };
        let path = root.join(".wu/debug.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(scenarios) = serde_json::from_str::<Vec<DebugScenario>>(&text) else {
            return;
        };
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
            .gap_0p5()
            .child(
                Button::new("flutter-run", "Run")
                    .label_size(LabelSize::Small)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_selected_run(window, cx);
                    })),
            )
            .child(
                PopoverMenu::new("flutter-run-config")
                    .menu(move |window, cx| {
                        let this = this.clone();
                        let labels = labels.clone();
                        let current = current.clone();
                        Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                            for label in labels {
                                let chosen = current.as_deref() == Some(label.as_str());
                                let text = if chosen {
                                    format!("✓ {label}")
                                } else {
                                    label.clone()
                                };
                                let this = this.clone();
                                let stored = label.clone();
                                menu = menu.entry(text, None, move |_window, cx| {
                                    this.update(cx, |this, cx| {
                                        this.run_selected = Some(stored.clone());
                                        write_run_label(&stored);
                                        cx.notify();
                                    });
                                });
                            }
                            menu
                        }))
                    })
                    .anchor(gpui::Anchor::BottomRight)
                    .trigger(
                        Button::new("flutter-run-config-trigger", SharedString::from(selected))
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
        let Some(root) = self.flutter_root(cx) else {
            return;
        };
        let Some(scenario) = read_scenario(&root, &label) else {
            return;
        };
        let Some(worktree_id) = self.flutter_worktree_id(cx) else {
            return;
        };
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        workspace.update(cx, |workspace, cx| {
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

    fn flutter_root(&self, cx: &App) -> Option<PathBuf> {
        self.project
            .read(cx)
            .visible_worktrees(cx)
            .find_map(|worktree| {
                let path = worktree.read(cx).abs_path().to_path_buf();
                is_flutter_project(&path).then_some(path)
            })
    }

    fn flutter_worktree_id(&self, cx: &App) -> Option<project::WorktreeId> {
        self.project
            .read(cx)
            .visible_worktrees(cx)
            .find_map(|worktree| {
                let id = worktree.read(cx).id();
                let path = worktree.read(cx).abs_path().to_path_buf();
                is_flutter_project(&path).then_some(id)
            })
    }
}

fn is_flutter_project(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("pubspec.yaml")) else {
        return false;
    };
    text.lines()
        .any(|line| line.trim() == "flutter:" || line.contains("sdk: flutter"))
}

fn read_scenario(root: &Path, label: &str) -> Option<DebugScenario> {
    let text = std::fs::read_to_string(root.join(".wu/debug.json")).ok()?;
    let scenarios = serde_json::from_str::<Vec<DebugScenario>>(&text).ok()?;
    scenarios
        .into_iter()
        .find(|scenario| scenario.label.as_ref() == label)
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
