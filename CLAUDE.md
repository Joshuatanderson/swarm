# Style
- All code should follow the Rust style guide

# Design rules
- Never use timeouts to wait for events. Timeouts are a sign of poor design.
  Always find the native hook, signal, or blocking primitive that the system
  provides. Examples: named pipes, condition variables, channels, fsevents —
  never `sleep()` or a deadline loop.
