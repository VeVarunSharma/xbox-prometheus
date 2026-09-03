use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use input_core::NoopOutputSink;
use input_core::{MouseButton, OutputSink};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum OutputToken {
    Mouse(MouseButton),
    Key(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
enum WatchdogMessage {
    Down(OutputToken),
    Up(OutputToken),
    ReleaseAll,
    Heartbeat,
    Suspend,
    Resume,
    Shutdown,
}

#[derive(Debug, Error)]
pub enum WatchdogError {
    #[error("could not locate helper executable: {0}")]
    CurrentExecutable(io::Error),
    #[error("could not start watchdog: {0}")]
    Spawn(io::Error),
    #[error("watchdog stdin was unavailable")]
    MissingStdin,
    #[error("watchdog IPC failed: {0}")]
    Io(#[from] io::Error),
    #[error("watchdog message serialization failed: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error("watchdog output initialization failed: {0}")]
    Output(String),
}

pub struct WatchdogClient {
    child: Child,
    writer: BufWriter<ChildStdin>,
}

impl WatchdogClient {
    pub fn spawn() -> Result<Self, WatchdogError> {
        let executable = std::env::current_exe().map_err(WatchdogError::CurrentExecutable)?;
        let mut child = Command::new(executable)
            .arg("--watchdog")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(WatchdogError::Spawn)?;
        let stdin = child.stdin.take().ok_or(WatchdogError::MissingStdin)?;
        Ok(Self {
            child,
            writer: BufWriter::new(stdin),
        })
    }

    pub fn down(&mut self, token: OutputToken) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Down(token))
    }

    pub fn up(&mut self, token: OutputToken) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Up(token))
    }

    pub fn heartbeat(&mut self) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Heartbeat)
    }

    pub fn suspend(&mut self) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Suspend)
    }

    pub fn resume(&mut self) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Resume)
    }

    pub fn release_all(&mut self) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::ReleaseAll)
    }

    pub fn shutdown(mut self) -> Result<(), WatchdogError> {
        self.send(WatchdogMessage::Shutdown)?;
        drop(self.writer);
        self.child.wait().map_err(WatchdogError::Io)?;
        Ok(())
    }

    fn send(&mut self, message: WatchdogMessage) -> Result<(), WatchdogError> {
        serde_json::to_writer(&mut self.writer, &message)?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        Ok(())
    }
}

pub fn run_watchdog() -> Result<(), WatchdogError> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let stdin = io::stdin();
        for line in BufReader::new(stdin.lock()).lines() {
            match line {
                Ok(line) => match serde_json::from_str::<WatchdogMessage>(&line) {
                    Ok(message) => {
                        if sender.send(Some(message)).is_err() {
                            return;
                        }
                    }
                    Err(error) => eprintln!("watchdog rejected malformed message: {error}"),
                },
                Err(error) => {
                    eprintln!("watchdog stdin failed: {error}");
                    break;
                }
            }
        }
        let _ = sender.send(None);
    });

    let mut output = create_output()?;
    let mut ledger = BTreeSet::new();
    let mut last_heartbeat = Instant::now();
    let mut clean_shutdown = false;
    let mut suspended = false;

    loop {
        match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(Some(WatchdogMessage::Down(token))) => {
                ledger.insert(token);
            }
            Ok(Some(WatchdogMessage::Up(token))) => {
                ledger.remove(&token);
            }
            Ok(Some(WatchdogMessage::ReleaseAll)) => {
                for _ in 0..3 {
                    if release_tokens(output.as_mut(), &mut ledger) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                if !ledger.is_empty() {
                    eprintln!("watchdog could not release {} held output(s)", ledger.len());
                }
            }
            Ok(Some(WatchdogMessage::Heartbeat)) => {
                last_heartbeat = Instant::now();
            }
            Ok(Some(WatchdogMessage::Suspend)) => {
                release_tokens(output.as_mut(), &mut ledger);
                suspended = true;
            }
            Ok(Some(WatchdogMessage::Resume)) => {
                last_heartbeat = Instant::now();
                suspended = false;
            }
            Ok(Some(WatchdogMessage::Shutdown)) => {
                clean_shutdown = true;
                break;
            }
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !suspended && last_heartbeat.elapsed() >= HEARTBEAT_TIMEOUT {
                    eprintln!("watchdog heartbeat expired; releasing held outputs");
                    break;
                }
            }
        }
    }

    release_tokens(output.as_mut(), &mut ledger);
    if !clean_shutdown {
        eprintln!("watchdog completed emergency cleanup");
    }
    Ok(())
}

fn release_tokens(output: &mut dyn OutputSink, ledger: &mut BTreeSet<OutputToken>) -> bool {
    let tokens: Vec<OutputToken> = ledger.iter().cloned().collect();
    for token in tokens.into_iter().rev() {
        let result = match &token {
            OutputToken::Mouse(button) => output.set_mouse_button(*button, false),
            OutputToken::Key(key) => output.set_key(key, false),
        };
        match result {
            Ok(()) => {
                ledger.remove(&token);
            }
            Err(error) => {
                eprintln!("watchdog cleanup failed: {error}");
            }
        }
    }
    ledger.is_empty()
}

fn create_output() -> Result<Box<dyn OutputSink>, WatchdogError> {
    #[cfg(target_os = "macos")]
    {
        platform_macos::MacOutputSink::new()
            .map(|output| Box::new(output) as Box<dyn OutputSink>)
            .map_err(|error| WatchdogError::Output(error.to_string()))
    }
    #[cfg(target_os = "windows")]
    {
        platform_windows::WindowsOutputSink::new()
            .map(|output| Box::new(output) as Box<dyn OutputSink>)
            .map_err(|error| WatchdogError::Output(error.to_string()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(Box::new(NoopOutputSink::default()))
    }
}
