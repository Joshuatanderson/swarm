//! E2E test for the GUI via the UDS test harness.
//!
//! Requires `--features gui` and a display context (macOS/X11/Wayland).
//! The test launches the binary, connects to the control socket, and drives
//! the GUI through its state machine.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};

/// Helper: connect to the UDS, retrying until the harness binds it.
/// Uses filesystem polling (acceptable in test infrastructure).
fn connect_uds(path: &str) -> UnixStream {
    for _ in 0..100 {
        if let Ok(stream) = UnixStream::connect(path) {
            return stream;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("could not connect to test socket at {path} within 5s");
}

/// Send a command that does NOT produce a response (launch, kill).
fn fire(writer: &mut impl Write, cmd: &str) {
    writer.write_all(cmd.as_bytes()).unwrap();
    writer.write_all(b"\n").unwrap();
    writer.flush().unwrap();
}

/// Send a command and read the JSON response line (status, output).
fn query(writer: &mut impl Write, reader: &mut BufReader<UnixStream>, cmd: &str) -> String {
    writer.write_all(cmd.as_bytes()).unwrap();
    writer.write_all(b"\n").unwrap();
    writer.flush().unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    line
}

fn get_status(writer: &mut UnixStream, reader: &mut BufReader<UnixStream>) -> String {
    let resp = query(writer, reader, r#"{"cmd":"status"}"#);
    // Extract status value from {"status":"..."}
    resp.trim()
        .trim_start_matches(r#"{"status":""#)
        .trim_end_matches(r#""}"#)
        .to_string()
}

fn wait_for_status(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    target: &str,
) {
    // Poll status via request-response (not busy-waiting on I/O).
    for _ in 0..200 {
        let status = get_status(writer, reader);
        if status == target {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("status never reached '{target}'");
}

struct GuiProcess {
    child: Child,
    socket_path: String,
}

impl GuiProcess {
    fn spawn(cmd: &[&str], socket_path: &str) -> Self {
        // Build the binary — same command as launch.sh.
        let manifest = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        let status = Command::new(env!("CARGO"))
            .args(["build", "--features", "gui", "--manifest-path", &manifest])
            .status()
            .expect("cargo build failed");
        assert!(status.success(), "cargo build --features gui failed");

        let binary = format!(
            "{}/debug/seshat-swarm",
            std::env::var("CARGO_TARGET_DIR")
                .unwrap_or_else(|_| format!("{}/target", env!("CARGO_MANIFEST_DIR")))
        );

        let mut args = vec!["ui", "--"];
        args.extend_from_slice(cmd);

        let child = Command::new(&binary)
            .args(&args)
            .env("SESHAT_TEST_SOCKET", socket_path)
            .spawn()
            .unwrap_or_else(|e| panic!("failed to spawn {binary}: {e}"));

        Self {
            child,
            socket_path: socket_path.to_string(),
        }
    }
}

impl Drop for GuiProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

#[test]
fn quit_closes_app() {
    let socket_path = format!("/tmp/seshat-test-quit-{}.sock", std::process::id());
    let mut proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();

    // Send quit command.
    fire(&mut writer, r#"{"cmd":"quit"}"#);

    // The process should exit cleanly within a few seconds.
    let status = proc.child.wait().expect("wait failed");
    assert!(status.success(), "expected clean exit, got {status:?}");

    // Prevent Drop from trying to kill an already-exited process.
    let _ = std::fs::remove_file(&proc.socket_path);
    // Leak the GuiProcess so Drop doesn't double-kill.
    std::mem::forget(proc);
}

#[test]
fn launch_echo_and_verify_output() {
    let socket_path = format!("/tmp/seshat-test-{}.sock", std::process::id());
    // Use "echo hello; cat" so the process stays alive for status polling.
    // Plain `echo` finishes so fast the entire cycle races past the test.
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo hello; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Initial status should be idle.
    let status = get_status(&mut writer, &mut reader);
    assert_eq!(status, "idle", "expected idle on start, got {status}");

    // Launch the agent (fire-and-forget, no response).
    fire(&mut writer, r#"{"cmd":"launch"}"#);

    // Wait for ready — the first output chunk ("hello\n") triggers it.
    wait_for_status(&mut writer, &mut reader, "ready");

    // Verify raw output contains "hello".
    let output = get_output(&mut writer, &mut reader);
    assert!(
        output.contains("hello"),
        "expected raw output to contain 'hello', got: {output:?}"
    );

    // Verify the display pipeline (content_text) also contains "hello".
    let content = get_content(&mut writer, &mut reader);
    assert!(
        content.contains("hello"),
        "expected displayed content to contain 'hello', got: {content:?}"
    );

    // Clean up: kill the lingering cat.
    fire(&mut writer, r#"{"cmd":"kill"}"#);
    wait_for_status(&mut writer, &mut reader, "idle");
}

#[test]
fn launch_and_kill_cat() {
    let socket_path = format!("/tmp/seshat-test-kill-{}.sock", std::process::id());
    // cat alone produces no output, so the ready-signal would never fire.
    // Use sh to echo first (satisfies ready signal), then block on cat.
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch cat (long-running, fire-and-forget).
    fire(&mut writer, r#"{"cmd":"launch"}"#);

    // Wait for ready.
    wait_for_status(&mut writer, &mut reader, "ready");

    // Kill it (fire-and-forget).
    fire(&mut writer, r#"{"cmd":"kill"}"#);

    // Wait for idle.
    wait_for_status(&mut writer, &mut reader, "idle");
}

fn get_output(writer: &mut UnixStream, reader: &mut BufReader<UnixStream>) -> String {
    let resp = query(writer, reader, r#"{"cmd":"output"}"#);
    let hex = resp
        .trim()
        .trim_start_matches(r#"{"output":""#)
        .trim_end_matches(r#""}"#)
        .to_string();
    String::from_utf8_lossy(&hex_decode(&hex)).to_string()
}

/// Get the processed display content (what the GUI actually shows).
fn get_content(writer: &mut UnixStream, reader: &mut BufReader<UnixStream>) -> String {
    let resp = query(writer, reader, r#"{"cmd":"content"}"#);
    let hex = resp
        .trim()
        .trim_start_matches(r#"{"content":""#)
        .trim_end_matches(r#""}"#)
        .to_string();
    String::from_utf8_lossy(&hex_decode(&hex)).to_string()
}

/// Wait for output to contain a target substring.
fn wait_for_output_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    target: &str,
) {
    for _ in 0..200 {
        let output = get_output(writer, reader);
        if output.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let output = get_output(writer, reader);
    panic!("output never contained '{target}', got: {output:?}");
}

/// Wait for displayed content (content_text) to contain a target substring.
fn wait_for_content_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    target: &str,
) {
    for _ in 0..200 {
        let content = get_content(writer, reader);
        if content.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let content = get_content(writer, reader);
    panic!("content never contained '{target}', got: {content:?}");
}

#[test]
fn cat_echo_round_trip() {
    let socket_path = format!("/tmp/seshat-test-cat-{}.sock", std::process::id());
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch and wait for ready.
    fire(&mut writer, r#"{"cmd":"launch"}"#);
    wait_for_status(&mut writer, &mut reader, "ready");

    // Send input to cat — it should echo it back.
    fire(
        &mut writer,
        r#"{"cmd":"send_input","data":"hello from test\r"}"#,
    );

    // Wait for the echoed input to appear in both raw output and display content.
    wait_for_output_contains(&mut writer, &mut reader, "hello from test");
    wait_for_content_contains(&mut writer, &mut reader, "hello from test");

    // Clean up.
    fire(&mut writer, r#"{"cmd":"kill"}"#);
    wait_for_status(&mut writer, &mut reader, "idle");
}

// ── Slot-targeted helpers ─────────────────────────────────────────────────

fn get_status_slot(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
) -> String {
    let cmd = format!(r#"{{"cmd":"status","slot":{slot}}}"#);
    let resp = query(writer, reader, &cmd);
    resp.trim()
        .trim_start_matches(r#"{"status":""#)
        .trim_end_matches(r#""}"#)
        .to_string()
}

fn wait_for_status_slot(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let status = get_status_slot(writer, reader, slot);
        if status == target {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("slot {slot} status never reached '{target}'");
}

fn get_output_slot(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
) -> String {
    let cmd = format!(r#"{{"cmd":"output","slot":{slot}}}"#);
    let resp = query(writer, reader, &cmd);
    let hex = resp
        .trim()
        .trim_start_matches(r#"{"output":""#)
        .trim_end_matches(r#""}"#)
        .to_string();
    String::from_utf8_lossy(&hex_decode(&hex)).to_string()
}

fn get_content_slot(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
) -> String {
    let cmd = format!(r#"{{"cmd":"content","slot":{slot}}}"#);
    let resp = query(writer, reader, &cmd);
    let hex = resp
        .trim()
        .trim_start_matches(r#"{"content":""#)
        .trim_end_matches(r#""}"#)
        .to_string();
    String::from_utf8_lossy(&hex_decode(&hex)).to_string()
}

fn wait_for_output_slot_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let output = get_output_slot(writer, reader, slot);
        if output.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let output = get_output_slot(writer, reader, slot);
    panic!("slot {slot} output never contained '{target}', got: {output:?}");
}

fn wait_for_content_slot_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let content = get_content_slot(writer, reader, slot);
        if content.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let content = get_content_slot(writer, reader, slot);
    panic!("slot {slot} content never contained '{target}', got: {content:?}");
}

#[test]
fn dual_instance_independent_output() {
    let socket_path = format!("/tmp/seshat-test-dual-{}.sock", std::process::id());
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch slot 0.
    fire(&mut writer, r#"{"cmd":"launch","slot":0}"#);
    wait_for_status_slot(&mut writer, &mut reader, 0, "ready");

    // Launch slot 1.
    fire(&mut writer, r#"{"cmd":"launch","slot":1}"#);
    wait_for_status_slot(&mut writer, &mut reader, 1, "ready");

    // Send different inputs to each slot.
    fire(
        &mut writer,
        r#"{"cmd":"send_input","slot":0,"data":"alpha\r"}"#,
    );
    fire(
        &mut writer,
        r#"{"cmd":"send_input","slot":1,"data":"bravo\r"}"#,
    );

    // Verify each slot got its own output (raw and displayed).
    wait_for_output_slot_contains(&mut writer, &mut reader, 0, "alpha");
    wait_for_output_slot_contains(&mut writer, &mut reader, 1, "bravo");
    wait_for_content_slot_contains(&mut writer, &mut reader, 0, "alpha");
    wait_for_content_slot_contains(&mut writer, &mut reader, 1, "bravo");

    // Kill slot 0 — slot 1 should still be ready.
    fire(&mut writer, r#"{"cmd":"kill","slot":0}"#);
    wait_for_status_slot(&mut writer, &mut reader, 0, "idle");
    let s1 = get_status_slot(&mut writer, &mut reader, 1);
    assert_eq!(s1, "ready", "slot 1 should still be ready after killing slot 0");

    // Clean up slot 1.
    fire(&mut writer, r#"{"cmd":"kill","slot":1}"#);
    wait_for_status_slot(&mut writer, &mut reader, 1, "idle");
}

fn hex_decode(hex: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let mut chars = hex.chars();
    while let (Some(a), Some(b)) = (chars.next(), chars.next()) {
        let byte = u8::from_str_radix(&format!("{a}{b}"), 16).unwrap_or(0);
        bytes.push(byte);
    }
    bytes
}
