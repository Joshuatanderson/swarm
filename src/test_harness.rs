//! UDS-based test control channel for E2E GUI tests.
//!
//! When `SESHAT_TEST_SOCKET` is set, the app opens a Unix domain socket and
//! accepts newline-delimited JSON commands. All commands default to slot 0.
//!
//!   {"cmd":"launch"}               or  {"cmd":"launch","slot":1}
//!   {"cmd":"kill"}                  or  {"cmd":"kill","slot":1}
//!   {"cmd":"status"}               or  {"cmd":"status","slot":1}
//!   {"cmd":"output"}               or  {"cmd":"output","slot":1}
//!   {"cmd":"content"}              or  {"cmd":"content","slot":1}
//!   {"cmd":"send_input","data":"x"} or  {"cmd":"send_input","data":"x","slot":1}

use crate::ui::{AgentStatus, Message};
use iced::Task;
use serde::Deserialize;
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

#[derive(Deserialize)]
struct Command {
    cmd: String,
    #[serde(default)]
    slot: usize,
    #[serde(default)]
    data: Option<String>,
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

                        let parsed: Command = match serde_json::from_str(&line) {
                            Ok(c) => c,
                            Err(e) => {
                                let resp = format!(
                                    "{{\"error\":\"{}\"}}\n",
                                    e.to_string().replace('"', "\\\"")
                                );
                                let _ = writer.write_all(resp.as_bytes());
                                let _ = writer.flush();
                                continue;
                            }
                        };

                        if parsed.slot >= NUM_SLOTS {
                            let resp = format!(
                                "{{\"error\":\"slot {} out of range (max {})\"}}\n",
                                parsed.slot,
                                NUM_SLOTS - 1
                            );
                            let _ = writer.write_all(resp.as_bytes());
                            let _ = writer.flush();
                            continue;
                        }

                        match parsed.cmd.as_str() {
                            "quit" => {
                                let _ = futures::executor::block_on(
                                    sender.send(Message::Quit),
                                );
                                return;
                            }
                            "launch" => {
                                let _ = futures::executor::block_on(
                                    sender.send(Message::Launch(parsed.slot)),
                                );
                            }
                            "kill" => {
                                let _ = futures::executor::block_on(
                                    sender.send(Message::Kill(parsed.slot)),
                                );
                            }
                            "send_input" => {
                                if let Some(data) = parsed.data {
                                    let _ = futures::executor::block_on(
                                        sender.send(Message::SendInput(parsed.slot, data)),
                                    );
                                }
                            }
                            "status" => {
                                let state = shared.lock().unwrap();
                                let status_str = match &state.slots[parsed.slot].status {
                                    AgentStatus::Idle => "idle",
                                    AgentStatus::Pending => "pending",
                                    AgentStatus::Ready(_) => "ready",
                                };
                                let resp = format!("{{\"status\":\"{status_str}\"}}\n");
                                let _ = writer.write_all(resp.as_bytes());
                                let _ = writer.flush();
                            }
                            "content" => {
                                let hex = {
                                    let state = shared.lock().unwrap();
                                    hex_encode(state.slots[parsed.slot].content_text.as_bytes())
                                };
                                let resp = format!("{{\"content\":\"{hex}\"}}\n");
                                let _ = writer.write_all(resp.as_bytes());
                                let _ = writer.flush();
                            }
                            "output" => {
                                let hex = {
                                    let state = shared.lock().unwrap();
                                    hex_encode(&state.slots[parsed.slot].output_log)
                                };
                                let resp = format!("{{\"output\":\"{hex}\"}}\n");
                                let _ = writer.write_all(resp.as_bytes());
                                let _ = writer.flush();
                            }
                            other => {
                                let resp = format!(
                                    "{{\"error\":\"unknown command: {}\"}}\n",
                                    other.replace('"', "\\\"")
                                );
                                let _ = writer.write_all(resp.as_bytes());
                                let _ = writer.flush();
                            }
                        }
                    }
                }

                let _ = done_tx.send(());
            });

            let _ = done_rx.await;
        },
    ))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
