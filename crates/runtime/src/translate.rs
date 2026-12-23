use crate::keyring::SecretStore;
use async_trait::async_trait;
use hinomo_core::{
    domain::{PrivateMode, SubtitleCue, SubtitleTrack, TermDictionary, TranslationLocation},
    translation::{chunk_subtitles, classify_response, ResponseClassification, TranslationPolicy},
};
use serde_json::{json, Value};
use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};
use thiserror::Error;
use url::{Host, Url};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TranslateError {
    #[error("invalid Translation Profile endpoint")]
    InvalidEndpoint,
    #[error("translation transport failed")]
    Transport,
    #[error("translation request timed out")]
    Timeout,
    #[error("remote translation is not approved")]
    RemoteBlocked,
    #[error("translation credential unavailable")]
    Credential,
    #[error("translation response was truncated")]
    Truncated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationEndpoint {
    url: Url,
    model: String,
    credential_id: Option<String>,
}

impl TranslationEndpoint {
    pub fn new(
        url: &str,
        model: impl Into<String>,
        credential_id: Option<String>,
    ) -> Result<Self, TranslateError> {
        let url = Url::parse(url).map_err(|_| TranslateError::InvalidEndpoint)?;
        if !secure_endpoint(&url)
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.query().is_some()
        {
            return Err(TranslateError::InvalidEndpoint);
        }
        let model = model.into();
        if model.trim().is_empty() {
            return Err(TranslateError::InvalidEndpoint);
        }
        Ok(Self {
            url,
            model,
            credential_id,
        })
    }
    pub fn url(&self) -> &Url {
        &self.url
    }
    pub fn location(&self) -> TranslationLocation {
        if is_loopback(&self.url) {
            TranslationLocation::Local
        } else {
            TranslationLocation::Remote
        }
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(address)) if address == Ipv4Addr::LOCALHOST => true,
        Some(Host::Ipv6(address)) if address == Ipv6Addr::LOCALHOST => true,
        _ => false,
    }
}

fn secure_endpoint(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && is_loopback(url))
}

#[derive(Debug, Clone)]
pub struct SessionApproval {
    job_id: String,
    origin: String,
}

impl SessionApproval {
    pub fn explicitly_approve(job_id: &str, endpoint: &TranslationEndpoint) -> Self {
        Self {
            job_id: job_id.into(),
            origin: endpoint.url.origin().ascii_serialization(),
        }
    }
    fn permits(&self, job_id: &str, endpoint: &TranslationEndpoint) -> bool {
        self.job_id == job_id && self.origin == endpoint.url.origin().ascii_serialization()
    }
}

#[derive(Debug, Clone)]
pub struct TranslationPlan {
    pub track: SubtitleTrack,
    pub target_language: String,
    pub dictionary: TermDictionary,
    pub chunk_lines: NonZeroUsize,
    pub overlap: usize,
    pub remote: Option<TranslationEndpoint>,
    pub local: Option<TranslationEndpoint>,
    pub local_required_vram_mb: u64,
    pub approval: Option<SessionApproval>,
    pub local_only: bool,
}

impl TranslationPlan {
    pub fn policy(
        &self,
        job_id: &str,
        private_mode: PrivateMode,
    ) -> Result<TranslationPolicy, TranslateError> {
        if self
            .remote
            .as_ref()
            .is_some_and(|endpoint| endpoint.location() != TranslationLocation::Remote)
            || self.local.as_ref().is_some_and(|endpoint| {
                endpoint.location() != TranslationLocation::Local
                    || self.local_required_vram_mb == 0
            })
        {
            return Err(TranslateError::InvalidEndpoint);
        }
        let approved = self.remote.as_ref().is_some_and(|endpoint| {
            self.approval
                .as_ref()
                .is_some_and(|approval| approval.permits(job_id, endpoint))
        });
        Ok(TranslationPolicy {
            private_mode,
            session_remote_approved: approved,
            local_only: self.local_only,
            remote_available: self.remote.is_some(),
            local_available: self.local.is_some(),
        })
    }
    pub fn chunks(&self) -> Vec<OwnedChunk> {
        chunk_subtitles(&self.track, self.chunk_lines, self.overlap)
            .into_iter()
            .map(|chunk| OwnedChunk {
                start_index: chunk.start_index,
                before_context: chunk.before_context.to_vec(),
                lines: chunk.lines.to_vec(),
                after_context: chunk.after_context.to_vec(),
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct OwnedChunk {
    pub start_index: usize,
    pub before_context: Vec<SubtitleCue>,
    pub lines: Vec<SubtitleCue>,
    pub after_context: Vec<SubtitleCue>,
}

pub struct TranslationRequest<'a> {
    pub endpoint: &'a TranslationEndpoint,
    pub chunk: &'a OwnedChunk,
    pub target_language: &'a str,
    pub dictionary: &'a TermDictionary,
}

#[derive(Debug, Default)]
pub struct TranslationResponse {
    pub text: Option<String>,
    pub explicit_refusal: bool,
}

#[async_trait]
pub trait TranslationTransport: Send + Sync {
    async fn complete(
        &self,
        request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError>;
}

pub struct OpenAiTransport {
    client: reqwest::Client,
    secrets: Arc<dyn SecretStore>,
}

impl OpenAiTransport {
    pub fn new(secrets: Arc<dyn SecretStore>, timeout: Duration) -> Result<Self, TranslateError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(timeout)
            .resolve_to_addrs(
                "localhost",
                &[
                    SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                    SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
                ],
            )
            .build()
            .map_err(|_| TranslateError::Transport)?;
        Ok(Self { client, secrets })
    }
}

#[async_trait]
impl TranslationTransport for OpenAiTransport {
    async fn complete(
        &self,
        request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError> {
        if !secure_endpoint(&request.endpoint.url) {
            return Err(TranslateError::InvalidEndpoint);
        }
        let cue_text =
            |cues: &[SubtitleCue]| cues.iter().map(|cue| cue.text.clone()).collect::<Vec<_>>();
        let prompt = json!({"context_before":cue_text(&request.chunk.before_context), "lines":cue_text(&request.chunk.lines), "context_after":cue_text(&request.chunk.after_context)});
        let instruction = format!("Translate only the lines array into {}. Return exactly one translated line per input line, in the same order. Context is read-only.\n{}", request.target_language, request.dictionary.instruction());
        let mut http = self.client.post(request.endpoint.url.clone()).json(&json!({"model":request.endpoint.model,"messages":[{"role":"system","content":instruction},{"role":"user","content":prompt.to_string()}]}));
        if let Some(id) = &request.endpoint.credential_id {
            let key = self
                .secrets
                .get(id)
                .map_err(|_| TranslateError::Credential)?
                .ok_or(TranslateError::Credential)?;
            http = http.bearer_auth(key);
        }
        let response = http.send().await.map_err(|error| {
            if error.is_timeout() {
                TranslateError::Timeout
            } else {
                TranslateError::Transport
            }
        })?;
        if !response.status().is_success() {
            return Err(TranslateError::Transport);
        }
        let value: Value = response.json().await.map_err(|error| {
            if error.is_timeout() {
                TranslateError::Timeout
            } else {
                TranslateError::Transport
            }
        })?;
        normalize_response(&value)
    }
}

fn normalize_response(value: &Value) -> Result<TranslationResponse, TranslateError> {
    let choice = &value["choices"][0];
    if choice["finish_reason"] == "length" {
        return Err(TranslateError::Truncated);
    }
    let message = &choice["message"];
    let explicit_refusal = choice["finish_reason"] == "content_filter"
        || message["refusal"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty());
    let text = message["content"].as_str().map(str::to_owned).or_else(|| {
        message["content"].as_array().map(|parts| {
            parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
    });
    Ok(TranslationResponse {
        text,
        explicit_refusal,
    })
}

#[derive(Clone)]
pub struct TranslationService {
    transport: Arc<dyn TranslationTransport>,
    timeout: Duration,
}

impl TranslationService {
    pub fn new(transport: Arc<dyn TranslationTransport>, timeout: Duration) -> Self {
        Self { transport, timeout }
    }

    pub async fn translate_chunk(
        &self,
        job_id: &str,
        private_mode: PrivateMode,
        plan: &TranslationPlan,
        location: TranslationLocation,
        chunk: &OwnedChunk,
    ) -> Result<ResponseClassification, TranslateError> {
        let policy = plan.policy(job_id, private_mode)?;
        let endpoint = match location {
            TranslationLocation::Local => plan.local.as_ref(),
            TranslationLocation::Remote => {
                if policy.local_only || (private_mode.0 && !policy.session_remote_approved) {
                    return Err(TranslateError::RemoteBlocked);
                }
                plan.remote.as_ref()
            }
        }
        .ok_or(TranslateError::InvalidEndpoint)?;
        let request = TranslationRequest {
            endpoint,
            chunk,
            target_language: &plan.target_language,
            dictionary: &plan.dictionary,
        };
        let response = tokio::time::timeout(self.timeout, self.transport.complete(request))
            .await
            .map_err(|_| TranslateError::Timeout)??;
        Ok(classify_response(
            chunk.lines.len(),
            response.text.as_deref(),
            response.explicit_refusal,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyring::MemorySecretStore;

    #[tokio::test]
    async fn major_m6_transport_rejects_insecure_remote_before_credentials() {
        let transport = OpenAiTransport::new(
            Arc::new(MemorySecretStore::default()),
            Duration::from_secs(1),
        )
        .unwrap();
        let endpoint = TranslationEndpoint {
            url: Url::parse("http://translation.invalid/v1/chat/completions").unwrap(),
            model: "fixture-model".into(),
            credential_id: Some("unconfigured-fixture".into()),
        };
        let chunk = OwnedChunk {
            start_index: 0,
            before_context: Vec::new(),
            lines: Vec::new(),
            after_context: Vec::new(),
        };
        let result = transport
            .complete(TranslationRequest {
                endpoint: &endpoint,
                chunk: &chunk,
                target_language: "ko",
                dictionary: &TermDictionary::default(),
            })
            .await;
        assert!(matches!(result, Err(TranslateError::InvalidEndpoint)));
    }
}
