//! UDS-based test control channel for E2E GUI tests.
//!
//! When `SESHAT_TEST_SOCKET` is set, the app opens a Unix domain socket and
//! accepts newline-delimited JSON commands. All commands default to slot 0.
//!
//!   {"cmd":"launch"}               or  {"cmd":"launch","slot":1}
//!   {"cmd":"kill"}                  or  {"cmd":"kill","slot":1}
//!   {"cmd":"status"}               or  {"cmd":"status","slot":1}
//!   {"cmd":"output"}               or  {"cmd":"output","slot":1}
//!   {"cmd":"send_input","data":"x"} or  {"cmd":"send_input","data":"x","slot":1}

use crate::ui::{AgentStatus, Message};
use iced::Task;
use std::io::{BufRead, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};

const NUM_SLOTS: usize = 2;

pub struct SlotState {
    pub status: AgentStatus,
    pub output_log: Vec<u8>,
    pub content_text: String,
}

pub struct TestState {
    pub slots: Vec<SlotState>,
    pub active_slot: usize,
}

impl TestState {
    pub fn new() -> Self {
        let slots = (0..NUM_SLOTS)
            .map(|_| SlotState {
                status: AgentStatus::Idle,
                output_log: Vec::new(),
                content_text: String::new(),
            })
            .collect();
        Self {
            slots,
            active_slot: 0,
        }
    }
}

/// Start the test harness if SESHAT_TEST_SOCKET is set.
pub fn start(shared: Arc<Mutex<TestState>>) -> Task<Message> {
    let path = match std::env::var("SESHAT_TEST_SOCKET") {
        Ok(p) if !p.is_empty() => p,
        _ => return Task::none(),
    };

    Task::stream(iced::stream::channel(
        32,
        move |mut sender: futures::channel::mpsc::Sender<Message>| async move {
            let (done_tx, done_rx) = futures::channel::oneshot::channel::<()>();
            std::thread::spawn(move || {
                use futures::sink::SinkExt;

                let _ = std::fs::remove_file(&path);
                let listener = match UnixListener::bind(&path) {
                    Ok(l) => l,
                    Err(_) => return,
                };

                // Accept connections in a loop so clients can reconnect
                // (e.g. repeated debug queries against a live instance).
                for stream_result in listener.incoming() {
                    let Ok(stream) = stream_result else { break };

                    let reader = std::io::BufReader::new(stream.try_clone().unwrap());
                    let mut writer = stream;

                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        let line = line.trim().to_string();
                        if line.is_empty() {
                            continue;
                        }

                        let slot = parse_slot(&line);

                        if line.contains("\"quit\"") {
                            let _ =
                                futures::executor::block_on(sender.send(Message::Quit));
                            return; // quit exits the listener entirely
                        } else if line.contains("\"launch\"") {
                            let _ = futures::executor::block_on(
                                sender.send(Message::Launch(slot)),
                            );
                        } else if line.contains("\"kill\"") {
                            let _ =
                                futures::executor::block_on(sender.send(Message::Kill(slot)));
                        } else if line.contains("\"send_input\"") {
                            if let Some(data) = parse_data(&line) {
                                let _ = futures::executor::block_on(
                                    sender.send(Message::SendInput(slot, data)),
                                );
                            }
                        } else if line.contains("\"status\"") {
                            let state = shared.lock().unwrap();
                            let status_str = match &state.slots[slot].status {
                                AgentStatus::Idle => "idle",
                                AgentStatus::Pending => "pending",
                                AgentStatus::Ready(_) => "ready",
                            };
                            let resp = format!("{{\"status\":\"{status_str}\"}}\n");
                            let _ = writer.write_all(resp.as_bytes());
                            let _ = writer.flush();
                        } else if line.contains("\"content\"") {
                            let state = shared.lock().unwrap();
                            let hex =
                                hex_encode(state.slots[slot].content_text.as_bytes());
                            let resp = format!("{{\"content\":\"{hex}\"}}\n");
                            let _ = writer.write_all(resp.as_bytes());
                            let _ = writer.flush();
                        } else if line.contains("\"output\"") {
                            let state = shared.lock().unwrap();
                            let hex = hex_encode(&state.slots[slot].output_log);
                            let resp = format!("{{\"output\":\"{hex}\"}}\n");
                            let _ = writer.write_all(resp.as_bytes());
                            let _ = writer.flush();
                        }
                    }
                    // Client disconnected — loop back to accept next connection.
                }

                let _ = done_tx.send(());
            });

            let _ = done_rx.await;
        },
    ))
}

/// Extract `"slot":N` from JSON, defaulting to 0.
fn parse_slot(line: &str) -> usize {
    if let Some(pos) = line.find("\"slot\":") {
        let rest = &line[pos + 7..];
        let digit_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        rest[..digit_end].parse().unwrap_or(0)
    } else {
        0
    }
}

/// Extract `"data":"..."` from JSON.
fn parse_data(line: &str) -> Option<String> {
    let marker = "\"data\":\"";
    let start = line.find(marker)? + marker.len();
    let end = line[start..].find('"')? + start;
    // Unescape \n
    Some(line[start..end].replace("\\n", "\n"))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
