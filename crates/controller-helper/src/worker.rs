use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use controller_backend::{
    ControllerEvent, ControllerSource, SdlControllerSource, SimulatedControllerSource,
};
use input_core::{
    AppConfig, ControllerSnapshot, ForegroundTarget, NoopOutputSink, OutputError, OutputSink,
    PermissionState, Platform, Runtime, RuntimeEffect, SuspensionReason, Vector2, WheelPhase,
};
use thiserror::Error;
use uuid::Uuid;

use crate::protocol::{
    ApplyConfigPayload, ClientEnvelope, ClientMessage, ConfigAppliedPayload, ConfigRejectedPayload,
    DevicePayload, DeviceState, EmptyResponsePayload, FaultPayload, HelloAckPayload,
    HelperEnvelope, HelperMessage, MAX_LINE_BYTES, MetricsPayload, PROTOCOL_VERSION,
    PermissionPayload, PermissionValue, RuntimePayload, RuntimeState, SimulateInputPayload,
    WheelPayload, WheelPhaseValue,
};
use crate::watchdog::{OutputToken, WatchdogClient, WatchdogError};

const WATCHDOG_HEARTBEAT_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug)]
pub struct WorkerOptions {
    pub simulate: bool,
    pub dry_run: bool,
}

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error("controller backend failed: {0}")]
    Controller(String),
    #[error("native output failed: {0}")]
    Output(#[from] OutputError),
    #[error("helper protocol IO failed: {0}")]
    Io(#[from] io::Error),
    #[error("helper protocol serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("watchdog failed: {0}")]
    Watchdog(#[from] WatchdogError),
}

enum Backend {
    Sdl(SdlControllerSource),
    Simulated(SimulatedControllerSource),
}

impl Backend {
    fn poll(&mut self, timestamp_ms: u64) -> Result<Vec<ControllerEvent>, WorkerError> {
        match self {
            Self::Sdl(source) => source
                .poll(timestamp_ms)
                .map_err(|error| WorkerError::Controller(error.to_string())),
            Self::Simulated(source) => source
                .poll(timestamp_ms)
                .map_err(|error| WorkerError::Controller(error.to_string())),
        }
    }

    fn simulate(&mut self, payload: SimulateInputPayload, timestamp_ms: u64) {
        let Self::Simulated(source) = self else {
            return;
        };
        source.set_snapshot(ControllerSnapshot {
            timestamp_ms,
            connected: true,
            device_id: Some("simulated-controller".to_owned()),
            right_stick: Vector2 {
                x: payload.right_x,
                y: payload.right_y,
            },
            left_stick: Vector2 {
                x: payload.left_x,
                y: payload.left_y,
            },
            left_trigger: payload.left_trigger,
            right_trigger: payload.right_trigger,
            buttons: payload.buttons.into_iter().collect(),
        });
    }

    fn set_preferred_id(&mut self, preferred_id: Option<String>) {
        if let Self::Sdl(source) = self {
            source.set_preferred_id(preferred_id);
        }
    }
}

enum ReaderEvent {
    Message(Box<ClientEnvelope>),
    Invalid(String),
    Closed,
}

struct Emitter {
    writer: Box<dyn Write>,
    sequence: u64,
}

impl Emitter {
    fn new() -> Self {
        Self {
            writer: Box::new(BufWriter::new(io::stdout())),
            sequence: 0,
        }
    }

    #[cfg(test)]
    fn sink() -> Self {
        Self {
            writer: Box::new(io::sink()),
            sequence: 0,
        }
    }

    fn send(&mut self, message: HelperMessage) -> Result<(), WorkerError> {
        let envelope = HelperEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: Uuid::new_v4(),
            seq: self.sequence,
            timestamp_ms: unix_timestamp_ms(),
            message,
        };
        self.sequence = self.sequence.saturating_add(1);
        serde_json::to_writer(&mut self.writer, &envelope)?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        Ok(())
    }
}

struct Worker {
    runtime: Runtime,
    backend: Backend,
    output: Box<dyn OutputSink>,
    watchdog: Option<WatchdogClient>,
    emitter: Emitter,
    captured_targets: HashMap<Uuid, ForegroundTarget>,
    handshake_complete: bool,
    config_applied: bool,
    last_client_sequence: Option<u64>,
    running: bool,
    started: Instant,
    last_watchdog_heartbeat: Instant,
    metrics_window_started: Instant,
    processing_samples_ms: Vec<f64>,
}

pub fn run_worker(options: WorkerOptions) -> Result<(), WorkerError> {
    let (sender, receiver) = mpsc::channel();
    spawn_stdin_reader(sender);

    let backend = if options.simulate {
        Backend::Simulated(SimulatedControllerSource::new())
    } else {
        Backend::Sdl(
            SdlControllerSource::new(None)
                .map_err(|error| WorkerError::Controller(error.to_string()))?,
        )
    };
    let output = create_output(options.dry_run)?;
    let watchdog = if options.dry_run {
        None
    } else {
        Some(WatchdogClient::spawn()?)
    };
    let mut worker = Worker {
        runtime: Runtime::new(AppConfig::default())
            .map_err(|error| WorkerError::Controller(error.to_string()))?,
        backend,
        output,
        watchdog,
        emitter: Emitter::new(),
        captured_targets: HashMap::new(),
        handshake_complete: false,
        config_applied: false,
        last_client_sequence: None,
        running: true,
        started: Instant::now(),
        last_watchdog_heartbeat: Instant::now(),
        metrics_window_started: Instant::now(),
        processing_samples_ms: Vec::with_capacity(1_024),
    };
    worker.emit_startup()?;

    let run_result = worker.run_loop(&receiver);
    let shutdown_result = worker.shutdown();
    match (run_result, shutdown_result) {
        (Err(run_error), Err(shutdown_error)) => {
            eprintln!("helper cleanup also failed: {shutdown_error}");
            Err(run_error)
        }
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}

impl Worker {
    fn run_loop(&mut self, receiver: &mpsc::Receiver<ReaderEvent>) -> Result<(), WorkerError> {
        while self.running {
            while let Ok(event) = receiver.try_recv() {
                self.handle_reader_event(event)?;
            }

            if self.handshake_complete {
                let processing_started = Instant::now();
                let timestamp_ms = self.started.elapsed().as_millis() as u64;
                for event in self.backend.poll(timestamp_ms)? {
                    self.handle_controller_event(event)?;
                }
                self.record_metrics(processing_started.elapsed())?;
            }

            if let Some(watchdog) = self.watchdog.as_mut()
                && self.last_watchdog_heartbeat.elapsed() >= WATCHDOG_HEARTBEAT_INTERVAL
            {
                watchdog.heartbeat()?;
                self.last_watchdog_heartbeat = Instant::now();
            }

            let interval = Duration::from_secs_f64(
                1.0 / f64::from(self.runtime.config().pointer.update_rate_hz),
            );
            thread::sleep(interval.min(Duration::from_millis(16)));
        }
        Ok(())
    }

    fn emit_startup(&mut self) -> Result<(), WorkerError> {
        self.emitter.send(HelperMessage::Runtime(RuntimePayload {
            state: RuntimeState::Starting,
            reason: None,
        }))?;
        self.emit_permission()
    }

    fn record_metrics(&mut self, processing_duration: Duration) -> Result<(), WorkerError> {
        self.processing_samples_ms
            .push(processing_duration.as_secs_f64() * 1_000.0);
        let elapsed = self.metrics_window_started.elapsed();
        if elapsed < Duration::from_secs(5) {
            return Ok(());
        }

        self.processing_samples_ms
            .sort_by(|left, right| left.total_cmp(right));
        let index = ((self.processing_samples_ms.len() - 1) as f64 * 0.95).round() as usize;
        let processing_p95_ms = self.processing_samples_ms[index];
        let sample_window = self.processing_samples_ms.len();
        let input_loop_hz = sample_window as f64 / elapsed.as_secs_f64();
        self.emitter.send(HelperMessage::Metrics(MetricsPayload {
            sample_window,
            input_loop_hz,
            processing_p95_ms,
        }))?;
        self.processing_samples_ms.clear();
        self.metrics_window_started = Instant::now();
        Ok(())
    }

    fn emit_permission(&mut self) -> Result<(), WorkerError> {
        let accessibility = match self.output.request_permission() {
            PermissionState::Granted => PermissionValue::Granted,
            PermissionState::Denied => PermissionValue::Denied,
            PermissionState::NotRequired => PermissionValue::NotRequired,
            PermissionState::Unknown => PermissionValue::Unknown,
        };
        self.emitter
            .send(HelperMessage::Permission(PermissionPayload {
                accessibility,
            }))
    }

    fn handle_reader_event(&mut self, event: ReaderEvent) -> Result<(), WorkerError> {
        match event {
            ReaderEvent::Message(envelope) => self.handle_client_message(*envelope),
            ReaderEvent::Invalid(message) => {
                self.emit_fault("malformed_protocol_message", &message, true)
            }
            ReaderEvent::Closed => {
                self.running = false;
                Ok(())
            }
        }
    }

    fn handle_client_message(&mut self, envelope: ClientEnvelope) -> Result<(), WorkerError> {
        if envelope.protocol_version != PROTOCOL_VERSION {
            self.emit_fault(
                "incompatible_protocol",
                "Electron and helper protocol versions do not match",
                false,
            )?;
            self.running = false;
            return Ok(());
        }

        if self
            .last_client_sequence
            .is_some_and(|last| envelope.seq <= last)
        {
            return self.emit_fault(
                "out_of_order_message",
                "Client message sequence did not increase",
                true,
            );
        }
        self.last_client_sequence = Some(envelope.seq);
        let _request_metadata = (envelope.id, envelope.timestamp_ms);

        if !self.handshake_complete && !matches!(envelope.message, ClientMessage::Hello(_)) {
            return self.emit_fault(
                "handshake_required",
                "The protocol handshake must be the first command",
                true,
            );
        }

        match envelope.message {
            ClientMessage::Hello(payload) => {
                if !payload.supported_versions.contains(&PROTOCOL_VERSION) {
                    self.emit_fault(
                        "no_compatible_protocol",
                        "No mutually supported protocol version exists",
                        false,
                    )?;
                    self.running = false;
                    return Ok(());
                }
                let _app_version = payload.app_version;
                self.handshake_complete = true;
                self.emitter.send(HelperMessage::HelloAck(HelloAckPayload {
                    helper_version: env!("CARGO_PKG_VERSION"),
                    selected_version: PROTOCOL_VERSION,
                    capabilities: vec![
                        "pointer",
                        "scroll",
                        "shortcuts",
                        "radial_wheel",
                        "unicode_text",
                        "watchdog",
                    ],
                }))
            }
            ClientMessage::ApplyConfig(payload) => self.apply_config(*payload),
            ClientMessage::SetSuspended(payload) => {
                let reason = match payload.reason.as_str() {
                    "sleep" | "sleep_resume" => SuspensionReason::Sleep,
                    _ => SuspensionReason::User,
                };
                let effects = self.runtime.set_suspended(payload.suspended, reason);
                self.apply_effects(effects)?;
                if payload.reason == "sleep" && payload.suspended {
                    if let Some(watchdog) = self.watchdog.as_mut() {
                        watchdog.suspend()?;
                    }
                } else if payload.reason == "sleep_resume" || !payload.suspended {
                    if let Some(watchdog) = self.watchdog.as_mut() {
                        watchdog.resume()?;
                    }
                }
                Ok(())
            }
            ClientMessage::OverlayAck(payload) => {
                let effects = self.runtime.acknowledge_overlay(payload.session_id);
                self.apply_effects(effects)
            }
            ClientMessage::Heartbeat(_) => self
                .emitter
                .send(HelperMessage::Pong(EmptyResponsePayload {})),
            ClientMessage::Shutdown(_) => {
                self.running = false;
                Ok(())
            }
            ClientMessage::SimulateInput(payload) => {
                self.backend
                    .simulate(payload, self.started.elapsed().as_millis() as u64);
                Ok(())
            }
        }
    }

    fn apply_config(&mut self, payload: ApplyConfigPayload) -> Result<(), WorkerError> {
        let preferred_id = payload.config.active_controller_id.clone();
        match self.runtime.replace_config(payload.config) {
            Ok(effects) => {
                self.backend.set_preferred_id(preferred_id);
                self.apply_effects(effects)?;
                self.config_applied = true;
                self.emitter
                    .send(HelperMessage::ConfigApplied(ConfigAppliedPayload {
                        revision: payload.revision,
                    }))?;
                self.emitter.send(HelperMessage::Runtime(RuntimePayload {
                    state: if self.runtime.config().suspended {
                        RuntimeState::Suspended
                    } else {
                        RuntimeState::Ready
                    },
                    reason: None,
                }))
            }
            Err(error) => self
                .emitter
                .send(HelperMessage::ConfigRejected(ConfigRejectedPayload {
                    revision: payload.revision,
                    message: error.to_string(),
                })),
        }
    }

    fn handle_controller_event(&mut self, event: ControllerEvent) -> Result<(), WorkerError> {
        match event {
            ControllerEvent::Connected(device) => {
                self.emitter.send(HelperMessage::Device(DevicePayload {
                    state: DeviceState::Connected,
                    id: device.id,
                    name: device.name,
                }))
            }
            ControllerEvent::Disconnected(device) => {
                self.emitter.send(HelperMessage::Device(DevicePayload {
                    state: DeviceState::Disconnected,
                    id: device.id,
                    name: device.name,
                }))
            }
            ControllerEvent::Snapshot(snapshot) => {
                if !self.config_applied {
                    return Ok(());
                }
                let effects = self.runtime.update(&snapshot);
                if let Err(error) = self.apply_effects(effects) {
                    self.emit_fault("output_failed", &error.to_string(), true)?;
                    self.emitter.send(HelperMessage::Runtime(RuntimePayload {
                        state: RuntimeState::Degraded,
                        reason: Some("output_failed".to_owned()),
                    }))?;
                    let effects = self
                        .runtime
                        .set_suspended(true, SuspensionReason::PermissionLost);
                    if let Err(cleanup_error) = self.apply_effects(effects) {
                        self.emit_fault(
                            "suspension_cleanup_failed",
                            &cleanup_error.to_string(),
                            true,
                        )?;
                    }
                }
                Ok(())
            }
        }
    }

    fn apply_effects(&mut self, effects: Vec<RuntimeEffect>) -> Result<(), WorkerError> {
        let mut pending = VecDeque::from(effects);
        let mut deferred_error = None;
        while let Some(effect) = pending.pop_front() {
            match effect {
                RuntimeEffect::PointerMoved { delta } => self.output.move_pointer(delta)?,
                RuntimeEffect::Scrolled { delta } => self.output.scroll(delta)?,
                RuntimeEffect::MouseButton { button, pressed } => {
                    let token = OutputToken::Mouse(button);
                    if pressed && let Some(watchdog) = self.watchdog.as_mut() {
                        watchdog.down(token.clone())?;
                    }
                    match self.output.set_mouse_button(button, pressed) {
                        Ok(()) => {
                            if !pressed && let Some(watchdog) = self.watchdog.as_mut() {
                                watchdog.up(token)?;
                            }
                        }
                        Err(error) => {
                            if pressed && let Some(watchdog) = self.watchdog.as_mut() {
                                let _ = watchdog.up(token);
                            }
                            return Err(error.into());
                        }
                    }
                }
                RuntimeEffect::Key { key, pressed } => {
                    let token = OutputToken::Key(key.clone());
                    if pressed && let Some(watchdog) = self.watchdog.as_mut() {
                        watchdog.down(token.clone())?;
                    }
                    match self.output.set_key(&key, pressed) {
                        Ok(()) => {
                            if !pressed && let Some(watchdog) = self.watchdog.as_mut() {
                                watchdog.up(token)?;
                            }
                        }
                        Err(error) => {
                            if pressed && let Some(watchdog) = self.watchdog.as_mut() {
                                let _ = watchdog.up(token);
                            }
                            return Err(error.into());
                        }
                    }
                }
                RuntimeEffect::ReleaseAll { .. } => {
                    if let Err(error) = self.output.release_all()
                        && deferred_error.is_none()
                    {
                        deferred_error = Some(WorkerError::Output(error));
                    }
                    if let Some(watchdog) = self.watchdog.as_mut() {
                        if let Err(error) = watchdog.release_all()
                            && deferred_error.is_none()
                        {
                            deferred_error = Some(WorkerError::Watchdog(error));
                        }
                    }
                }
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    selected_index,
                    reason,
                } => match self.capture_wheel_target() {
                    Ok(target) => {
                        self.captured_targets.insert(session_id, target);
                        self.emit_wheel(WheelPhase::Opening, session_id, selected_index, reason)?;
                    }
                    Err(message) => {
                        self.emit_fault("wheel_target_rejected", &message, true)?;
                        pending.extend(
                            self.runtime
                                .cancel_active_wheel("foreground_target_rejected"),
                        );
                    }
                },
                RuntimeEffect::Wheel {
                    phase,
                    session_id,
                    selected_index,
                    reason,
                } => {
                    if phase == WheelPhase::Closed {
                        self.captured_targets.remove(&session_id);
                    }
                    self.emit_wheel(phase, session_id, selected_index, reason)?;
                }
                RuntimeEffect::CommitWheel {
                    session_id, text, ..
                } => {
                    let commit_result = self.commit_wheel(session_id, &text);
                    if let Err(error) = commit_result
                        && deferred_error.is_none()
                    {
                        deferred_error = Some(error);
                    }
                }
                RuntimeEffect::Suspended { reason } => {
                    self.emitter.send(HelperMessage::Runtime(RuntimePayload {
                        state: RuntimeState::Suspended,
                        reason: Some(format!("{reason:?}").to_ascii_lowercase()),
                    }))?;
                }
                RuntimeEffect::Resumed => {
                    self.emitter.send(HelperMessage::Runtime(RuntimePayload {
                        state: RuntimeState::Ready,
                        reason: None,
                    }))?;
                }
            }
        }
        deferred_error.map_or(Ok(()), Err)
    }

    fn commit_wheel(&mut self, session_id: Uuid, text: &str) -> Result<(), WorkerError> {
        let captured = self
            .captured_targets
            .get(&session_id)
            .cloned()
            .ok_or(OutputError::ForegroundUnavailable)?;
        let current = self.output.foreground_target()?;
        if current != captured || !self.target_is_allowed(&current) {
            self.emit_fault(
                "foreground_changed",
                "The foreground target changed while the wheel was open",
                true,
            )
        } else {
            self.output.insert_text(text)?;
            Ok(())
        }
    }

    fn capture_wheel_target(&self) -> Result<ForegroundTarget, String> {
        let target = self
            .output
            .foreground_target()
            .map_err(|error| error.to_string())?;
        if self.target_is_allowed(&target) {
            Ok(target)
        } else {
            Err(format!(
                "{} is not enabled as a terminal target",
                target.application_id
            ))
        }
    }

    fn target_is_allowed(&self, target: &ForegroundTarget) -> bool {
        let platform = if cfg!(target_os = "windows") {
            Platform::Win32
        } else {
            Platform::Darwin
        };
        self.runtime
            .config()
            .terminal_targets
            .iter()
            .any(|allowed| {
                allowed.enabled
                    && allowed.platform == platform
                    && if platform == Platform::Win32 {
                        allowed.id.eq_ignore_ascii_case(&target.application_id)
                    } else {
                        allowed.id == target.application_id
                    }
            })
    }

    fn emit_wheel(
        &mut self,
        phase: WheelPhase,
        session_id: Uuid,
        selected_index: Option<usize>,
        reason: Option<String>,
    ) -> Result<(), WorkerError> {
        let phase = match phase {
            WheelPhase::Opening => WheelPhaseValue::Opening,
            WheelPhase::Active => WheelPhaseValue::Active,
            WheelPhase::Selection => WheelPhaseValue::Selection,
            WheelPhase::Closed => WheelPhaseValue::Closed,
        };
        self.emitter.send(HelperMessage::Wheel(WheelPayload {
            phase,
            session_id,
            selected_index,
            reason,
        }))
    }

    fn emit_fault(
        &mut self,
        code: &str,
        message: &str,
        recoverable: bool,
    ) -> Result<(), WorkerError> {
        self.emitter.send(HelperMessage::Fault(FaultPayload {
            code: code.to_owned(),
            message: message.to_owned(),
            recoverable,
        }))
    }

    fn shutdown(&mut self) -> Result<(), WorkerError> {
        let effects = self.runtime.set_suspended(true, SuspensionReason::Shutdown);
        let cleanup_result = self.apply_effects(effects);
        let watchdog_result = if let Some(watchdog) = self.watchdog.take() {
            watchdog.shutdown().map_err(WorkerError::Watchdog)
        } else {
            Ok(())
        };
        match (cleanup_result, watchdog_result) {
            (Err(cleanup_error), Err(watchdog_error)) => {
                eprintln!("watchdog shutdown also failed: {watchdog_error}");
                Err(cleanup_error)
            }
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(())) => Ok(()),
        }
    }
}

fn spawn_stdin_reader(sender: mpsc::Sender<ReaderEvent>) {
    thread::spawn(move || {
        let stdin = io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    let _ = sender.send(ReaderEvent::Closed);
                    return;
                }
                Ok(_) if line.len() > MAX_LINE_BYTES => {
                    if sender
                        .send(ReaderEvent::Invalid(
                            "Protocol line exceeded 1 MiB".to_owned(),
                        ))
                        .is_err()
                    {
                        return;
                    }
                }
                Ok(_) => match serde_json::from_str::<ClientEnvelope>(line.trim_end()) {
                    Ok(message) => {
                        if sender
                            .send(ReaderEvent::Message(Box::new(message)))
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(error) => {
                        if sender
                            .send(ReaderEvent::Invalid(error.to_string()))
                            .is_err()
                        {
                            return;
                        }
                    }
                },
                Err(error) => {
                    let _ = sender.send(ReaderEvent::Invalid(error.to_string()));
                    let _ = sender.send(ReaderEvent::Closed);
                    return;
                }
            }
        }
    });
}

fn create_output(dry_run: bool) -> Result<Box<dyn OutputSink>, WorkerError> {
    if dry_run {
        return Ok(Box::new(NoopOutputSink::default()));
    }
    #[cfg(target_os = "macos")]
    {
        platform_macos::MacOutputSink::new()
            .map(|output| Box::new(output) as Box<dyn OutputSink>)
            .map_err(WorkerError::Output)
    }
    #[cfg(target_os = "windows")]
    {
        platform_windows::WindowsOutputSink::new()
            .map(|output| Box::new(output) as Box<dyn OutputSink>)
            .map_err(WorkerError::Output)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(Box::new(NoopOutputSink::default()))
    }
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use input_core::{MouseButton, PermissionState};

    #[derive(Default)]
    struct FailingTextOutput {
        inner: NoopOutputSink,
    }

    impl OutputSink for FailingTextOutput {
        fn permission_state(&self) -> PermissionState {
            self.inner.permission_state()
        }

        fn request_permission(&self) -> PermissionState {
            self.inner.request_permission()
        }

        fn foreground_target(&self) -> Result<ForegroundTarget, OutputError> {
            self.inner.foreground_target()
        }

        fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError> {
            self.inner.move_pointer(delta)
        }

        fn scroll(&mut self, delta: Vector2) -> Result<(), OutputError> {
            self.inner.scroll(delta)
        }

        fn set_mouse_button(
            &mut self,
            button: MouseButton,
            pressed: bool,
        ) -> Result<(), OutputError> {
            self.inner.set_mouse_button(button, pressed)
        }

        fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError> {
            self.inner.set_key(key, pressed)
        }

        fn insert_text(&mut self, _text: &str) -> Result<(), OutputError> {
            Err(OutputError::Native("injected test failure".to_owned()))
        }

        fn release_all(&mut self) -> Result<(), OutputError> {
            self.inner.release_all()
        }
    }

    struct RecordingTextOutput {
        inner: NoopOutputSink,
        inserted_text: Arc<Mutex<Vec<String>>>,
    }

    impl OutputSink for RecordingTextOutput {
        fn permission_state(&self) -> PermissionState {
            self.inner.permission_state()
        }

        fn request_permission(&self) -> PermissionState {
            self.inner.request_permission()
        }

        fn foreground_target(&self) -> Result<ForegroundTarget, OutputError> {
            self.inner.foreground_target()
        }

        fn move_pointer(&mut self, delta: Vector2) -> Result<(), OutputError> {
            self.inner.move_pointer(delta)
        }

        fn scroll(&mut self, delta: Vector2) -> Result<(), OutputError> {
            self.inner.scroll(delta)
        }

        fn set_mouse_button(
            &mut self,
            button: MouseButton,
            pressed: bool,
        ) -> Result<(), OutputError> {
            self.inner.set_mouse_button(button, pressed)
        }

        fn set_key(&mut self, key: &str, pressed: bool) -> Result<(), OutputError> {
            self.inner.set_key(key, pressed)
        }

        fn insert_text(&mut self, text: &str) -> Result<(), OutputError> {
            self.inserted_text.lock().unwrap().push(text.to_owned());
            Ok(())
        }

        fn release_all(&mut self) -> Result<(), OutputError> {
            self.inner.release_all()
        }
    }

    #[test]
    fn wheel_closes_even_when_text_insertion_fails() {
        let mut worker = Worker {
            runtime: Runtime::new(AppConfig::default()).unwrap(),
            backend: Backend::Simulated(SimulatedControllerSource::new()),
            output: Box::new(FailingTextOutput::default()),
            watchdog: None,
            emitter: Emitter::sink(),
            captured_targets: HashMap::new(),
            handshake_complete: true,
            config_applied: true,
            last_client_sequence: None,
            running: true,
            started: Instant::now(),
            last_watchdog_heartbeat: Instant::now(),
            metrics_window_started: Instant::now(),
            processing_samples_ms: Vec::new(),
        };
        let session_id = Uuid::new_v4();
        worker
            .captured_targets
            .insert(session_id, worker.output.foreground_target().unwrap());

        let result = worker.apply_effects(vec![
            RuntimeEffect::CommitWheel {
                session_id,
                selected_index: 0,
                text: "test".to_owned(),
            },
            RuntimeEffect::Wheel {
                phase: WheelPhase::Closed,
                session_id,
                selected_index: Some(0),
                reason: Some("released".to_owned()),
            },
        ]);

        assert!(result.is_err());
        assert!(!worker.captured_targets.contains_key(&session_id));
    }

    #[test]
    fn simulated_input_maps_the_right_trigger_into_the_controller_snapshot() {
        let mut backend = Backend::Simulated(SimulatedControllerSource::new());
        backend.simulate(
            SimulateInputPayload {
                right_x: 0.25,
                right_y: -0.5,
                left_x: 0.0,
                left_y: 0.0,
                left_trigger: 0.2,
                right_trigger: 0.75,
                buttons: Vec::new(),
            },
            100,
        );

        let events = backend.poll(100).unwrap();
        let snapshot = events.into_iter().find_map(|event| match event {
            ControllerEvent::Snapshot(snapshot) => Some(snapshot),
            _ => None,
        });

        assert_eq!(snapshot.unwrap().right_trigger, 0.75);
    }

    #[test]
    fn wheel_flow_inserts_selected_text_exactly_once_without_enter() {
        let inserted_text = Arc::new(Mutex::new(Vec::new()));
        let config = AppConfig {
            active_profile_id: "copilot-cli".to_owned(),
            ..AppConfig::default()
        };
        let mut worker = Worker {
            runtime: Runtime::new(config).unwrap(),
            backend: Backend::Simulated(SimulatedControllerSource::new()),
            output: Box::new(RecordingTextOutput {
                inner: NoopOutputSink::default(),
                inserted_text: Arc::clone(&inserted_text),
            }),
            watchdog: None,
            emitter: Emitter::sink(),
            captured_targets: HashMap::new(),
            handshake_complete: true,
            config_applied: true,
            last_client_sequence: None,
            running: true,
            started: Instant::now(),
            last_watchdog_heartbeat: Instant::now(),
            metrics_window_started: Instant::now(),
            processing_samples_ms: Vec::new(),
        };
        let mut input = ControllerSnapshot {
            timestamp_ms: 0,
            connected: true,
            device_id: Some("test-controller".to_owned()),
            right_stick: Vector2::default(),
            left_stick: Vector2::default(),
            left_trigger: 0.0,
            right_trigger: 0.0,
            buttons: Default::default(),
        };
        let effects = worker.runtime.update(&input);
        worker.apply_effects(effects).unwrap();

        input.timestamp_ms = 10;
        input.left_trigger = 0.8;
        let effects = worker.runtime.update(&input);
        let session_id = effects
            .iter()
            .find_map(|effect| match effect {
                RuntimeEffect::Wheel {
                    phase: WheelPhase::Opening,
                    session_id,
                    ..
                } => Some(*session_id),
                _ => None,
            })
            .unwrap();
        worker.apply_effects(effects).unwrap();

        let effects = worker.runtime.acknowledge_overlay(session_id);
        worker.apply_effects(effects).unwrap();

        input.timestamp_ms = 20;
        input.right_stick.y = -1.0;
        let effects = worker.runtime.update(&input);
        worker.apply_effects(effects).unwrap();

        input.timestamp_ms = 30;
        input.left_trigger = 0.0;
        let effects = worker.runtime.update(&input);
        worker.apply_effects(effects).unwrap();

        input.timestamp_ms = 40;
        let effects = worker.runtime.update(&input);
        worker.apply_effects(effects).unwrap();

        assert_eq!(
            *inserted_text.lock().unwrap(),
            vec!["Explain this error and propose the smallest safe fix: ".to_owned()]
        );
    }
}
