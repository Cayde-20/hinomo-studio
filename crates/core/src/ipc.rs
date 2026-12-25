use crate::domain::{ClipRange, PrivateMode, SourceMedia};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::PathBuf,
};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtocolVersion {
    #[serde(rename = "1")]
    V1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcHeader {
    pub protocol_version: ProtocolVersion,
    #[serde(deserialize_with = "nonempty_string")]
    pub job_id: String,
    #[serde(deserialize_with = "nonempty_string")]
    pub stage_id: String,
    #[serde(deserialize_with = "nonempty_string")]
    pub attempt_id: String,
    pub sequence: NonZeroU64,
}

fn nonempty_string<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if value.is_empty() {
        return Err(serde::de::Error::custom("expected a nonempty string"));
    }
    Ok(value)
}

fn nonempty_path<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    nonempty_string(deserializer).map(PathBuf::from)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunSpec {
    #[serde(deserialize_with = "nonempty_string")]
    pub engine_id: String,
    pub attempt: NonZeroU32,
    pub source_media: SourceMedia,
    #[serde(deserialize_with = "nonempty_path")]
    pub output_path: PathBuf,
    pub clip_range: Option<ClipRange>,
    pub private_mode: PrivateMode,
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcCommand {
    #[serde(flatten)]
    pub header: IpcHeader,
    #[serde(flatten)]
    pub body: CommandBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommandBody {
    Run { spec: RunSpec },
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EngineErrorCode {
    #[serde(rename = "OOM")]
    Oom,
    InvalidInput,
    ModelMissing,
    Unsupported,
    EngineCrash,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("progress completed must not exceed total")]
pub struct InvalidProgress;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ProgressFields")]
pub struct ProgressReport {
    completed: u64,
    total: NonZeroU64,
    message: Option<String>,
}

#[derive(Deserialize)]
struct ProgressFields {
    completed: u64,
    total: NonZeroU64,
    message: Option<String>,
}

impl TryFrom<ProgressFields> for ProgressReport {
    type Error = InvalidProgress;

    fn try_from(fields: ProgressFields) -> Result<Self, Self::Error> {
        Self::new(fields.completed, fields.total, fields.message)
    }
}

impl ProgressReport {
    pub fn new(
        completed: u64,
        total: NonZeroU64,
        message: Option<String>,
    ) -> Result<Self, InvalidProgress> {
        if completed > total.get() {
            return Err(InvalidProgress);
        }
        Ok(Self {
            completed,
            total,
            message,
        })
    }

    pub fn completed(&self) -> u64 {
        self.completed
    }

    pub fn total(&self) -> NonZeroU64 {
        self.total
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcEvent {
    #[serde(flatten)]
    pub header: IpcHeader,
    #[serde(flatten)]
    pub body: EventBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventBody {
    Ready,
    Progress {
        report: ProgressReport,
    },
    Heartbeat,
    Warning {
        message: String,
    },
    Result {
        #[serde(deserialize_with = "nonempty_path")]
        artifact_path: PathBuf,
    },
    Error {
        code: EngineErrorCode,
        message: String,
    },
    Cancelled,
}

#[derive(Debug)]
pub struct AttemptEventFilter {
    expected: IpcHeader,
    last_sequence: u64,
}

impl AttemptEventFilter {
    pub fn new(expected: IpcHeader) -> Self {
        Self {
            expected,
            last_sequence: 0,
        }
    }

    pub fn accept(&mut self, event: &IpcEvent) -> bool {
        let header = &event.header;
        if header.job_id != self.expected.job_id
            || header.stage_id != self.expected.stage_id
            || header.attempt_id != self.expected.attempt_id
            || header.sequence.get() <= self.last_sequence
        {
            return false;
        }
        self.last_sequence = header.sequence.get();
        true
    }
}

pub fn stage_completion_gate(
    result_received: bool,
    exited_successfully: bool,
    artifact_validated: bool,
) -> bool {
    result_received && exited_successfully && artifact_validated
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn header_json() -> Value {
        json!({"protocol_version":"1", "job_id":"job-1", "stage_id":"stage-1", "attempt_id":"attempt-1", "sequence":1})
    }

    #[test]
    fn command_and_event_use_flat_v1_envelopes() {
        let mut run = header_json();
        run["type"] = json!("run");
        run["spec"] = json!({"engine_id":"watermark-lama", "attempt":1, "source_media":"source.mp4", "output_path":"output.mkv", "clip_range":null, "private_mode":false, "params":{}});
        let parsed: IpcCommand = serde_json::from_value(run.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), run);
        let mut error = header_json();
        error["type"] = json!("error");
        error["code"] = json!("OOM");
        error["message"] = json!("out of memory");
        let parsed: IpcEvent = serde_json::from_value(error.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), error);
    }

    #[test]
    fn invalid_version_sequence_and_progress_are_rejected() {
        let mut ready = header_json();
        ready["type"] = json!("ready");
        ready["protocol_version"] = json!("2");
        assert!(serde_json::from_value::<IpcEvent>(ready.clone()).is_err());
        ready["protocol_version"] = json!("1");
        ready["sequence"] = json!(0);
        assert!(serde_json::from_value::<IpcEvent>(ready).is_err());
        assert!(
            serde_json::from_value::<ProgressReport>(json!({"completed":5,"total":4})).is_err()
        );
    }

    #[test]
    fn stale_attempt_and_duplicate_sequence_do_not_advance_filter() {
        let expected: IpcHeader = serde_json::from_value(header_json()).unwrap();
        let mut filter = AttemptEventFilter::new(expected.clone());
        let event = |header| IpcEvent {
            header,
            body: EventBody::Ready,
        };
        let mut stale = expected.clone();
        stale.attempt_id = "old".into();
        stale.sequence = NonZeroU64::new(999).unwrap();
        assert!(!filter.accept(&event(stale)));
        assert!(filter.accept(&event(expected.clone())));
        assert!(!filter.accept(&event(expected)));
    }

    #[test]
    fn completion_requires_all_three_gates() {
        assert!(stage_completion_gate(true, true, true));
        for (result, exit, validated) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(!stage_completion_gate(result, exit, validated));
        }
    }
}
