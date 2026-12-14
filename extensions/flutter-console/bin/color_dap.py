#!/usr/bin/env python3
import json
import os
import socket
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request

GREEN = "\x1b[32m"
RED = "\x1b[31m"
YELLOW = "\x1b[33m"
RESET = "\x1b[0m"


def read_frame(stream):
    headers = {}
    while True:
        line = stream.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        key, _, value = line.decode("ascii", "replace").partition(":")
        headers[key.strip().lower()] = value.strip()
    length = int(headers.get("content-length", "0"))
    body = b""
    while len(body) < length:
        chunk = stream.read(length - len(body))
        if not chunk:
            return None
        body += chunk
    return body


WRITE_LOCK = threading.Lock()
INJECT_LOCK = threading.Lock()
INJECTED = set()
NEXT_SEQ = 1_000_000
THREAD_ID = 1
CHILD_STDIN = None
CONNECTIONS = set()
CONN_LOCK = threading.Lock()
STATE_LOCK = threading.Lock()
SESSION_STATE = "running"


def broadcast(line):
    packet = (line if line.endswith("\n") else line + "\n").encode()
    with CONN_LOCK:
        dead = []
        for conn in list(CONNECTIONS):
            try:
                conn.sendall(packet)
            except OSError:
                dead.append(conn)
        for conn in dead:
            CONNECTIONS.discard(conn)


def set_state(state):
    global SESSION_STATE
    with STATE_LOCK:
        SESSION_STATE = state
        line = "state " + state
    broadcast(line)


def write_frame(stream, body):
    packet = f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body
    with WRITE_LOCK:
        stream.write(packet)
        stream.flush()


def paint(text, color):
    if "\x1b[" in text:
        return text
    return f"{color}{text}{RESET}"


def color_for(category, text):
    if category == "stderr":
        return RED
    lowered = text.lower()
    if "exception" in lowered or "fluttererror" in lowered or text.startswith("Error"):
        return RED
    if "warning" in lowered:
        return YELLOW
    if category == "console":
        return GREEN
    return None


def colorize(raw):
    try:
        data = json.loads(raw)
    except json.JSONDecodeError:
        return raw
    if data.get("type") != "event" or data.get("event") != "output":
        return raw
    body = data.get("body")
    if not isinstance(body, dict):
        return raw
    text = body.get("output")
    if not isinstance(text, str):
        return raw
    color = color_for(body.get("category") or "console", text)
    if color is None:
        return raw
    body["output"] = paint(text, color)
    return json.dumps(data, ensure_ascii=False).encode("utf-8")


URI_FILE = os.path.expanduser(
    "~/.config/wu/extensions/flutter-console/vm_service_uri"
)


def dart_binary():
    candidate = os.path.join(os.getcwd(), ".fvm", "flutter_sdk", "bin", "dart")
    if os.path.isfile(candidate):
        return candidate
    return "dart"


SERVER_FILE = os.path.expanduser(
    "~/.config/wu/extensions/flutter-console/devtools_server.url"
)
PAGE_FILE = os.path.expanduser(
    "~/.config/wu/extensions/flutter-console/devtools_page.url"
)
PANEL_APP = os.path.expanduser(
    "~/Library/Application Support/Wu/extensions/installed/webview/WebView.app/Contents/MacOS/WebView"
)


def vm_http_uri(uri):
    parsed = urllib.parse.urlsplit(uri.strip())
    scheme = {"ws": "http", "wss": "https"}.get(parsed.scheme, parsed.scheme or "http")
    path = parsed.path
    if path.endswith("/ws/"):
        path = path[:-4]
    elif path.endswith("/ws"):
        path = path[:-3]
    return urllib.parse.urlunsplit((scheme, parsed.netloc, path.rstrip("/"), "", ""))


def server_alive(base):
    try:
        with urllib.request.urlopen(base, timeout=0.6) as response:
            return response.status < 500
    except (OSError, urllib.error.URLError):
        return False


def devtools_base():
    if os.path.isfile(SERVER_FILE):
        saved = open(SERVER_FILE, encoding="utf-8").read().strip()
        if saved and server_alive(saved):
            return saved
    process = subprocess.Popen(
        [dart_binary(), "devtools", "--machine", "--port", "0", "--no-launch-browser"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        start_new_session=True,
    )
    assert process.stdout is not None
    for line in process.stdout:
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if event.get("event") != "server.started":
            continue
        params = event["params"]
        base = f"http://{params['host']}:{params['port']}"
        os.makedirs(os.path.dirname(SERVER_FILE), exist_ok=True)
        with open(SERVER_FILE, "w", encoding="utf-8") as handle:
            handle.write(base)
        return base
    raise RuntimeError("DevTools server did not start")


def devtools_page(uri):
    http_uri = vm_http_uri(uri) if uri else ""
    if http_uri:
        with open(URI_FILE, "w", encoding="utf-8") as handle:
            handle.write(http_uri)
    base = devtools_base()
    if not http_uri:
        return base + "/"
    return base + "/?" + urllib.parse.urlencode({"uri": http_uri})


def show_panel(uri=""):
    page = devtools_page(uri)
    os.makedirs(os.path.dirname(PAGE_FILE), exist_ok=True)
    with open(PAGE_FILE, "w", encoding="utf-8") as handle:
        handle.write(page)
    hide_in_app_webview()
    launch_devtools_window()


def hide_in_app_webview():
    target = os.path.expanduser("~/.config/wu/webview.url")
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with open(target, "w", encoding="utf-8") as handle:
        handle.write("hide")


def launch_devtools_window():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    source = os.path.join(root, "gui", "DevToolsPanel.swift")
    binary = os.path.join(root, "bin", "devtools-panel")
    if not os.path.isfile(source):
        return
    source_newer = not os.path.isfile(binary) or os.path.getmtime(source) > os.path.getmtime(
        binary
    )
    if source_newer:
        subprocess.check_call(
            [
                "xcrun",
                "swiftc",
                "-O",
                "-framework",
                "AppKit",
                "-framework",
                "WebKit",
                "-o",
                binary,
                source,
            ]
        )
    if subprocess.run(["pgrep", "-x", "devtools-panel"], stdout=subprocess.DEVNULL).returncode == 0:
        return
    subprocess.Popen([binary], start_new_session=True)


def remember_devtools(uri):
    http_uri = vm_http_uri(uri)
    if not http_uri:
        return
    os.makedirs(os.path.dirname(URI_FILE), exist_ok=True)
    with open(URI_FILE, "w", encoding="utf-8") as handle:
        handle.write(http_uri)


def note_thread(data):
    global THREAD_ID
    if data.get("event") != "stopped":
        return
    thread_id = (data.get("body") or {}).get("threadId")
    if isinstance(thread_id, int):
        THREAD_ID = thread_id


def note_session(data):
    if (
        data.get("type") == "response"
        and data.get("command") == "launch"
        and not data.get("success", True)
    ):
        set_state("gone")
        return
    event = data.get("event")
    if event == "stopped":
        set_state("paused")
    elif event == "continued":
        set_state("running")
    elif event in {"terminated", "exited"}:
        set_state("gone")


def swallow_injected(data):
    if data.get("type") != "response":
        return False
    with INJECT_LOCK:
        if data.get("request_seq") in INJECTED:
            INJECTED.discard(data.get("request_seq"))
            return True
    return False


def inject(command):
    global NEXT_SEQ
    if CHILD_STDIN is None:
        return
    arguments = {}
    if command in {"continue", "pause", "next", "stepIn", "stepOut"}:
        arguments = {"threadId": THREAD_ID}
    elif command == "terminate":
        arguments = {"restart": False}
    with INJECT_LOCK:
        seq = NEXT_SEQ
        NEXT_SEQ += 1
        INJECTED.add(seq)
    write_frame(
        CHILD_STDIN,
        json.dumps(
            {
                "seq": seq,
                "type": "request",
                "command": command,
                "arguments": arguments,
            }
        ).encode("utf-8"),
    )


def read_control(conn):
    with CONN_LOCK:
        CONNECTIONS.add(conn)
    with STATE_LOCK:
        hello = ("state " + SESSION_STATE + "\n").encode()
    try:
        conn.sendall(hello)
    except OSError:
        pass
    buffer = b""
    try:
        while True:
            chunk = conn.recv(1024)
            if not chunk:
                break
            buffer += chunk
            while b"\n" in buffer:
                line, buffer = buffer.split(b"\n", 1)
                command = line.decode("utf-8", "replace").strip()
                if command == "devtools":
                    saved = ""
                    if os.path.isfile(URI_FILE):
                        saved = open(URI_FILE, encoding="utf-8").read().strip()
                    threading.Thread(
                        target=show_panel, args=(saved,), daemon=True
                    ).start()
                elif command:
                    inject(command)
    finally:
        with CONN_LOCK:
            CONNECTIONS.discard(conn)
        try:
            conn.close()
        except OSError:
            pass


def control_loop(server):
    while True:
        try:
            conn, _ = server.accept()
        except OSError:
            break
        threading.Thread(target=read_control, args=(conn,), daemon=True).start()


def listen():
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    port = None
    for candidate in range(47655, 47675):
        try:
            server.bind(("127.0.0.1", candidate))
            port = candidate
            break
        except OSError:
            continue
    if port is None:
        server.close()
        return None, None
    server.listen(4)
    threading.Thread(target=control_loop, args=(server,), daemon=True).start()
    return server, port


def client_frames(raw):
    try:
        data = json.loads(raw)
    except json.JSONDecodeError:
        return [raw]
    if swallow_injected(data):
        return []
    note_thread(data)
    note_session(data)
    frames = [colorize(raw)]
    if data.get("event") != "dart.debuggerUris":
        return frames
    uri = (data.get("body") or {}).get("vmServiceUri")
    if not isinstance(uri, str) or not uri:
        return frames
    remember_devtools(uri)
    return frames


DEVICE_FILE = os.path.expanduser("~/.config/wu/flutter-device.json")


def saved_device_id():
    try:
        with open(DEVICE_FILE, encoding="utf-8") as handle:
            value = json.load(handle).get("id")
    except (OSError, json.JSONDecodeError):
        return ""
    if not isinstance(value, str):
        return ""
    return value.strip()


def inject_device(raw):
    try:
        data = json.loads(raw)
    except json.JSONDecodeError:
        return [raw]
    if data.get("type") == "request" and data.get("command") in {
        "disconnect",
        "terminate",
    }:
        set_state("gone")
    if data.get("type") != "request" or data.get("command") != "launch":
        return [raw]
    arguments = data.get("arguments")
    if not isinstance(arguments, dict):
        return [raw]
    device_id = arguments.get("deviceId")
    if not isinstance(device_id, str) or not device_id.strip():
        device_id = saved_device_id()
        if device_id:
            arguments["deviceId"] = device_id
    if isinstance(device_id, str) and device_id.strip():
        tool_args = arguments.get("toolArgs")
        if not isinstance(tool_args, list):
            tool_args = []
        has_device = any(
            arg == "-d" or (isinstance(arg, str) and arg.startswith("--device-id"))
            for arg in tool_args
        )
        if not has_device:
            arguments["toolArgs"] = list(tool_args) + ["-d", device_id.strip()]
    data["arguments"] = arguments
    return [json.dumps(data, ensure_ascii=False).encode("utf-8")]


def forward(source, sink, rewrite):
    while True:
        frame = read_frame(source)
        if frame is None:
            break
        bodies = rewrite(frame) if rewrite else [frame]
        for body in bodies:
            write_frame(sink, body)


SHOW_BAR = os.path.expanduser(
    "~/.config/wu/extensions/flutter-console/show-debug-bar"
)
GUI = None
GUI_LOCK = threading.Lock()


def launch_debug_bar(gui_path, port):
    global GUI
    with GUI_LOCK:
        if GUI is not None and GUI.poll() is None:
            return
        GUI = subprocess.Popen([gui_path, str(port)], start_new_session=True)


def watch_debug_bar(gui_path, port):
    while True:
        time.sleep(0.25)
        if not os.path.isfile(SHOW_BAR):
            continue
        try:
            os.remove(SHOW_BAR)
        except OSError:
            pass
        launch_debug_bar(gui_path, port)


def main():
    global CHILD_STDIN
    server, port = listen()
    gui_path = os.path.join(os.path.dirname(__file__), "debug-bar")
    if server is not None and os.path.isfile(gui_path):
        launch_debug_bar(gui_path, port)
        threading.Thread(
            target=watch_debug_bar, args=(gui_path, port), daemon=True
        ).start()
    child = subprocess.Popen(
        sys.argv[1:],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    CHILD_STDIN = child.stdin

    def pump_client():
        forward(sys.stdin.buffer, child.stdin, inject_device)
        set_state("gone")
        if child.poll() is None:
            child.terminate()

    client_to_adapter = threading.Thread(target=pump_client, daemon=True)
    client_to_adapter.start()
    try:
        forward(child.stdout, sys.stdout.buffer, client_frames)
        child.wait()
    finally:
        set_state("gone")
        with GUI_LOCK:
            if GUI is not None:
                GUI.terminate()
        if server is not None:
            server.close()


if __name__ == "__main__":
    main()
