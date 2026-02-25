mod pty;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "seshat-swarm", version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Wrap a command in a PTY and proxy it transparently
    Wrap {
        /// Command and arguments to run (after --)
        #[arg(trailing_var_arg = true)]
        cmd: Vec<String>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Wrap { cmd } => pty::wrap(cmd),
    }
}
