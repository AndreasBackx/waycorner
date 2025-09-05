use std::{
    borrow::Borrow,
    cmp,
    process::Command,
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
    env,
};

use anyhow::Result;
use regex::Regex;
use tracing::{debug, info};
use serde_json::{Value, from_slice};

use crate::config::CornerConfig;

#[derive(Debug, PartialEq)]
pub enum CornerEvent {
    Enter,
    Leave,
}

#[allow(clippy::type_complexity)]
#[derive(Debug)]
pub struct Corner {
    pub config: CornerConfig,
    pub channel: (
        Arc<Mutex<Sender<CornerEvent>>>,
        Arc<Mutex<Receiver<CornerEvent>>>,
    ),
}

impl Corner {
    pub fn new(config: CornerConfig) -> Corner {
        let (tx, rx) = channel();
        Corner {
            config,
            channel: (Arc::new(Mutex::new(tx)), Arc::new(Mutex::new(rx))),
        }
    }

    pub fn wait(&self) -> Result<()> {
        let timeout = Duration::from_millis(cmp::max(self.config.timeout_ms.into(), 5));
        let mut last_event = None;
        let mut command_done_at = None;
        loop {
            let event_result = self
                .channel
                .1
                .lock()
                .expect("cannot get corner receiver")
                .recv_timeout(timeout);
            match event_result {
                Ok(event) => {
                    debug!("Received event: {:?}", event);
                    if command_done_at.map_or(true, |value| {
                        Instant::now()
                            .duration_since(value)
                            .ge(&Duration::from_millis(250))
                    }) {
                        last_event = Some(event);
                    } else {
                        debug!("Ignored the event due to too fast after unlock.");
                    }
                }
                Err(_error) => {
                    if let Some(event) = last_event {
                        if self.config.disable_when_fullscreen && self.is_fullscreen() {
                            debug!("In fullscreen mode");
                        } else {
                            if event == CornerEvent::Enter {
                                self.execute_command(&self.config.enter_command)?;
                            } else if event == CornerEvent::Leave {
                                self.execute_command(&self.config.exit_command)?;
                            }
                            command_done_at = Some(Instant::now());
                        }
                    }
                    last_event = None;
                }
            }
        }
    }

    pub fn on_enter_mouse(&self) -> Result<()> {
        self.channel
            .0
            .lock()
            .expect("Cannot get sender")
            .send(CornerEvent::Enter)?;
        Ok(())
    }

    pub fn on_leave_mouse(&self) -> Result<()> {
        self.channel
            .0
            .lock()
            .expect("Cannot get sender")
            .send(CornerEvent::Leave)?;
        Ok(())
    }

    pub fn is_match(&self, description: &str) -> bool {
        self.config
            .clone()
            .output
            .and_then(|value| value.description)
            .and_then(|value| Regex::new(value.as_str()).ok())
            .as_ref()
            .map(|regex| regex.is_match(description))
            .unwrap_or(true)
    }

    pub fn is_fullscreen(&self) -> bool {
        let desktop = env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .map(|s| s.to_lowercase());
        match desktop.as_deref() {
            Some("hyprland") => {
                let status = Command::new("hyprctl")
                    .args(["activewindow", "-j"])
                    .output()
                    .ok()
                    .and_then(|output| from_slice::<Value>(&output.stdout).ok())
                    .unwrap()
                    .get("fullscreen")
                    .and_then(|v| v.as_i64());
                return status == Some(2);
            },
            Some("sway") => {
                // TODO: add sway equivalent
                return false;
            },
            _ => false
        }
    }

    fn execute_command(&self, command: &[String]) -> Result<()> {
        if let Some(binary) = command.first() {
            let args = command
                .iter()
                .enumerate()
                .filter(|(index, _)| index > 0.borrow())
                .map(|(_, value)| value)
                .collect::<Vec<_>>();
            info!("executing command: {} {:?}", binary, args);
            let output = Command::new(binary).args(args).output()?;
            info!("output received: {:?}", output);
        }

        Ok(())
    }
}
