use zed_extension_api::process::Command;
use zed_extension_api::serde_json::{self, json, Value};
use zed_extension_api::{
    self as zed, current_platform, DebugAdapterBinary, DebugTaskDefinition, Os, Result,
    StartDebuggingRequestArguments, StartDebuggingRequestArgumentsRequest, Worktree,
};

struct FlutterConsoleExtension;

fn tool_binary(debug_mode: &str) -> &'static str {
    let (os, _) = current_platform();
    match (debug_mode, os) {
        ("flutter", Os::Windows) => "flutter.bat",
        ("flutter", _) => "flutter",
        (_, Os::Windows) => "dart.bat",
        (_, _) => "dart",
    }
}

fn string_list(config: &Value, key: &str) -> Vec<String> {
    config
        .get(key)
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

const COLOR_PROXY: &str =
    "/Users/user/.config/wu/extensions/flutter-console/bin/color_dap.py";

fn command_for(
    worktree: &Worktree,
    debug_mode: &str,
    use_fvm: bool,
) -> Result<(String, Vec<String>), String> {
    let tool = tool_binary(debug_mode);
    let (adapter, mut adapter_args) = if use_fvm {
        let fvm_path = worktree.which("fvm").ok_or_else(|| {
            "fvm not found in PATH. Install fvm or set useFvm to false.".to_string()
        })?;
        (fvm_path, vec![tool.to_string(), "debug_adapter".to_string()])
    } else {
        let tool_path = worktree
            .which(tool)
            .ok_or_else(|| format!("{tool} not found in PATH."))?;
        (tool_path, vec!["debug_adapter".to_string()])
    };
    let python = worktree
        .which("python3")
        .unwrap_or_else(|| "/usr/bin/python3".to_string());
    let mut arguments = vec![COLOR_PROXY.to_string(), adapter];
    arguments.append(&mut adapter_args);
    Ok((python, arguments))
}

fn saved_device_id() -> Option<String> {
    let script = "import json,pathlib\np=pathlib.Path.home()/'.config'/'wu'/'flutter-device.json'\nprint('' if not p.exists() else (json.loads(p.read_text()).get('id') or ''))";
    let mut command = Command::new("python3").arg("-c").arg(script);
    let output = command.output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let id = text.trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

fn chosen_device_id(config: &Value) -> Option<String> {
    config
        .get("deviceId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .or_else(saved_device_id)
}

fn with_device(debug_mode: &str, config: &Value, tool_args: &mut Vec<String>) {
    if debug_mode != "flutter" {
        return;
    }
    let Some(id) = chosen_device_id(config) else {
        return;
    };
    let has_device = tool_args
        .iter()
        .any(|arg| arg == "-d" || arg.starts_with("--device-id"));
    if !has_device {
        tool_args.push("-d".to_string());
        tool_args.push(id.to_string());
    }
}

fn launch_configuration(config: &Value, worktree: &Worktree) -> Result<Value, String> {
    let debug_mode = config
        .get("type")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "type is required".to_string())?;
    let mut tool_args = string_list(config, "toolArgs");
    with_device(debug_mode, config, &mut tool_args);
    let mut configuration = json!({
        "type": debug_mode,
        "request": config.get("request").and_then(Value::as_str).unwrap_or("launch"),
        "program": config.get("program").and_then(Value::as_str).unwrap_or("lib/main.dart"),
        "cwd": config
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| worktree.root_path()),
        "args": string_list(config, "args"),
        "flutterMode": config.get("flutterMode").and_then(Value::as_str).unwrap_or("debug"),
        "platform": config.get("platform").and_then(Value::as_str).unwrap_or("web"),
        "stopOnEntry": config.get("stopOnEntry").and_then(Value::as_bool).unwrap_or(false),
        "sendLogsToClient": true,
        "allowAnsiColorOutput": true
    });
    if let Some(uri) = config.get("vmServiceUri").and_then(Value::as_str) {
        configuration["vmServiceUri"] = json!(uri);
    }
    if let Some(id) = chosen_device_id(config) {
        configuration["deviceId"] = json!(id);
    }
    if !tool_args.is_empty() {
        configuration["toolArgs"] = json!(tool_args);
    }
    Ok(configuration)
}

fn env_pairs(config: &Value) -> Vec<(String, String)> {
    config
        .get("env")
        .and_then(Value::as_object)
        .map(|pairs| {
            pairs
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

impl zed::Extension for FlutterConsoleExtension {
    fn new() -> Self {
        Self
    }

    fn get_dap_binary(
        &mut self,
        _adapter_name: String,
        config: DebugTaskDefinition,
        _user_provided_debug_adapter_path: Option<String>,
        worktree: &Worktree,
    ) -> Result<DebugAdapterBinary, String> {
        let config: Value = serde_json::from_str(&config.config)
            .map_err(|error| format!("Failed to parse debug config: {error}"))?;
        let debug_mode = config
            .get("type")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| "type is required".to_string())?;
        let (command, arguments) = command_for(
            worktree,
            debug_mode,
            config.get("useFvm").and_then(Value::as_bool).unwrap_or(false),
        )?;
        let request = config
            .get("request")
            .and_then(Value::as_str)
            .unwrap_or("launch");
        Ok(DebugAdapterBinary {
            command: Some(command),
            arguments,
            envs: env_pairs(&config),
            cwd: Some(
                config
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| worktree.root_path()),
            ),
            connection: None,
            request_args: StartDebuggingRequestArguments {
                configuration: launch_configuration(&config, worktree)?.to_string(),
                request: if request == "attach" {
                    StartDebuggingRequestArgumentsRequest::Attach
                } else {
                    StartDebuggingRequestArgumentsRequest::Launch
                },
            },
        })
    }

    fn dap_request_kind(
        &mut self,
        _adapter_name: String,
        config: Value,
    ) -> Result<StartDebuggingRequestArgumentsRequest, String> {
        match config.get("request").and_then(Value::as_str) {
            Some("launch") => Ok(StartDebuggingRequestArgumentsRequest::Launch),
            Some("attach") => Ok(StartDebuggingRequestArgumentsRequest::Attach),
            Some(value) => Err(format!("Unexpected request value: {value}")),
            None => Err("Missing request".to_string()),
        }
    }
}

zed::register_extension!(FlutterConsoleExtension);
