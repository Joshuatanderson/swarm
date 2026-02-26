use iced::{
    widget::{button, column, container, row, rule, scrollable, text, text_input},
    Element, Length, Task,
};
use std::sync::{Arc, Mutex};

const OUTPUT_MAX_BYTES: usize = 1_024 * 1_024; // 1 MB cap
const NUM_SLOTS: usize = 2;

// ── Messages ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Message {
    Launch(usize),
    SessionSpawned(usize),
    LaunchFailed(usize),
    Kill(usize),
    OutputChunk { slot: usize, data: Vec<u8> },
    OutputDone(usize),
    InputChanged(usize, String),
    InputSubmitted(usize),
    SendInput(usize, String),
    SelectSlot(usize),
    Quit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentStatus {
    Idle,
    Pending,
    Ready(u32),
}

// ── AgentSlot ────────────────────────────────────────────────────────────────

pub struct AgentSlot {
    id: usize,
    label: String,
    cmd: Vec<String>,
    status: AgentStatus,
    session: Option<crate::session::SessionHandle>,
    session_mailbox: Arc<Mutex<Option<(crate::session::SessionHandle, Vec<u8>)>>>,
    output_log: Vec<u8>,
    output_text: String,
    input_text: String,
}

impl AgentSlot {
    fn new(id: usize, cmd: Vec<String>) -> Self {
        Self {
            id,
            label: format!("Agent {}", id + 1),
            cmd,
            status: AgentStatus::Idle,
            session: None,
            session_mailbox: Arc::new(Mutex::new(None)),
            output_log: Vec::new(),
            output_text: String::new(),
            input_text: String::new(),
        }
    }

    fn append_output(&mut self, data: &[u8]) {
        self.output_log.extend(data);
        let stripped = crate::ansi::strip(data);
        let text = String::from_utf8_lossy(&stripped);
        self.output_text.push_str(&text);

        if self.output_text.len() > OUTPUT_MAX_BYTES {
            let drain = self.output_text.len() - OUTPUT_MAX_BYTES;
            let boundary = self.output_text.ceil_char_boundary(drain);
            self.output_text.drain(..boundary);
        }
    }

    fn launch(&mut self) -> Task<Message> {
        if self.status != AgentStatus::Idle {
            return Task::none();
        }
        self.status = AgentStatus::Pending;
        let cmd = self.cmd.clone();
        let mailbox = self.session_mailbox.clone();
        let slot = self.id;
        Task::perform(
            async move {
                let (tx, rx) = futures::channel::oneshot::channel::<()>();
                std::thread::spawn(move || {
                    let Ok(handle) = crate::session::spawn(cmd) else {
                        return;
                    };
                    if let Ok(first_chunk) = handle.output.recv() {
                        *mailbox.lock().unwrap() = Some((handle, first_chunk));
                        let _ = tx.send(());
                    }
                });
                rx.await.ok()
            },
            move |result| match result {
                Some(()) => Message::SessionSpawned(slot),
                None => Message::LaunchFailed(slot),
            },
        )
    }

    fn session_spawned(&mut self) -> Task<Message> {
        let entry = self.session_mailbox.lock().unwrap().take();
        if let Some((mut h, first_chunk)) = entry {
            let pid = h.pid().unwrap_or(0);
            let rx = h.take_output();
            self.append_output(&first_chunk);
            self.status = AgentStatus::Ready(pid);
            self.session = Some(h);
            let slot = self.id;

            Task::stream(iced::stream::channel(
                32,
                move |mut sender: futures::channel::mpsc::Sender<Message>| async move {
                    let (done_tx, done_rx) = futures::channel::oneshot::channel::<()>();
                    std::thread::spawn(move || {
                        use futures::sink::SinkExt;
                        while let Ok(chunk) = rx.recv() {
                            if futures::executor::block_on(
                                sender.send(Message::OutputChunk { slot, data: chunk }),
                            )
                            .is_err()
                            {
                                break;
                            }
                        }
                        let _ = futures::executor::block_on(sender.send(Message::OutputDone(slot)));
                        let _ = done_tx.send(());
                    });
                    let _ = done_rx.await;
                },
            ))
        } else {
            self.status = AgentStatus::Idle;
            Task::none()
        }
    }

    fn kill(&mut self) {
        if let Some(ref mut session) = self.session {
            let _ = session.kill();
        }
        self.session = None;
        self.output_log.clear();
        self.output_text.clear();
        self.status = AgentStatus::Idle;
    }
}

// ── State ────────────────────────────────────────────────────────────────────

pub struct State {
    slots: Vec<AgentSlot>,
    active_slot: usize,
    test_state: Arc<Mutex<crate::test_harness::TestState>>,
}

impl State {
    pub fn new(cmd: Vec<String>) -> Self {
        let slots = (0..NUM_SLOTS)
            .map(|i| AgentSlot::new(i, cmd.clone()))
            .collect();
        Self {
            slots,
            active_slot: 0,
            test_state: Arc::new(Mutex::new(crate::test_harness::TestState::new())),
        }
    }

    fn sync_test_state(&self) {
        let mut ts = self.test_state.lock().unwrap();
        for (i, slot) in self.slots.iter().enumerate() {
            ts.slots[i].status = slot.status.clone();
            ts.slots[i].output_log = slot.output_log.clone();
        }
        ts.active_slot = self.active_slot;
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = match message {
            Message::Launch(slot) => self.slots[slot].launch(),
            Message::SessionSpawned(slot) => self.slots[slot].session_spawned(),
            Message::LaunchFailed(slot) => {
                self.slots[slot].status = AgentStatus::Idle;
                Task::none()
            }
            Message::Kill(slot) => {
                self.slots[slot].kill();
                Task::none()
            }
            Message::OutputChunk { slot, data } => {
                self.slots[slot].append_output(&data);
                Task::none()
            }
            Message::OutputDone(slot) => {
                self.slots[slot].session = None;
                self.slots[slot].status = AgentStatus::Idle;
                Task::none()
            }
            Message::InputChanged(slot, value) => {
                self.slots[slot].input_text = value;
                Task::none()
            }
            Message::InputSubmitted(slot) => {
                let s = &mut self.slots[slot];
                if let Some(ref session) = s.session {
                    let line = format!("{}\n", s.input_text);
                    let _ = session.send(line.as_bytes());
                }
                s.input_text.clear();
                Task::none()
            }
            Message::SendInput(slot, data) => {
                if let Some(ref session) = self.slots[slot].session {
                    let _ = session.send(data.as_bytes());
                }
                Task::none()
            }
            Message::SelectSlot(idx) => {
                if idx < NUM_SLOTS {
                    self.active_slot = idx;
                }
                Task::none()
            }
            Message::Quit => {
                // Kill all running sessions before exiting.
                for slot in &mut self.slots {
                    slot.kill();
                }
                iced::exit()
            }
        };
        self.sync_test_state();
        task
    }

    fn view(&self) -> Element<'_, Message> {
        let active = self.active_slot;
        let slot = &self.slots[active];

        // Left panel: slot selector buttons.
        // Active = filled primary, inactive = outlined.
        let mut slot_list = column![].spacing(4).width(140);
        for s in &self.slots {
            let label = format!(
                "{} [{}]",
                s.label,
                match &s.status {
                    AgentStatus::Idle => "idle",
                    AgentStatus::Pending => "pending",
                    AgentStatus::Ready(_) => "ready",
                }
            );
            let is_active = s.id == active;
            let btn = button(text(label).size(13))
                .width(Length::Fill)
                .style(move |theme: &iced::Theme, status| {
                    if is_active {
                        iced::widget::button::primary(theme, status)
                    } else {
                        // Outlined style: transparent bg, primary-color border.
                        let palette = theme.extended_palette();
                        let border_color = palette.primary.base.color;
                        let text_color = palette.primary.base.text;
                        let mut style = iced::widget::button::Style {
                            background: None,
                            text_color: border_color,
                            border: iced::Border {
                                color: border_color,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        };
                        if matches!(status, iced::widget::button::Status::Hovered) {
                            style.background = Some(iced::Background::Color(
                                border_color.scale_alpha(0.15),
                            ));
                        }
                        if matches!(status, iced::widget::button::Status::Disabled) {
                            style.text_color = text_color.scale_alpha(0.3);
                            style.border.color = text_color.scale_alpha(0.3);
                        }
                        style
                    }
                });
            let btn = if is_active {
                btn
            } else {
                btn.on_press(Message::SelectSlot(s.id))
            };
            slot_list = slot_list.push(btn);
        }

        // Right panel: controls + output + input for the active slot.
        let launch_btn = button("Launch").on_press_maybe(
            (slot.status == AgentStatus::Idle).then_some(Message::Launch(active)),
        );

        let status_label = match &slot.status {
            AgentStatus::Idle => text("\u{2014}"),
            AgentStatus::Pending => text("Pending\u{2026}"),
            AgentStatus::Ready(_) => text("Ready"),
        };

        let kill_btn = button("Kill").on_press_maybe(
            matches!(slot.status, AgentStatus::Ready(_)).then_some(Message::Kill(active)),
        );

        let toolbar = row![launch_btn, status_label, kill_btn].spacing(12);

        let output_area = scrollable(text(&slot.output_text).size(13))
            .anchor_bottom()
            .width(Length::Fill)
            .height(Length::Fill);

        let input = text_input("Type here and press Enter\u{2026}", &slot.input_text)
            .on_input(move |v| Message::InputChanged(active, v))
            .on_submit(Message::InputSubmitted(active));

        let right_panel = column![toolbar, output_area, input]
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill);

        let content = row![
            slot_list,
            container(rule::vertical(1)).height(Length::Fill),
            right_panel,
        ]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill);

        column![
            text("Seshat Swarm").size(24),
            rule::horizontal(1),
            content,
        ]
        .spacing(8)
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

pub fn run(cmd: Vec<String>) -> anyhow::Result<()> {
    iced::application(
        move || {
            let state = State::new(cmd.clone());
            let harness_task = crate::test_harness::start(state.test_state.clone());
            (state, harness_task)
        },
        State::update,
        State::view,
    )
    .title("Seshat Swarm")
    .run()
    .map_err(|e| anyhow::anyhow!("iced: {e}"))
}

// ── Unit tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_launch_transitions_to_pending() {
        let mut state = State::new(vec!["echo".into(), "hi".into()]);
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        let _ = state.update(Message::Launch(0));
        assert_eq!(state.slots[0].status, AgentStatus::Pending);
    }

    #[test]
    fn session_spawned_transitions_to_ready() {
        let mut state = State::new(vec!["echo".into(), "hi".into()]);
        state.slots[0].status = AgentStatus::Pending;

        let handle = crate::session::spawn(vec!["echo".into(), "hello".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((handle, vec![]));

        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));
        assert!(state.slots[0].session.is_some());
    }

    #[test]
    fn launch_failed_returns_to_idle() {
        let mut state = State::new(vec!["echo".into()]);
        state.slots[0].status = AgentStatus::Pending;
        let _ = state.update(Message::LaunchFailed(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn kill_from_ready_returns_to_idle() {
        let mut state = State::new(vec!["cat".into()]);
        state.slots[0].status = AgentStatus::Pending;

        let handle = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((handle, vec![]));
        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));

        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        assert!(state.slots[0].session.is_none());
    }

    #[test]
    fn kill_from_idle_is_noop() {
        let mut state = State::new(vec!["echo".into()]);
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
    }

    #[test]
    fn output_chunk_appends_stripped_text() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: b"\x1b[31mhello\x1b[0m".to_vec(),
        });
        assert_eq!(state.slots[0].output_text, "hello");
    }

    #[test]
    fn output_truncation_at_cap() {
        let mut state = State::new(vec!["echo".into()]);
        let big = vec![b'A'; OUTPUT_MAX_BYTES + 100];
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: big,
        });
        assert!(
            state.slots[0].output_text.len() <= OUTPUT_MAX_BYTES,
            "output_text should be capped at {OUTPUT_MAX_BYTES}, got {}",
            state.slots[0].output_text.len()
        );
    }

    #[test]
    fn input_submitted_clears_field() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::InputChanged(0, "hello".into()));
        assert_eq!(state.slots[0].input_text, "hello");
        let _ = state.update(Message::InputSubmitted(0));
        assert!(state.slots[0].input_text.is_empty());
    }

    #[test]
    fn slots_are_independent() {
        let mut state = State::new(vec!["cat".into()]);

        // Launch slot 0.
        state.slots[0].status = AgentStatus::Pending;
        let h0 = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[0].session_mailbox.lock().unwrap() = Some((h0, vec![]));
        let _ = state.update(Message::SessionSpawned(0));
        assert!(matches!(state.slots[0].status, AgentStatus::Ready(_)));

        // Launch slot 1.
        state.slots[1].status = AgentStatus::Pending;
        let h1 = crate::session::spawn(vec!["cat".into()]).unwrap();
        *state.slots[1].session_mailbox.lock().unwrap() = Some((h1, vec![]));
        let _ = state.update(Message::SessionSpawned(1));
        assert!(matches!(state.slots[1].status, AgentStatus::Ready(_)));

        // Kill slot 0 — slot 1 is unaffected.
        let _ = state.update(Message::Kill(0));
        assert_eq!(state.slots[0].status, AgentStatus::Idle);
        assert!(matches!(state.slots[1].status, AgentStatus::Ready(_)));
    }

    #[test]
    fn select_slot_preserves_output() {
        let mut state = State::new(vec!["echo".into()]);
        let _ = state.update(Message::OutputChunk {
            slot: 0,
            data: b"slot0 output".to_vec(),
        });
        let _ = state.update(Message::OutputChunk {
            slot: 1,
            data: b"slot1 output".to_vec(),
        });

        let _ = state.update(Message::SelectSlot(1));
        assert_eq!(state.active_slot, 1);
        assert_eq!(state.slots[0].output_text, "slot0 output");
        assert_eq!(state.slots[1].output_text, "slot1 output");
    }
}
