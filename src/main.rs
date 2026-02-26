mod hooks;
mod pty;
mod session;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "seshat-swarm", version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Wrap a command in a PTY and proxy it transparently (interactive).
    Wrap {
        #[arg(trailing_var_arg = true)]
        cmd: Vec<String>,
    },

    /// Spawn a command via the session API, wait for the SessionStart hook,
    /// then proxy stdin/stdout interactively.
    ///
    /// Requires `seshat-swarm install-hook` to be run once beforehand.
    Run {
        #[arg(trailing_var_arg = true)]
        cmd: Vec<String>,
    },

    /// Install the SessionStart hook into ~/.claude/settings.json.
    ///
    /// Run this once before using `seshat-swarm run`.
    InstallHook,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Wrap { cmd } => pty::wrap(cmd),
        Commands::Run { cmd } => run(cmd),
        Commands::InstallHook => hooks::install(),
    }
}

// ── run ───────────────────────────────────────────────────────────────────────

fn run(cmd: Vec<String>) -> anyhow::Result<()> {
    use std::io::{Read, Write};

    let (mut session, ready) = session::spawn(cmd)?;

    eprintln!("seshat: waiting for SessionStart hook…");
    let hook_json = ready.wait()?;
    eprintln!("seshat: ready — {hook_json}");

    // ── Interactive forwarding ────────────────────────────────────────────────
    //
    // Mirror what `wrap` does, but the I/O flows through the session channels
    // rather than directly to the PTY fd.

    let _raw_guard = pty::RawModeGuard::enter()?;

    // Thread: drain session output channel → our stdout
    let stdout_thread = {
        let output = std::mem::replace(
            // We can't move out of session.output directly because session is
            // used after this point (for send + kill).  Work around by swapping
            // the receiver out with a disconnected dummy.
            &mut session.output,
            {
                let (_, rx) = std::sync::mpsc::channel();
                rx
            },
        );
        std::thread::spawn(move || {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            while let Ok(chunk) = output.recv() {
                let _ = out.write_all(&chunk);
                let _ = out.flush();
            }
        })
    };

    // Main thread: our stdin → session input channel
    let stdin = std::io::stdin();
    let mut inp = stdin.lock();
    let mut buf = [0u8; 256];
    loop {
        match inp.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if session.send(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }

    drop(inp); // release stdin lock before wait
    stdout_thread.join().ok();

    let code = session.wait()?;
    // _raw_guard drops here — terminal restored before exit.
    std::process::exit(code as i32);
}
