# Style
- All code should follow the Rust style guide

## Rust conventions (project-specific)
- RAII guards for stateful resources (`RawModeGuard`, log files) — enter on
  construction, restore on Drop
- Fallible construction: `fn enter() -> Option<Self>` (not Result when the
  "error" is just "not applicable")
- Test commands that produce output must stay alive: `sh -c "echo X; exec cat"`
- `\r` (CR) for Enter in PTY input, not `\n` — matches real terminal behavior
- Use `anyhow` for fallible returns in binaries, not custom error types

## Claude subagents
Your context window is extremely valuable and whenever something uses a large
amount of context, you should mention this to the user and ensure they're aware
of it. When you are investigating multiple possibilities, you should use
sub-agents if it is feasible.

**Always delegate search tasks to sub-agents.** Any task where:
- The target is simple to verify (a URL, file path, config value, API endpoint)
- The search path is not overly complicated
…should be handed to a sub-agent immediately rather than consuming main context
with trial-and-error searches. This is a common pattern that eats context fast.

## One-off scripts
If something only needs to be done once, you can write a one-off script for it
or use command-line tools. If something regularly needs to be done as part of
the testing harness or as part of your workflow, you should make a script for it
and validate the script manually and then use that in order to save context.

# Design rules
- Never use timeouts to wait for events. Timeouts are a sign of poor design.
  Always find the native hook, signal, or blocking primitive that the system
  provides. Examples: named pipes, condition variables, channels, fsevents —
  never `sleep()` or a deadline loop.
- **No magic numbers.** Every literal used for layout, sizing, timing, buffer
  capacity, or threshold must be a named constant at the top of the module.
  The only acceptable inline literals are `0`, `1` (for
  incrementing/indexing), and string literals.

## PTY input rule
Trailing control chars (bytes < 0x20, except tab) MUST be split from text and
deferred to the next event-loop tick via `Task::done(Message::SendInput(...))`.
Raw-mode programs (Claude Code) only recognize control chars when they arrive as
a separate `read()` event — back-to-back PTY writes get coalesced by the kernel.
This split lives in `SendInput` (the universal input funnel), not per-caller.
Never bypass this — it is the difference between input working and silently failing.

# Decision points
- Stop and ask **only** when proceeding is unsafe or there is a genuine
  architectural/pattern decision with multiple valid designs. Examples:
  choice of IPC mechanism, threading model, data structure for a buffer,
  API surface for a new module.
- If proceeding is safe and the path is clear, just do it — don't block on
  trivial choices or confirmations.

# Workflow rules
- Before starting, check whether a skill or /command already exists for the
  task. Use it instead of reinventing via plan mode or Task agents.
- When debugging, check config files and environment first before launching
  multi-step investigations.
- Keep generated output (docs, copy, comments) concise on the first pass.
  Do not over-explain unless asked.
- Focus on one task at a time. Do not address unrelated issues until the
  current task is complete, tested, and committed.

# Custom agents
Project agents live in `.claude/agents/`. Use these before writing ad-hoc prompts:
- `pty-debugger` — PTY/terminal/raw-mode investigation
- `iced-expert` — Iced 0.14 API questions and UI changes
- `e2e-writer` — writing new E2E tests using the UDS harness
- `rust-tester` — test strategy, hard-to-deterministic tests, coverage gaps
- `asset-search` — find files, URLs, config values, factual answers (haiku, cheap)
- `audio-engineer` — audio analysis, processing, format conversion, rodio compatibility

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

# Testing quick reference
```
# Headless (no GUI, fast — 7 tests):
~/.cargo/bin/cargo test

# GUI unit tests (no display needed — 36 tests):
~/.cargo/bin/cargo test --features gui --bin seshat-swarm

# E2E (needs display — 5 tests, ~3s):
~/.cargo/bin/cargo test --features gui --test e2e_gui

# Pre-commit hook runs headless + GUI unit automatically.
```

# Toolchain
- `cargo` is not in shell PATH. Always use `~/.cargo/bin/cargo`.

# 0 A.D. asset source
- **Local clone**: `/Users/joshuaanderson/Desktop/code/0ad/` (sister directory)
  - Cloned from **Gitea** — has LFS pointers that may not resolve (LFS objects
    not always available). Binary files in the local clone may be 129-byte LFS
    stubs instead of real data. Always verify with `file <path>` before using.
- **Live repo**: https://gitea.wildfiregames.com/0ad/0ad (Gitea, canonical)
- **GitHub mirror**: https://github.com/0ad/0ad (read-only)
  - Does **not** use LFS — raw files are served directly. Use GitHub raw URLs
    to fetch assets when the local clone has broken LFS pointers.
  - Raw URL pattern: `https://raw.githubusercontent.com/0ad/0ad/master/<path>`
- **Do not confuse Gitea and GitHub.** They are separate hosts with different
  storage backends. The local clone is from Gitea, not GitHub.
- Asset root: `binaries/data/mods/public/`
- License: CC-BY-SA 3.0

# Isometric lighting standard
RTS genre convention — light from upper-left, shadows to lower-right.
All sprites and shadows are rendered via `scripts/render_iso_sprite.py`.

| Constant | Value | Rationale |
|----------|-------|-----------|
| `CAMERA_ROT_X_DEG` | 60.0 | Classic isometric pitch |
| `CAMERA_ROT_Z_DEG` | 45.0 | Classic isometric yaw |
| `LIGHT_ROT_X_DEG` | 45.0 | 45° elevation — shadow length ≈ unit height (genre standard) |
| `LIGHT_ROT_Z_DEG` | 0.0 | Casts shadows to lower-right in our camera setup (empirically verified) |
| `LIGHT_ENERGY` | 3.0 | Sun lamp intensity |
| `AMBIENT_COLOR` | (0.31, 0.37, 0.52) | Cool fill from 0 A.D.'s `LightEnv.cpp` default |
| `AMBIENT_STRENGTH` | 1.0 | Fills shadow-facing sides so figures stay visible |
| `SHADOW_RENDER_SAMPLES` | 32 | Cycles shadow catcher — clean output in <1s |

Shadow pass uses Cycles shadow catcher (ground plane at mesh min-Z,
mesh hidden from camera but still casting shadows). Sprite pass uses
EEVEE. Both share the same camera framing so output is pixel-aligned.
