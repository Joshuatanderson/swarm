use anyhow::{Context, Result};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use std::ffi::CString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;


static FIFO_SEQ: AtomicU64 = AtomicU64::new(0);

// ── SessionHandle ─────────────────────────────────────────────────────────────

/// A running PTY session.
///
/// Dropping this sends SIGTERM to the child and makes a best-effort reap.
/// Call `.wait()` explicitly for a clean, blocking exit.
pub struct SessionHandle {
    child: Box<dyn portable_pty::Child>,
    /// Receives raw bytes from the child's stdout/stderr as they arrive.
    pub output: mpsc::Receiver<Vec<u8>>,
    input_tx: mpsc::SyncSender<Vec<u8>>,
    // Kept alive so the PTY master fd stays open for the lifetime of the session.
    _master: Box<dyn portable_pty::MasterPty>,
}

impl SessionHandle {
    /// Write raw bytes to the child's stdin (as if typed at the keyboard).
    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        self.input_tx
            .send(bytes.to_vec())
            .context("session input channel closed — child may have exited")
    }

    /// Move the output receiver out of the handle so it can be given to a
    /// display thread.  After this call, `handle.output` will never yield
    /// further messages; all output arrives on the returned receiver.
    pub fn take_output(&mut self) -> mpsc::Receiver<Vec<u8>> {
        // Replace with a permanently-empty channel so the field stays valid.
        let (_, empty) = mpsc::channel();
        std::mem::replace(&mut self.output, empty)
    }

    /// Send SIGTERM to the child process.
    pub fn kill(&mut self) -> Result<()> {
        if let Some(pid) = self.child.process_id() {
            let ret = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            anyhow::ensure!(ret == 0, "kill(SIGTERM) failed: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Block until the child exits; return its exit code.
    pub fn wait(&mut self) -> Result<u32> {
        Ok(self.child.wait().context("wait failed")?.exit_code())
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        let _ = self.kill();
        // Non-blocking reap so we don't leave a zombie.  If the child hasn't
        // died yet the OS will clean it up when our process exits.
        let _ = self.child.try_wait();
    }
}

// ── ReadySignal ───────────────────────────────────────────────────────────────

/// Blocks on a named pipe (FIFO) until Claude's `SessionStart` hook fires.
///
/// Created by `spawn()`; call `.wait()` to block until Claude is ready.
/// The FIFO is cleaned up automatically when this value is dropped.
///
/// # Setup required
///
/// The `SessionStart` hook must be installed:
/// ```
/// seshat-swarm install-hook
/// ```
pub struct ReadySignal {
    fifo_path: PathBuf,
    fd: i32,
}

impl ReadySignal {
    /// Block until Claude's `SessionStart` hook fires.
    ///
    /// The blocking primitive is a `read()` syscall on the FIFO — no polling,
    /// no timeout.  Returns the raw JSON payload Claude's hook received.
    pub fn wait(self) -> Result<String> {
        let mut buf = vec![0u8; 4096];
        let n = unsafe {
            libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
        };

        // Consume self without running Drop so we can close/remove manually.
        let (path, fd) = (self.fifo_path.clone(), self.fd);
        std::mem::forget(self);
        unsafe { libc::close(fd) };
        let _ = std::fs::remove_file(&path);

        anyhow::ensure!(
            n > 0,
            "ready FIFO closed without data — is the SessionStart hook installed?\n\
             Run `seshat-swarm install-hook` then restart."
        );
        Ok(String::from_utf8_lossy(&buf[..n as usize]).trim().to_owned())
    }
}

impl Drop for ReadySignal {
    fn drop(&mut self) {
        unsafe { libc::close(self.fd) };
        let _ = std::fs::remove_file(&self.fifo_path);
    }
}

// ── spawn ─────────────────────────────────────────────────────────────────────

/// Spawn `cmd` inside a PTY.
///
/// Returns:
/// - a `SessionHandle` for sending input, reading output, and controlling
///   the child process lifecycle.
/// - a `ReadySignal` whose `.wait()` blocks until the child fires the
///   `SessionStart` hook, signalling it is ready to accept input.
///
/// The child process inherits the env var `SESHAT_READY_PIPE` pointing at the
/// FIFO that `ReadySignal` monitors.  The `SessionStart` hook script writes to
/// this pipe when it fires, unblocking `.wait()`.
pub fn spawn(cmd: Vec<String>) -> Result<(SessionHandle, ReadySignal)> {
    anyhow::ensure!(!cmd.is_empty(), "spawn: no command specified");

    // ── Ready FIFO ───────────────────────────────────────────────────────────
    //
    // We open the FIFO O_RDWR so both ends are immediately "held open".
    // This means:
    //   - our read() blocks until data arrives (no need to poll)
    //   - the hook's write() never blocks on a missing reader (we are the reader)
    let fifo_path = std::env::temp_dir().join(format!(
        "seshat-ready-{}-{}.fifo",
        std::process::id(),
        FIFO_SEQ.fetch_add(1, Ordering::Relaxed),
    ));
    let fifo_cstr = CString::new(
        fifo_path.to_str().context("non-UTF8 temp dir path")?,
    )?;

    let ret = unsafe { libc::mkfifo(fifo_cstr.as_ptr(), 0o600) };
    anyhow::ensure!(
        ret == 0,
        "mkfifo failed: {}",
        std::io::Error::last_os_error()
    );

    let fifo_fd = unsafe { libc::open(fifo_cstr.as_ptr(), libc::O_RDWR) };
    if fifo_fd < 0 {
        let _ = std::fs::remove_file(&fifo_path);
        anyhow::bail!("open FIFO failed: {}", std::io::Error::last_os_error());
    }

    // ── PTY + child ──────────────────────────────────────────────────────────
    let (cols, rows) = crate::pty::terminal_size();
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .context("openpty failed")?;

    let mut cmd_builder = CommandBuilder::new(&cmd[0]);
    cmd_builder.args(&cmd[1..]);
    if let Ok(cwd) = std::env::current_dir() {
        cmd_builder.cwd(cwd);
    }
    // Tell the SessionStart hook where to signal readiness.
    cmd_builder.env(
        "SESHAT_READY_PIPE",
        fifo_path.to_str().context("non-UTF8 FIFO path")?,
    );

    let child = pair
        .slave
        .spawn_command(cmd_builder)
        .context("spawn_command failed")?;
    drop(pair.slave);

    let mut master_reader = pair.master.try_clone_reader().context("clone PTY reader")?;
    let mut master_writer = pair.master.take_writer().context("take PTY writer")?;

    // ── I/O threads ──────────────────────────────────────────────────────────

    // Thread: PTY master → output channel
    let (output_tx, output_rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match master_reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if output_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    // Thread: input channel → PTY master
    let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(8);
    std::thread::spawn(move || {
        for bytes in input_rx {
            if master_writer.write_all(&bytes).is_err() {
                break;
            }
        }
    });

    Ok((
        SessionHandle {
            child,
            output: output_rx,
            input_tx,
            _master: pair.master,
        },
        ReadySignal { fifo_path, fd: fifo_fd },
    ))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_captures_output_and_exit_code() {
        let (mut handle, _ready) =
            spawn(vec!["echo".into(), "hello from session".into()]).unwrap();

        let mut output = Vec::new();
        while let Ok(chunk) = handle.output.recv() {
            output.extend(chunk);
        }

        let text = String::from_utf8_lossy(&output);
        assert!(
            text.contains("hello from session"),
            "expected output to contain greeting, got: {text:?}"
        );

        let code = handle.wait().unwrap();
        assert_eq!(code, 0);
    }

    #[test]
    fn session_kill_terminates_child() {
        // `cat` with no args blocks reading stdin forever — good kill target.
        let (mut handle, _ready) = spawn(vec!["cat".into()]).unwrap();
        handle.kill().expect("kill should succeed");
        let code = handle.wait().unwrap();
        // SIGTERM causes a non-zero exit.
        assert_ne!(code, 0, "expected non-zero exit after SIGTERM");
    }

    #[test]
    fn ready_signal_unblocks_when_fifo_written() {
        // Spawn a shell that writes to $SESHAT_READY_PIPE then idles —
        // exactly what the real SessionStart hook does.
        let (mut handle, ready) = spawn(vec![
            "sh".into(),
            "-c".into(),
            r#"printf 'test-payload' >"$SESHAT_READY_PIPE"; sleep 60"#.into(),
        ])
        .unwrap();

        let payload = ready.wait().unwrap();
        assert_eq!(payload, "test-payload");

        handle.kill().ok();
    }

    #[test]
    fn take_output_yields_child_output() {
        let (mut handle, _ready) =
            spawn(vec!["echo".into(), "transferred".into()]).unwrap();

        // Move the receiver out of the handle, drain it, verify the content.
        let rx = handle.take_output();
        let mut output = Vec::new();
        while let Ok(chunk) = rx.recv() {
            output.extend(chunk);
        }

        assert!(
            String::from_utf8_lossy(&output).contains("transferred"),
            "expected 'transferred' in output after take_output()"
        );
        assert_eq!(handle.wait().unwrap(), 0);
    }
}
