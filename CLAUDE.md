# Style
- All code should follow the Rust style guide

## Claude subagents
Your context window is extremely valuable and whenever something uses a large amount of context, you should mention this to the user and ensure they're aware of it. When you are investigating multiple possibilities, you should use sub-agents if it is feasible.

## One-off scripts. 
If something only needs to be done once, you can write a one-off script for it or use command-line tools. If something regularly needs to be done as part of the testing harness or as part of your workflow, you should make a script for it and validate the script manually and then use that in order to save yourself context windows. 

# Design rules
- Never use timeouts to wait for events. Timeouts are a sign of poor design.
  Always find the native hook, signal, or blocking primitive that the system
  provides. Examples: named pipes, condition variables, channels, fsevents —
  never `sleep()` or a deadline loop.

# Decision points
- At any architectural or approach decision point — especially where multiple
  valid designs exist — stop and ask before proceeding. Do not guess or pick
  silently. Examples: choice of IPC mechanism, threading model, data structure
  for a buffer, API surface for a new module.

# Workflow rules
- Before starting, check whether a skill or /command already exists for the
  task. Use it instead of reinventing via plan mode or Task agents.
- When debugging, check config files and environment first before launching
  multi-step investigations.
- Keep generated output (docs, copy, comments) concise on the first pass.
  Do not over-explain unless asked.
- Focus on one task at a time. Do not address unrelated issues until the
  current task is complete, tested, and committed.

# Destructive / irreversible actions
- Never run destructive or hard-to-reverse operations (file deletions, force
  pushes, branch resets, deployments) without explicit user approval.
- When in doubt about blast radius, describe the action and ask first.

# Launch paths must stay in sync
Three files launch the GUI binary. All **must** use the identical pattern:
build with `cargo build --features gui --manifest-path <project>/Cargo.toml`,
then exec `<target>/debug/seshat-swarm ui -- <args>` with `SESHAT_TEST_SOCKET`
set. If you change the launch sequence in any one of these, update the others:
- `launch.sh` — user-facing launcher (aliased as `swarm` in ~/.zshrc)
- `tests/e2e_gui.rs` — `GuiProcess::spawn()`
- `tests/real_claude.sh` — real-Claude E2E test

# Toolchain
- `cargo` is not in shell PATH. Always use `~/.cargo/bin/cargo`.
