use input_core::{AppConfig, ControllerButton};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_LINE_BYTES: usize = 1_048_576;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientEnvelope {
    pub protocol_version: u32,
    pub id: Uuid,
    pub seq: u64,
    pub timestamp_ms: u64,
    #[serde(flatten)]
    pub message: ClientMessage,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello(HelloPayload),
    ApplyConfig(Box<ApplyConfigPayload>),
    SetSuspended(SetSuspendedPayload),
    OverlayAck(OverlayAckPayload),
    Heartbeat(EmptyPayload),
    Shutdown(EmptyPayload),
    SimulateInput(SimulateInputPayload),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HelloPayload {
    pub app_version: String,
    pub supported_versions: Vec<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyConfigPayload {
    pub revision: Uuid,
    pub config: AppConfig,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetSuspendedPayload {
    pub suspended: bool,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OverlayAckPayload {
    pub session_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmptyPayload {}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SimulateInputPayload {
    pub right_x: f64,
    pub right_y: f64,
    pub left_x: f64,
    pub left_y: f64,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub buttons: Vec<ControllerButton>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperEnvelope {
    pub protocol_version: u32,
    pub id: Uuid,
    pub seq: u64,
    pub timestamp_ms: u64,
    #[serde(flatten)]
    pub message: HelperMessage,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum HelperMessage {
    HelloAck(HelloAckPayload),
    ConfigApplied(ConfigAppliedPayload),
    ConfigRejected(ConfigRejectedPayload),
    Device(DevicePayload),
    Runtime(RuntimePayload),
    Permission(PermissionPayload),
    Wheel(WheelPayload),
    Fault(FaultPayload),
    Metrics(MetricsPayload),
    Pong(EmptyResponsePayload),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloAckPayload {
    pub helper_version: &'static str,
    pub selected_version: u32,
    pub capabilities: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigAppliedPayload {
    pub revision: Uuid,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRejectedPayload {
    pub revision: Uuid,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct DevicePayload {
    pub state: DeviceState,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    Connected,
    Disconnected,
}

#[derive(Debug, Serialize)]
pub struct RuntimePayload {
    pub state: RuntimeState,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeState {
    Starting,
    Ready,
    Suspended,
    Degraded,
}

#[derive(Debug, Serialize)]
pub struct PermissionPayload {
    pub accessibility: PermissionValue,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionValue {
    Granted,
    Denied,
    NotRequired,
    Unknown,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WheelPayload {
    pub phase: WheelPhaseValue,
    pub session_id: Uuid,
    pub selected_index: Option<usize>,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WheelPhaseValue {
    Opening,
    Active,
    Selection,
    Closed,
}

#[derive(Debug, Serialize)]
pub struct FaultPayload {
    pub code: String,
    pub message: String,
    pub recoverable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsPayload {
    pub sample_window: usize,
    pub input_loop_hz: f64,
    pub processing_p95_ms: f64,
}

#[derive(Debug, Serialize)]
pub struct EmptyResponsePayload {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_input_deserializes_both_analog_triggers() {
        let envelope: ClientEnvelope = serde_json::from_value(serde_json::json!({
            "protocolVersion": PROTOCOL_VERSION,
            "id": "6deaf080-ff76-466d-8f77-cddbe59a3df7",
            "seq": 1,
            "timestampMs": 100,
            "type": "simulate_input",
            "payload": {
                "rightX": 0.25,
                "rightY": -0.5,
                "leftX": 0.0,
                "leftY": 0.0,
                "leftTrigger": 0.2,
                "rightTrigger": 0.75,
                "buttons": []
            }
        }))
        .unwrap();

        let ClientMessage::SimulateInput(payload) = envelope.message else {
            panic!("expected simulated input");
        };
        assert_eq!(payload.left_trigger, 0.2);
        assert_eq!(payload.right_trigger, 0.75);
    }
}
