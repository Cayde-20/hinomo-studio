use crate::domain::{PrivateMode, SubtitleCue, SubtitleTrack, TermDictionary, TranslationLocation};
use std::num::NonZeroUsize;

#[derive(Debug, PartialEq, Eq)]
pub struct TranslationChunk<'a> {
    pub start_index: usize,
    pub before_context: &'a [SubtitleCue],
    pub lines: &'a [SubtitleCue],
    pub after_context: &'a [SubtitleCue],
}

pub fn chunk_subtitles(
    track: &SubtitleTrack,
    max_lines: NonZeroUsize,
    overlap: usize,
) -> Vec<TranslationChunk<'_>> {
    track
        .cues
        .chunks(max_lines.get())
        .enumerate()
        .map(|(index, lines)| {
            let start = index * max_lines.get();
            let end = start + lines.len();
            TranslationChunk {
                start_index: start,
                before_context: &track.cues[start.saturating_sub(overlap)..start],
                lines,
                after_context: &track.cues[end..end.saturating_add(overlap).min(track.cues.len())],
            }
        })
        .collect()
}

impl TermDictionary {
    pub fn instruction(&self) -> String {
        if self.entries.is_empty() {
            return String::new();
        }
        let entries = self
            .entries
            .iter()
            .map(|entry| {
                format!(
                    "{} => {}",
                    serde_json::Value::String(entry.source.clone()),
                    serde_json::Value::String(entry.target.clone())
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!("Use these fixed translations for matching terms (source => target):\n{entries}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseClassification {
    Valid(Vec<String>),
    ExplicitRefusal,
    EmptyResponse,
    MalformedLineCount,
    SuspiciousOutput,
}

pub fn classify_response(
    expected_lines: usize,
    response: Option<&str>,
    explicit_refusal: bool,
) -> ResponseClassification {
    if explicit_refusal {
        return ResponseClassification::ExplicitRefusal;
    }
    let Some(text) = response.map(str::trim).filter(|text| !text.is_empty()) else {
        return ResponseClassification::EmptyResponse;
    };
    let lower = text.to_lowercase();
    let refusal_prefixes = [
        "i can't assist",
        "i cannot assist",
        "i can't help",
        "i cannot help",
        "i'm sorry, but i can't",
        "i’m sorry, but i can’t",
        "죄송하지만 번역할 수",
        "번역을 거부",
        "申し訳ありませんが、翻訳できません",
    ];
    if refusal_prefixes
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return ResponseClassification::ExplicitRefusal;
    }
    if text.contains("```")
        || ["here is the translation:", "translation:", "번역 결과:"]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
    {
        return ResponseClassification::SuspiciousOutput;
    }
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    if lines.len() != expected_lines || lines.iter().any(|line| line.is_empty()) {
        return ResponseClassification::MalformedLineCount;
    }
    ResponseClassification::Valid(lines.into_iter().map(str::to_owned).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationDecision {
    Use(TranslationLocation),
    Accept,
    KeepOriginal { untranslated_count: usize },
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TranslationPolicy {
    pub private_mode: PrivateMode,
    pub session_remote_approved: bool,
    pub local_only: bool,
    pub remote_available: bool,
    pub local_available: bool,
}

impl TranslationPolicy {
    pub fn initial_route(self, line_count: usize) -> TranslationDecision {
        if self.remote_available
            && !self.local_only
            && (!self.private_mode.0 || self.session_remote_approved)
        {
            TranslationDecision::Use(TranslationLocation::Remote)
        } else if self.local_available {
            TranslationDecision::Use(TranslationLocation::Local)
        } else {
            TranslationDecision::KeepOriginal {
                untranslated_count: line_count,
            }
        }
    }

    pub fn after_failure(
        self,
        failed_location: TranslationLocation,
        line_count: usize,
    ) -> TranslationDecision {
        if failed_location == TranslationLocation::Remote && self.local_available {
            TranslationDecision::Use(TranslationLocation::Local)
        } else {
            TranslationDecision::KeepOriginal {
                untranslated_count: line_count,
            }
        }
    }

    pub fn after_response(
        self,
        location: TranslationLocation,
        response: &ResponseClassification,
        line_count: usize,
    ) -> TranslationDecision {
        if matches!(response, ResponseClassification::Valid(_)) {
            TranslationDecision::Accept
        } else {
            self.after_failure(location, line_count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ClipRange, TermEntry};

    #[test]
    fn overlapping_context_is_not_part_of_the_unique_translation_lines() {
        let track = SubtitleTrack {
            language: "ja".into(),
            cues: (0..5)
                .map(|index| SubtitleCue {
                    range: ClipRange::new(index * 1000, (index + 1) * 1000).unwrap(),
                    text: format!("line {index}"),
                })
                .collect(),
        };
        let chunks = chunk_subtitles(&track, NonZeroUsize::new(2).unwrap(), 1);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[1].start_index, 2);
        assert_eq!(chunks[1].before_context[0].text, "line 1");
        assert_eq!(chunks[1].after_context[0].text, "line 4");
        assert_eq!(chunks.iter().flat_map(|chunk| chunk.lines).count(), 5);
    }

    #[test]
    fn dictionary_preserves_terms_and_escapes_newlines() {
        let dictionary = TermDictionary {
            entries: vec![TermEntry {
                source: "星\n名".into(),
                target: "별 이름".into(),
            }],
        };
        assert!(dictionary
            .instruction()
            .contains(r#""星\n名" => "별 이름""#));
        assert!(TermDictionary::default().instruction().is_empty());
    }

    #[test]
    fn classifier_distinguishes_valid_refusal_empty_malformed_and_suspicious_outputs() {
        assert_eq!(
            classify_response(2, Some("one\ntwo"), false),
            ResponseClassification::Valid(vec!["one".into(), "two".into()])
        );
        assert_eq!(
            classify_response(1, Some("I cannot assist with that."), false),
            ResponseClassification::ExplicitRefusal
        );
        assert_eq!(
            classify_response(1, None, true),
            ResponseClassification::ExplicitRefusal
        );
        assert_eq!(
            classify_response(1, Some("  "), false),
            ResponseClassification::EmptyResponse
        );
        assert_eq!(
            classify_response(2, Some("one"), false),
            ResponseClassification::MalformedLineCount
        );
        assert_eq!(
            classify_response(1, Some("```one```"), false),
            ResponseClassification::SuspiciousOutput
        );
    }

    #[test]
    fn remote_failure_falls_back_locally_and_double_failure_keeps_original() {
        let policy = TranslationPolicy {
            remote_available: true,
            local_available: true,
            ..Default::default()
        };
        assert_eq!(
            policy.initial_route(3),
            TranslationDecision::Use(TranslationLocation::Remote)
        );
        assert_eq!(
            policy.after_failure(TranslationLocation::Remote, 3),
            TranslationDecision::Use(TranslationLocation::Local)
        );
        assert_eq!(
            policy.after_failure(TranslationLocation::Local, 3),
            TranslationDecision::KeepOriginal {
                untranslated_count: 3
            }
        );
    }

    #[test]
    fn private_mode_blocks_remote_unless_session_is_explicitly_approved() {
        let policy = TranslationPolicy {
            private_mode: PrivateMode(true),
            remote_available: true,
            local_available: true,
            ..Default::default()
        };
        assert_eq!(
            policy.initial_route(2),
            TranslationDecision::Use(TranslationLocation::Local)
        );
        assert_eq!(
            TranslationPolicy {
                local_available: false,
                ..policy
            }
            .initial_route(2),
            TranslationDecision::KeepOriginal {
                untranslated_count: 2
            }
        );
        let approved = TranslationPolicy {
            session_remote_approved: true,
            ..policy
        };
        assert_eq!(
            approved.initial_route(2),
            TranslationDecision::Use(TranslationLocation::Remote)
        );
        assert_eq!(
            TranslationPolicy {
                local_only: true,
                ..approved
            }
            .initial_route(2),
            TranslationDecision::Use(TranslationLocation::Local)
        );
        assert_eq!(
            approved.after_failure(TranslationLocation::Local, 2),
            TranslationDecision::KeepOriginal {
                untranslated_count: 2
            }
        );
    }
}
