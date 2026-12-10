use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    App, Context, IntoElement, ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
};
use ui::{Button, ButtonCommon, ContextMenu, LabelSize, PopoverMenu};
use workspace::{HideStatusItem, StatusItemView, Workspace, item::ItemHandle};

pub struct FlutterDevice {
    workspace: WeakEntity<Workspace>,
    devices: Vec<ListedDevice>,
    selected_id: Option<String>,
    selected_name: Option<String>,
    error: Option<String>,
    visible: bool,
    refreshing: bool,
}

#[derive(Clone)]
struct ListedDevice {
    id: String,
    name: String,
    platform: String,
}

struct DeviceQuery {
    devices: Vec<ListedDevice>,
    error: Option<String>,
}

impl FlutterDevice {
    pub fn new(workspace: &Workspace, cx: &mut Context<Self>) -> Self {
        let (selected_id, selected_name) = match read_selection() {
            Some((id, name)) => (Some(id), Some(name)),
            None => (None, None),
        };
        let device = Self {
            workspace: workspace.weak_handle(),
            devices: Vec::new(),
            selected_id,
            selected_name,
            error: None,
            visible: false,
            refreshing: false,
        };
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
        device
    }

    fn button_label(&self) -> SharedString {
        if let Some(name) = &self.selected_name {
            return name.clone().into();
        }
        if self.refreshing {
            return "Devices…".into();
        }
        "No Device".into()
    }

    fn project_root(&self, cx: &App) -> Option<PathBuf> {
        let workspace = self.workspace.upgrade()?;
        let project = workspace.read(cx).project().clone();
        project.read(cx).visible_worktrees(cx).find_map(|worktree| {
            let path = worktree.read(cx).abs_path().to_path_buf();
            is_flutter_project(&path).then_some(path)
        })
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        let Some(root) = self.project_root(cx) else {
            self.visible = false;
            cx.notify();
            return;
        };
        self.visible = true;
        self.refreshing = true;
        cx.notify();
        let query = cx
            .background_executor()
            .spawn(async move { query_devices(root) });
        cx.spawn(async move |this, cx| {
            let query = query.await;
            this.update(cx, |this, cx| {
                this.apply_query(query);
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_query(&mut self, query: DeviceQuery) {
        self.refreshing = false;
        self.devices = query.devices;
        self.error = query.error;
        self.keep_or_pick_device();
    }

    fn keep_or_pick_device(&mut self) {
        let selected_id = self.selected_id.clone();
        let matched = selected_id.as_ref().and_then(|id| {
            self.devices
                .iter()
                .find(|device| device.id == *id)
                .map(|device| device.name.clone())
        });
        if let Some(name) = matched {
            self.selected_name = Some(name);
            return;
        }
        let Some(device) = self.devices.first() else {
            return;
        };
        if self.selected_id.is_some() {
            return;
        }
        self.selected_id = Some(device.id.clone());
        self.selected_name = Some(device.name.clone());
        write_selection(&device.id, &device.name);
    }

    fn select(&mut self, id: String, name: String) {
        write_selection(&id, &name);
        self.selected_id = Some(id);
        self.selected_name = Some(name);
    }
}

impl Render for FlutterDevice {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div().hidden();
        }
        let this = cx.weak_entity();
        let devices = self.devices.clone();
        let selected_id = self.selected_id.clone();
        let error = self.error.clone();
        div().child(
            PopoverMenu::new("flutter-device-menu")
                .menu(move |window, cx| {
                    let this = this.clone();
                    let devices = devices.clone();
                    let selected_id = selected_id.clone();
                    let error = error.clone();
                    Some(ContextMenu::build(window, cx, move |menu, _, _| {
                        device_menu(
                            menu,
                            &devices,
                            selected_id.as_deref(),
                            error.as_deref(),
                            &this,
                        )
                    }))
                })
                .anchor(gpui::Anchor::BottomRight)
                .on_open({
                    let this = cx.weak_entity();
                    Rc::new(move |_window, cx| {
                        this.update(cx, |this, cx| this.refresh(cx));
                    })
                })
                .trigger(
                    Button::new("flutter-device", self.button_label())
                        .label_size(LabelSize::Small)
                        .tab_index(0isize),
                ),
        )
    }
}

impl StatusItemView for FlutterDevice {
    fn set_active_pane_item(
        &mut self,
        _active_pane_item: Option<&dyn ItemHandle>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn hide_setting(&self, _cx: &App) -> Option<HideStatusItem> {
        None
    }
}

fn device_menu(
    mut menu: ContextMenu,
    devices: &[ListedDevice],
    selected_id: Option<&str>,
    error: Option<&str>,
    this: &WeakEntity<FlutterDevice>,
) -> ContextMenu {
    if devices.is_empty() {
        let message = error.unwrap_or("No devices").to_string();
        menu = menu.entry(message, None, |_, _| {});
    }
    for device in devices {
        let id = device.id.clone();
        let name = device.name.clone();
        let label = device_label(device, selected_id == Some(device.id.as_str()));
        let this = this.clone();
        menu = menu.entry(label, None, move |_window, cx| {
            this.update(cx, |this, cx| {
                this.select(id.clone(), name.clone());
                cx.notify();
            });
        });
    }
    let this = this.clone();
    menu.separator().entry("Refresh", None, move |_window, cx| {
        this.update(cx, |this, cx| this.refresh(cx));
    })
}

fn device_label(device: &ListedDevice, selected: bool) -> String {
    let mark = if selected { "✓ " } else { "" };
    format!("{mark}{} · {}", device.name, device.platform)
}

fn is_flutter_project(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("pubspec.yaml")) else {
        return false;
    };
    text.lines()
        .any(|line| line.trim() == "flutter:" || line.contains("sdk: flutter"))
}

fn query_devices(root: PathBuf) -> DeviceQuery {
    let bundled = root.join(".fvm/flutter_sdk/bin/flutter");
    let program = if bundled.is_file() {
        bundled
    } else {
        PathBuf::from("flutter")
    };
    let output = match std::process::Command::new(&program)
        .args(["devices", "--machine"])
        .current_dir(&root)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            return DeviceQuery {
                devices: Vec::new(),
                error: Some(error.to_string()),
            };
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let devices = parse_devices(&stdout);
    if !devices.is_empty() {
        return DeviceQuery {
            devices,
            error: None,
        };
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("No devices");
    DeviceQuery {
        devices,
        error: Some(message.to_string()),
    }
}

fn parse_devices(stdout: &str) -> Vec<ListedDevice> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items.iter().filter_map(listed_device).collect()
}

fn listed_device(value: &serde_json::Value) -> Option<ListedDevice> {
    if value.get("isSupported").and_then(|flag| flag.as_bool()) == Some(false) {
        return None;
    }
    let id = value.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let name = value
        .get("name")
        .and_then(|name| name.as_str())
        .unwrap_or(id)
        .trim();
    let platform = value
        .get("targetPlatform")
        .and_then(|platform| platform.as_str())
        .unwrap_or("");
    Some(ListedDevice {
        id: id.to_string(),
        name: if name.is_empty() {
            id.to_string()
        } else {
            name.to_string()
        },
        platform: platform_label(platform).to_string(),
    })
}

fn platform_label(platform: &str) -> &str {
    match platform {
        "ios" => "iOS",
        "android" => "Android",
        "darwin" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        "web-javascript" => "Chrome",
        other => other,
    }
}

fn selection_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/wu/flutter-device.json"))
}

fn read_selection() -> Option<(String, String)> {
    let text = std::fs::read_to_string(selection_path()?).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let id = value.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let name = value
        .get("name")
        .and_then(|name| name.as_str())
        .unwrap_or(id);
    Some((id.to_string(), name.to_string()))
}

fn write_selection(id: &str, name: &str) {
    let Some(path) = selection_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        path,
        serde_json::json!({ "id": id, "name": name }).to_string(),
    );
}
