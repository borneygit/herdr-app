//! `herdr-app do <command> [--arg value ... | json]`, `herdr-app ls`, `herdr-app commands`
//! and `herdr-app status`: drive a running window from a shell (agents, tests)
//! over `$ORBIT_HOME/orbit.sock`, one JSON line each way.

use crate::{
    commands,
    mods::{self, Request},
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

fn reply_timeout(cmd: &Value) -> Duration {
    if cmd.get("shot").is_some() {
        return Duration::from_secs(30);
    }
    if let Some(name) = cmd.get("do").and_then(Value::as_str) {
        let name = crate::keys::current(name);
        let action = name.split_once(':').map_or(name.as_str(), |(action, _)| action);
        if matches!(action, "space.new" | "tab.new" | "pane.split" | "terminal.open") {
            // Two folders, each with a possible shell fallback, at up to 10s per call.
            return Duration::from_secs(45);
        }
        if action == "app.test_notification" {
            // Exceeds the worst-case macOS notification pipeline: settings (10s) + auth (25s) + add (10s).
            return Duration::from_secs(50);
        }
    }
    control_timeout(cmd)
}

fn socket() -> PathBuf {
    mods::app_dir().join("orbit.sock")
}

/// Serves the socket for this window. A live socket means another window owns this home.
pub fn listen(tx: async_channel::Sender<Request>) {
    let path = socket();
    if UnixStream::connect(&path).is_ok() {
        tracing::warn!("another Orbit is serving {}; `orbit do` goes there", path.display());
        return;
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return tracing::warn!("cannot serve {}: {e}", path.display()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            tracing::warn!("cannot set 0600 permissions on {}: {e}", path.display());
        }
    }
    let _ = std::thread::Builder::new()
        .name("orbit-control".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || serve(stream, tx));
            }
        });
}

fn control_timeout(cmd: &Value) -> Duration {
    let long = cmd.get("shot").is_some()
        || cmd
            .get("do")
            .and_then(Value::as_str)
            .and_then(commands::find)
            .is_some_and(|command| command.long_control_timeout);
    Duration::from_secs(if long { 30 } else { 5 })
}

fn serve(stream: UnixStream, tx: async_channel::Sender<Request>) {
    let mut line = String::new();
    if BufReader::new(&stream).read_line(&mut line).is_err() {
        return;
    }
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(cmd) => {
            let timeout = reply_timeout(&cmd);
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            let _ = tx.send_blocking(Request::Control { cmd, reply: reply_tx });
            match reply_rx.recv_timeout(timeout) {
                Ok(reply) => reply,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    json!({ "error": "command closed without a reply" })
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    json!({ "error": "the window did not answer" })
                }
            }
        }
        Err(e) => json!({ "error": format!("bad request: {e}") }),
    };
    let _ = (&stream).write_all(format!("{reply}\n").as_bytes());
}

/// One Herdr per home: a second launch brings the running window to the
/// front and quits. True when one is running (even one too busy to answer:
/// a second window would ring every alert twice).
pub fn raise_running() -> bool {
    raise_running_at(&socket())
}

fn raise_running_at(path: &std::path::Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if stream.write_all(format!("{}\n", json!({ "raise": true })).as_bytes()).is_ok() {
        let _ = BufReader::new(&stream).read_line(&mut String::new());
    }
    true
}

/// The client side; returns the process exit code.
pub fn client(args: &[String]) -> i32 {
    if args == ["commands"] {
        println!("{}", serde_json::to_string_pretty(&crate::commands::listing()).unwrap());
        return 0;
    }
    let cmd = match args {
        [verb, rest @ ..] if verb == "shot" && rest.len() <= 1 => {
            let path = PathBuf::from(rest.first().map(String::as_str).unwrap_or("orbit-shot.png"));
            let path = match std::path::absolute(path) {
                Ok(path) => path,
                Err(e) => return fail(&format!("cannot resolve screenshot path: {e}")),
            };
            if path.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("png")) {
                return fail("screenshot path must end in .png");
            }
            json!({ "shot": path })
        },
        [verb] if verb == "status" => json!({ "status": true }),
        [verb] if verb == "ls" => json!({ "ls": true }),
        [verb, message] if verb == "feedback" => json!({ "do": "app.feedback", "args": { "message": message, "from": "agent" } }),
        [verb, command, rest @ ..] if verb == "do" => match parse_args(rest).and_then(|a| normalize_do_args(command, a)) {
            Ok(a) => json!({ "do": command, "args": a }),
            Err(e) => return fail(&e),
        },
        _ => return fail("usage: orbit ls | orbit commands | orbit status | orbit shot [file.png] | orbit do <command> [--arg value ... | json]"),
    };
    let mut stream = match UnixStream::connect(socket()) {
        Ok(s) => s,
        Err(_) if args.first().is_some_and(|v| v == "feedback") => {
            let body = crate::feedback::draft(&args[1], "", 0, "agent", "other");
            println!("{}", serde_json::to_string_pretty(&body).unwrap_or_default());
            eprintln!("Orbit must be open to review and send this feedback. Nothing was sent; core version and layout will reflect the open window.");
            return 1;
        }
        Err(e) => return fail(&format!("no Orbit window at {}: {e}", socket().display())),
    };
    let _ = stream.set_read_timeout(Some(reply_timeout(&cmd) + Duration::from_secs(5)));
    let mut line = String::new();
    if stream.write_all(format!("{cmd}\n").as_bytes()).is_err() || BufReader::new(&stream).read_line(&mut line).is_err() {
        return fail("the window hung up");
    }
    let reply: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    if args.first().is_some_and(|v| v == "shot") {
        if let Some(error) = reply.get("error") {
            return fail(error.as_str().unwrap_or("screenshot failed"));
        }
        let Some(path) = reply.get("path").and_then(Value::as_str) else {
            return fail("the window returned no screenshot path");
        };
        println!("{path}");
    } else {
        println!("{}", serde_json::to_string_pretty(&reply).unwrap_or_default());
    }
    if reply.get("error").is_some() { 1 } else { 0 }
}

fn normalize_do_args(command: &str, mut args: Value) -> Result<Value, String> {
    if let (Some(command), Some(object)) = (commands::find(command), args.as_object_mut()) {
        for arg in command.args.iter().filter(|arg| arg.resolve_cli_path) {
            if let Some(path_value) = object.get_mut(arg.name)
                && let Some(raw) = path_value.as_str()
                && !raw.trim().is_empty()
            {
                let resolved = std::path::absolute(raw)
                    .map_err(|error| format!("cannot resolve {}: {error}", arg.name))?;
                *path_value = Value::String(resolved.to_string_lossy().into_owned());
            }
        }
    }
    Ok(args)
}

/// `--name api --argv '["pi"]'` (values that parse as JSON are JSON), or one JSON object.
fn parse_args(rest: &[String]) -> Result<Value, String> {
    match rest {
        [] => Ok(Value::Null),
        [raw] if raw.trim_start().starts_with('{') => serde_json::from_str(raw).map_err(|e| format!("args are not JSON: {e}")),
        _ => {
            let mut out = serde_json::Map::new();
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let key = flag.strip_prefix("--").ok_or_else(|| format!("expected --<arg>, got {flag:?}"))?;
                let value = it.next().ok_or_else(|| format!("--{key} needs a value"))?;
                let v = serde_json::from_str::<Value>(value).ok().filter(|v| !v.is_string()).unwrap_or_else(|| Value::String(value.clone()));
                out.insert(key.to_owned(), v);
            }
            Ok(Value::Object(out))
        }
    }
}

/// Encode before opening the destination: GPU errors must not truncate a good shot.
pub fn save_shot<C: gpui::AppContext>(
    window: gpui::AnyWindowHandle,
    cx: &mut C,
    path: &std::path::Path,
) -> anyhow::Result<()> {
    let image = window.render_current_to_image(cx)?;
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        encoder.write_header()?.write_image_data(image.as_raw())?;
    }
    publish_shot(path, &bytes)
}

fn publish_shot(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    // A sibling temporary file keeps publication on the same filesystem.
    let temporary = path.with_file_name(format!(".orbit-shot-{}.png", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| -> anyhow::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn fail(message: &str) -> i32 {
    eprintln!("orbit: {message}");
    2
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn flag_values_that_parse_as_json_are_json() {
        let args: Vec<String> = ["--name", "eng-123", "--focus", "false", "--argv", r#"["claude"]"#].map(String::from).into();
        assert_eq!(parse_args(&args).unwrap(), json!({ "name": "eng-123", "focus": false, "argv": ["claude"] }));
    }

    #[test]
    fn control_timeout_follows_command_metadata_and_keeps_top_level_shot_long() {
        let normal = Duration::from_secs(5);
        let long = Duration::from_secs(30);
        assert_eq!(control_timeout(&json!({ "status": true })), normal);
        assert_eq!(control_timeout(&json!({ "do": "unknown" })), normal);
        assert_eq!(control_timeout(&json!({ "shot": "/tmp/a.png" })), long);
        let (long_commands, normal_commands): (Vec<_>, Vec<_>) = commands::COMMANDS
            .iter()
            .partition(|command| command.long_control_timeout);
        assert!(!long_commands.is_empty());
        assert!(long_commands.len() >= 2);
        for command in long_commands {
            assert_eq!(
                control_timeout(&json!({ "do": command.name })),
                long,
                "{}",
                command.name
            );
        }
        for command in normal_commands {
            assert_eq!(
                control_timeout(&json!({ "do": command.name })),
                normal,
                "{}",
                command.name
            );
        }
    }

    #[test]
    fn normalize_do_args_resolves_only_marked_non_empty_paths() {
        for command in commands::COMMANDS {
            let unmarked = json!({ "unmarked": "shot.png" });
            assert_eq!(
                normalize_do_args(command.name, unmarked.clone()).unwrap(),
                unmarked
            );
            for arg in command.args {
                let relative = json!({ arg.name: "shot.png" });
                if !arg.resolve_cli_path {
                    assert_eq!(
                        normalize_do_args(command.name, relative.clone()).unwrap(),
                        relative
                    );
                    continue;
                }
                let absolute = json!({
                    arg.name: std::env::current_dir().unwrap().join("shot.png")
                });
                assert_eq!(normalize_do_args(command.name, relative).unwrap(), absolute);
                assert_eq!(
                    normalize_do_args(command.name, absolute.clone()).unwrap(),
                    absolute
                );
                for args in [
                    Value::Null,
                    json!({}),
                    json!({arg.name: ""}),
                    json!({arg.name: "  \t\n"}),
                    json!({arg.name: 42}),
                ] {
                    assert_eq!(normalize_do_args(command.name, args.clone()).unwrap(), args);
                }
            }
            if command.args.iter().all(|arg| !arg.resolve_cli_path) {
                let args = json!({ "path": "shot.png" });
                assert_eq!(normalize_do_args(command.name, args.clone()).unwrap(), args);
            }
        }
        let unknown = json!({ "path": "shot.png" });
        assert_eq!(
            normalize_do_args("unknown", unknown.clone()).unwrap(),
            unknown
        );
    }

    #[test]
    fn serve_reports_disconnected_distinctly_from_timeout() {
        let (client, server) = UnixStream::pair().unwrap();
        let (req_tx, req_rx) = async_channel::unbounded();
        let handler = std::thread::spawn(move || serve(server, req_tx));
        (&client).write_all(b"{\"do\":\"tab.select\"}\n").unwrap();
        let req = req_rx.recv_blocking().unwrap();
        drop(req);
        let mut line = String::new();
        BufReader::new(&client).read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["error"], "command closed without a reply");
        handler.join().unwrap();
    }

    #[test]
    fn orbit_socket_serves_the_control_client() {
        const CHILD_HOME: &str = "ORBIT_TEST_CONTROL_HOME";
        let Some(home) = std::env::var_os(CHILD_HOME) else {
            let home = crate::test_tmp().join(format!("orbit-control-{}", std::process::id()));
            std::fs::create_dir(&home).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "control::tests::orbit_socket_serves_the_control_client",
                ])
                .current_dir(&home)
                .env(CHILD_HOME, &home)
                .env("ORBIT_HOME", &home)
                .output();
            std::fs::remove_dir_all(home).unwrap();
            let output = output.unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        };

        let (tx, rx) = async_channel::unbounded();
        listen(tx);
        assert!(PathBuf::from(home).join("orbit.sock").exists());
        let path = std::env::current_dir().unwrap().join("orbit-shot.png");
        let server = std::thread::spawn(move || {
            for (expected, response) in [
                (json!({"status": true}), json!({"ok": true})),
                (json!({"shot": path}), json!({"path": path})),
            ] {
                let Request::Control { cmd, reply } = rx.recv_blocking().unwrap() else {
                    panic!("expected a control request");
                };
                assert_eq!(cmd, expected);
                reply.send(response).unwrap();
            }
        });
        assert_eq!(client(&["status".into()]), 0);
        assert_eq!(client(&["shot".into()]), 0);
        server.join().unwrap();
    }

    #[test]
    fn screenshot_publication_reserves_an_orbit_scratch_file() {
        let root = crate::test_tmp().join(format!("orbit-shot-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("capture.png");
        let scratch = root.join(format!(".orbit-shot-{}.png", std::process::id()));
        std::fs::write(&path, b"previous shot").unwrap();
        std::fs::write(&scratch, b"occupied scratch file").unwrap();
        let result = publish_shot(&path, b"new shot");
        let published = std::fs::read(path).unwrap();
        let occupied = std::fs::read(scratch).unwrap();
        std::fs::remove_dir_all(root).unwrap();

        assert_eq!(
            result
                .unwrap_err()
                .downcast::<std::io::Error>()
                .unwrap()
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(published, b"previous shot");
        assert_eq!(occupied, b"occupied scratch file");
    }

    #[test]
    fn a_second_launch_raises_the_running_window() {
        let dir = crate::test_tmp().join(format!("orbit-raise-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("orbit.sock");
        // Nothing running: this launch opens its own window.
        assert!(!raise_running_at(&path));
        // One running: it gets asked to come to the front.
        let listener = UnixListener::bind(&path).unwrap();
        let asked = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(b"{\"ok\":true}\n").unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        });
        assert!(raise_running_at(&path));
        assert_eq!(asked.join().unwrap(), json!({ "raise": true }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reply_timeout_allows_test_notification_permission_prompt() {
        assert!(reply_timeout(&json!({ "do": "app.test_notification" })) >= Duration::from_secs(45));
    }
}
