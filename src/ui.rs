use iced::{
    widget::{button, column, rule, text},
    Element, Task,
};

#[derive(Debug, Clone)]
pub enum Message {
    Launch,
    Ready { pid: u32 },
    LaunchFailed,
    Kill,
}

#[derive(Debug, Clone, PartialEq)]
enum AgentStatus {
    Idle,
    Pending,
    Ready(u32),
}

struct State {
    cmd: Vec<String>,
    status: AgentStatus,
}

impl State {
    fn new(cmd: Vec<String>) -> Self {
        Self { cmd, status: AgentStatus::Idle }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Launch => {
                self.status = AgentStatus::Pending;
                let cmd = self.cmd.clone();
                Task::perform(
                    async move {
                        let (tx, rx) = futures::channel::oneshot::channel::<u32>();
                        std::thread::spawn(move || {
                            let Ok(handle) = crate::session::spawn(cmd) else { return };
                            let pid = handle.pid().unwrap_or(0);
                            if handle.output.recv().is_ok() {
                                let _ = tx.send(pid);
                                // Drain output until the child exits naturally.
                                while handle.output.recv().is_ok() {}
                            }
                        });
                        rx.await.ok()
                    },
                    |result| match result {
                        Some(pid) => Message::Ready { pid },
                        None => Message::LaunchFailed,
                    },
                )
            }
            Message::Ready { pid } => {
                self.status = AgentStatus::Ready(pid);
                Task::none()
            }
            Message::LaunchFailed => {
                self.status = AgentStatus::Idle;
                Task::none()
            }
            Message::Kill => {
                if let AgentStatus::Ready(pid) = self.status {
                    unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
                }
                self.status = AgentStatus::Idle;
                Task::none()
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let launch_btn = button("Launch Agent").on_press_maybe(
            (self.status == AgentStatus::Idle).then_some(Message::Launch),
        );

        let status_label = match &self.status {
            AgentStatus::Idle => text("—"),
            AgentStatus::Pending => text("Pending…"),
            AgentStatus::Ready(_) => text("Ready"),
        };

        let kill_btn = if let AgentStatus::Ready(_) = self.status {
            Some(button("Kill Agent").on_press(Message::Kill))
        } else {
            None
        };

        let mut col = column![
            text("Seshat Swarm").size(24),
            rule::horizontal(1),
            launch_btn,
            status_label,
        ]
        .spacing(12)
        .padding(20);

        if let Some(btn) = kill_btn {
            col = col.push(btn);
        }

        col.into()
    }
}

pub fn run(cmd: Vec<String>) -> anyhow::Result<()> {
    iced::application(
        move || (State::new(cmd.clone()), Task::none()),
        State::update,
        State::view,
    )
    .title("Seshat Swarm")
    .run()
    .map_err(|e| anyhow::anyhow!("iced: {e}"))
}
