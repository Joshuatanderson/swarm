//! E2E test for the GUI via the UDS test harness.
//!
//! Requires `--features gui` and a display context (macOS/X11/Wayland).
//! The test launches the binary, connects to the control socket, and drives
//! the GUI through its state machine.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};

/// Monotonic counter for unique socket paths (safe under --test-threads=N).
static TEST_ID: AtomicU32 = AtomicU32::new(0);

fn unique_socket_path(label: &str) -> String {
    let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
    format!(
        "{}/seshat-test-{label}-{}-{id}.sock",
        std::env::temp_dir().display(),
        std::process::id(),
    )
}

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

// ── Slot-aware helpers (all commands target a specific slot) ─────────────

fn get_status(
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

fn wait_for_status(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let status = get_status(writer, reader, slot);
        if status == target {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("slot {slot} status never reached '{target}'");
}

fn get_output(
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

fn get_content(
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

fn wait_for_output_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let output = get_output(writer, reader, slot);
        if output.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let output = get_output(writer, reader, slot);
    panic!("slot {slot} output never contained '{target}', got: {output:?}");
}

fn wait_for_content_contains(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
    target: &str,
) {
    for _ in 0..200 {
        let content = get_content(writer, reader, slot);
        if content.contains(target) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let content = get_content(writer, reader, slot);
    panic!("slot {slot} content never contained '{target}', got: {content:?}");
}

// ── GuiProcess ──────────────────────────────────────────────────────────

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

// ── Tests ───────────────────────────────────────────────────────────────

#[test]
fn quit_closes_app() {
    let socket_path = unique_socket_path("quit");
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
    let socket_path = unique_socket_path("echo");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo hello; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Initial status should be idle.
    let status = get_status(&mut writer, &mut reader, 0);
    assert_eq!(status, "idle", "expected idle on start, got {status}");

    // Launch the agent (fire-and-forget, no response).
    fire(&mut writer, r#"{"cmd":"launch"}"#);

    // Wait for ready — the first output chunk ("hello\n") triggers it.
    wait_for_status(&mut writer, &mut reader, 0, "ready");

    // Verify raw output contains "hello".
    let output = get_output(&mut writer, &mut reader, 0);
    assert!(
        output.contains("hello"),
        "expected raw output to contain 'hello', got: {output:?}"
    );

    // Verify the display pipeline (content_text) also contains "hello".
    let content = get_content(&mut writer, &mut reader, 0);
    assert!(
        content.contains("hello"),
        "expected displayed content to contain 'hello', got: {content:?}"
    );

    // Clean up: kill the lingering cat.
    fire(&mut writer, r#"{"cmd":"kill"}"#);
    wait_for_status(&mut writer, &mut reader, 0, "idle");
}

#[test]
fn launch_and_kill_cat() {
    let socket_path = unique_socket_path("kill");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch cat (long-running, fire-and-forget).
    fire(&mut writer, r#"{"cmd":"launch"}"#);

    // Wait for ready.
    wait_for_status(&mut writer, &mut reader, 0, "ready");

    // Kill it (fire-and-forget).
    fire(&mut writer, r#"{"cmd":"kill"}"#);

    // Wait for idle.
    wait_for_status(&mut writer, &mut reader, 0, "idle");
}

#[test]
fn cat_echo_round_trip() {
    let socket_path = unique_socket_path("cat");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch and wait for ready.
    fire(&mut writer, r#"{"cmd":"launch"}"#);
    wait_for_status(&mut writer, &mut reader, 0, "ready");

    // Send input to cat — it should echo it back.
    fire(
        &mut writer,
        r#"{"cmd":"send_input","data":"hello from test\r"}"#,
    );

    // Wait for the echoed input to appear in both raw output and display content.
    wait_for_output_contains(&mut writer, &mut reader, 0, "hello from test");
    wait_for_content_contains(&mut writer, &mut reader, 0, "hello from test");

    // Clean up.
    fire(&mut writer, r#"{"cmd":"kill"}"#);
    wait_for_status(&mut writer, &mut reader, 0, "idle");
}

#[test]
fn dual_instance_independent_output() {
    let socket_path = unique_socket_path("dual");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Launch slot 0.
    fire(&mut writer, r#"{"cmd":"launch","slot":0}"#);
    wait_for_status(&mut writer, &mut reader, 0, "ready");

    // Launch slot 1.
    fire(&mut writer, r#"{"cmd":"launch","slot":1}"#);
    wait_for_status(&mut writer, &mut reader, 1, "ready");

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
    wait_for_output_contains(&mut writer, &mut reader, 0, "alpha");
    wait_for_output_contains(&mut writer, &mut reader, 1, "bravo");
    wait_for_content_contains(&mut writer, &mut reader, 0, "alpha");
    wait_for_content_contains(&mut writer, &mut reader, 1, "bravo");

    // Kill slot 0 — slot 1 should still be ready.
    fire(&mut writer, r#"{"cmd":"kill","slot":0}"#);
    wait_for_status(&mut writer, &mut reader, 0, "idle");
    let s1 = get_status(&mut writer, &mut reader, 1);
    assert_eq!(s1, "ready", "slot 1 should still be ready after killing slot 0");

    // Clean up slot 1.
    fire(&mut writer, r#"{"cmd":"kill","slot":1}"#);
    wait_for_status(&mut writer, &mut reader, 1, "idle");
}

fn get_slot_count(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
) -> usize {
    let resp = query(writer, reader, r#"{"cmd":"slot_count"}"#);
    let trimmed = resp.trim();
    // Parse {"slot_count":N}
    trimmed
        .trim_start_matches(r#"{"slot_count":"#)
        .trim_end_matches('}')
        .parse()
        .unwrap_or(0)
}

fn get_tier(
    writer: &mut UnixStream,
    reader: &mut BufReader<UnixStream>,
    slot: usize,
) -> String {
    let cmd = format!(r#"{{"cmd":"tier","slot":{slot}}}"#);
    let resp = query(writer, reader, &cmd);
    resp.trim()
        .trim_start_matches(r#"{"tier":""#)
        .trim_end_matches(r#""}"#)
        .to_string()
}

#[test]
fn train_new_villager() {
    let socket_path = unique_socket_path("train");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    // Initial slot count should be 2.
    let initial_count = get_slot_count(&mut writer, &mut reader);
    assert_eq!(initial_count, 2, "expected 2 initial slots, got {initial_count}");

    // Train a new villager.
    fire(&mut writer, r#"{"cmd":"train","data":"sonnet"}"#);

    // Wait for the new slot to appear.
    for _ in 0..200 {
        let count = get_slot_count(&mut writer, &mut reader);
        if count > initial_count {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let new_count = get_slot_count(&mut writer, &mut reader);
    assert_eq!(new_count, initial_count + 1, "expected slot count to increase by 1");

    // Verify the new slot's tier is sonnet.
    let tier = get_tier(&mut writer, &mut reader, new_count - 1);
    assert_eq!(tier, "sonnet", "expected sonnet tier, got {tier}");

    // Verify the new slot starts running (pending then ready).
    wait_for_status(&mut writer, &mut reader, new_count - 1, "ready");

    // Clean up.
    for i in 0..new_count {
        fire(
            &mut writer,
            &format!(r#"{{"cmd":"kill","slot":{i}}}"#),
        );
        wait_for_status(&mut writer, &mut reader, i, "idle");
    }
}

#[test]
fn remove_slot() {
    let socket_path = unique_socket_path("remove");
    let _proc = GuiProcess::spawn(&["sh", "-c", "echo ready; exec cat"], &socket_path);

    let stream = connect_uds(&socket_path);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    let initial_count = get_slot_count(&mut writer, &mut reader);

    // Train a new slot.
    fire(&mut writer, r#"{"cmd":"train","data":"sonnet"}"#);

    // Wait for it to appear.
    for _ in 0..200 {
        if get_slot_count(&mut writer, &mut reader) > initial_count {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let after_train = get_slot_count(&mut writer, &mut reader);
    assert_eq!(after_train, initial_count + 1);

    // Wait for the new slot to be ready, then kill it.
    let new_idx = after_train - 1;
    wait_for_status(&mut writer, &mut reader, new_idx, "ready");
    fire(
        &mut writer,
        &format!(r#"{{"cmd":"kill","slot":{new_idx}}}"#),
    );
    wait_for_status(&mut writer, &mut reader, new_idx, "idle");

    // Remove the idle slot.
    fire(
        &mut writer,
        &format!(r#"{{"cmd":"remove","slot":{new_idx}}}"#),
    );

    // Wait for slot count to decrease.
    for _ in 0..200 {
        if get_slot_count(&mut writer, &mut reader) < after_train {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let after_remove = get_slot_count(&mut writer, &mut reader);
    assert_eq!(after_remove, initial_count, "slot count should return to initial after remove");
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
