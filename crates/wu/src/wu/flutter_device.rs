use std::path::{Path, PathBuf};

use gpui::{
    App, Context, IntoElement, ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
};
use ui::{Button, ButtonCommon, ContextMenu, ContextMenuEntry, IconPosition, LabelSize, PopoverMenu};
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
    remote: bool,
}

struct DeviceQuery {
    devices: Vec<ListedDevice>,
    error: Option<String>,
}

impl FlutterDevice {
    pub fn new(workspace: &Workspace, cx: &mut Context<Self>) -> Self {
        let selected_id = read_selection().map(|(id, _)| id);
        let device = Self {
            workspace: workspace.weak_handle(),
            devices: Vec::new(),
            selected_id,
            selected_name: None,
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
        if let Some(id) = self.selected_id.clone()
            && let Some(device) = self.devices.iter().find(|device| device.id == id)
        {
            self.selected_name = Some(device_display_name(device));
            return;
        }
        let Some(device) = self.devices.first() else {
            self.selected_name = None;
            return;
        };
        self.selected_id = Some(device.id.clone());
        let name = device_display_name(device);
        self.selected_name = Some(name.clone());
        write_selection(&device.id, &name);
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
        div().child(
            PopoverMenu::new("flutter-device-menu")
                .menu(move |window, cx| {
                    let this = this.clone();
                    let (devices, selected_id, error, refreshing) = this
                        .update(cx, |device, cx| {
                            device.refresh(cx);
                            (
                                device.devices.clone(),
                                device.selected_id.clone(),
                                device.error.clone(),
                                device.refreshing,
                            )
                        })
                        .ok()?;
                    Some(ContextMenu::build(window, cx, move |menu, _, _| {
                        device_menu(
                            menu,
                            &devices,
                            selected_id.as_deref(),
                            error.as_deref(),
                            refreshing,
                            &this,
                        )
                    }))
                })
                .anchor(gpui::Anchor::BottomRight)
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
    refreshing: bool,
    this: &WeakEntity<FlutterDevice>,
) -> ContextMenu {
    if refreshing {
        menu = menu.entry("Searching for devices…", None, |_, _| {});
    } else if devices.is_empty() {
        let message = error.unwrap_or("No devices").to_string();
        menu = menu.entry(message, None, |_, _| {});
    }
    for device in devices {
        let id = device.id.clone();
        let checked = selected_id == Some(device.id.as_str());
        let label = device_display_name(device);
        let stored_name = label.clone();
        let this = this.clone();
        menu = menu.item(
            ContextMenuEntry::new(format!("{label} · {}", device.platform))
                .toggle(IconPosition::Start, checked)
                .handler(move |_window, cx| {
                    this.update(cx, |this, cx| {
                        this.select(id.clone(), stored_name.clone());
                        cx.notify();
                    });
                }),
        );
    }
    let this = this.clone();
    menu.separator().entry("Refresh", None, move |_window, cx| {
        this.update(cx, |this, cx| this.refresh(cx));
    })
}

fn device_display_name(device: &ListedDevice) -> String {
    if device.remote && !device.name.contains("(remote)") {
        format!("{} (remote)", device.name)
    } else {
        device.name.clone()
    }
}

fn is_flutter_project(root: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("pubspec.yaml")) else {
        return false;
    };
    text.lines()
        .any(|line| line.trim() == "flutter:" || line.contains("sdk: flutter"))
}

fn system_flutter() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let candidate = dir.join("flutter");
        candidate.is_file().then_some(candidate)
    })
}

fn flutter_program(root: &Path) -> Option<PathBuf> {
    if let Some(program) = system_flutter() {
        return Some(program);
    }
    let fvm = root.join(".fvm/flutter_sdk/bin/flutter");
    fvm.is_file().then_some(fvm)
}

fn query_devices(root: PathBuf) -> DeviceQuery {
    let Some(program) = flutter_program(&root) else {
        return DeviceQuery {
            devices: Vec::new(),
            error: Some("flutter not found".to_string()),
        };
    };
    let output = match std::process::Command::new(&program)
        .args(["devices"])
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
    let listed = parse_device_lines(&stdout);
    let devices = if listed.is_empty() {
        parse_devices(&stdout)
    } else {
        listed
    };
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

fn parse_device_lines(stdout: &str) -> Vec<ListedDevice> {
    stdout.lines().filter_map(parse_device_line).collect()
}

fn parse_device_line(line: &str) -> Option<ListedDevice> {
    let parts: Vec<&str> = line.split(" • ").map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let id = parts[1];
    if id.is_empty() || parts.get(3).is_some_and(|sdk| sdk.contains("(unsupported)")) {
        return None;
    }
    let remote = parts[0].contains("(wireless)");
    let name = device_name_from_heading(parts[0]);
    if name.is_empty() {
        return None;
    }
    Some(ListedDevice {
        id: id.to_string(),
        name,
        platform: platform_label(parts[2]).to_string(),
        remote: remote || is_remote_id(id),
    })
}

fn device_name_from_heading(heading: &str) -> String {
    let mut name = heading.replace(" (wireless)", "");
    for suffix in [" (mobile)", " (desktop)", " (web)"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }
    name.trim().to_string()
}

fn is_remote_id(id: &str) -> bool {
    if id.contains("_adb-tls-connect") {
        return true;
    }
    let Some((host, port)) = id.rsplit_once(':') else {
        return false;
    };
    !port.is_empty()
        && port.chars().all(|character| character.is_ascii_digit())
        && host.contains('.')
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
    let interface = value
        .get("connectionInterface")
        .and_then(|interface| interface.as_str())
        .unwrap_or("");
    let remote = interface.eq_ignore_ascii_case("wireless")
        || name.to_ascii_lowercase().contains("(wireless)")
        || is_remote_id(id);
    let cleaned = device_name_from_heading(name);
    Some(ListedDevice {
        id: id.to_string(),
        name: if cleaned.is_empty() {
            id.to_string()
        } else {
            cleaned
        },
        platform: platform_label(platform).to_string(),
        remote,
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
