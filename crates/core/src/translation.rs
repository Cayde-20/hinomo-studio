use crate::domain::{
    ClipRange, PrivateMode, SubtitleCue, SubtitleTrack, TermDictionary, TranslationLocation,
};
use serde::Deserialize;
use std::num::NonZeroUsize;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SubtitleError {
    #[error("invalid SRT format: {0}")]
    InvalidSrtFormat(&'static str),
    #[error("invalid SRT timecode: {0}")]
    InvalidTimecode(String),
    #[error("subtitle cue range must have end_ms greater than start_ms")]
    InvalidCueRange,
    #[error("invalid STT subtitle JSON: {0}")]
    InvalidJson(String),
    #[error("subtitle cue count mismatch (original={original}, translated={translated})")]
    CueCountMismatch { original: usize, translated: usize },
    #[error("subtitle cue timing mismatch at index {index}")]
    CueTimingMismatch { index: usize },
}

#[derive(Deserialize)]
struct SttTrackJson {
    language: String,
    cues: Vec<SttCueJson>,
}

#[derive(Deserialize)]
struct SttCueJson {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

pub fn parse_stt_track_json(json_bytes: &[u8]) -> Result<SubtitleTrack, SubtitleError> {
    let raw: SttTrackJson = serde_json::from_slice(json_bytes)
        .map_err(|err| SubtitleError::InvalidJson(err.to_string()))?;
    let language = raw.language.trim();
    if language.is_empty() {
        return Err(SubtitleError::InvalidJson(
            "language must be non-empty".into(),
        ));
    }
    let mut cues = Vec::with_capacity(raw.cues.len());
    for cue in raw.cues {
        let range =
            ClipRange::new(cue.start_ms, cue.end_ms).map_err(|_| SubtitleError::InvalidCueRange)?;
        cues.push(SubtitleCue {
            range,
            text: cue.text,
        });
    }
    Ok(SubtitleTrack {
        language: language.to_owned(),
        cues,
    })
}

pub fn format_srt_timestamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

fn sanitize_srt_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_srt(track: &SubtitleTrack) -> String {
    let mut out = String::new();
    for (index, cue) in track.cues.iter().enumerate() {
        let text = sanitize_srt_text(&cue.text);
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            index + 1,
            format_srt_timestamp(cue.range.start_ms()),
            format_srt_timestamp(cue.range.end_ms()),
            text
        ));
    }
    out
}

fn parse_srt_timestamp(raw: &str) -> Result<u64, SubtitleError> {
    let invalid = || SubtitleError::InvalidTimecode(raw.to_owned());
    let (hms, ms_str) = raw.split_once(',').ok_or_else(invalid)?;
    if ms_str.len() != 3 || !ms_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let mut parts = hms.split(':');
    let (Some(h_str), Some(m_str), Some(s_str), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(invalid());
    };
    if h_str.len() < 2
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || m_str.len() != 2
        || !m_str.bytes().all(|b| b.is_ascii_digit())
        || s_str.len() != 2
        || !s_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let hours: u64 = h_str.parse().map_err(|_| invalid())?;
    let minutes: u64 = m_str.parse().map_err(|_| invalid())?;
    let seconds: u64 = s_str.parse().map_err(|_| invalid())?;
    let millis: u64 = ms_str.parse().map_err(|_| invalid())?;
    if minutes >= 60 || seconds >= 60 || millis >= 1000 {
        return Err(invalid());
    }
    hours
        .checked_mul(3_600_000)
        .and_then(|v| v.checked_add(minutes * 60_000))
        .and_then(|v| v.checked_add(seconds * 1000))
        .and_then(|v| v.checked_add(millis))
        .ok_or_else(invalid)
}

pub fn parse_srt(input: &str) -> Result<SubtitleTrack, SubtitleError> {
    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = stripped.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut lines = normalized.split('\n').peekable();

    while lines.peek().is_some() {
        while lines.peek().is_some_and(|line| line.trim().is_empty()) {
            lines.next();
        }
        if lines.peek().is_none() {
            break;
        }
        let mut block = Vec::new();
        for line in lines.by_ref() {
            if line.trim().is_empty() {
                break;
            }
            block.push(line);
        }
        if block.len() < 2 {
            return Err(SubtitleError::InvalidSrtFormat(
                "each cue block requires an index line and a timing line",
            ));
        }
        let index: u64 = block[0]
            .trim()
            .parse()
            .map_err(|_| SubtitleError::InvalidSrtFormat("cue index must be a positive integer"))?;
        if index == 0 {
            return Err(SubtitleError::InvalidSrtFormat("cue index must be 1-based"));
        }
        let (start_raw, end_raw) = block[1]
            .split_once("-->")
            .ok_or(SubtitleError::InvalidSrtFormat("missing '-->' separator"))?;
        let start_ms = parse_srt_timestamp(start_raw.trim())?;
        let end_ms = parse_srt_timestamp(end_raw.trim())?;
        let range = ClipRange::new(start_ms, end_ms).map_err(|_| SubtitleError::InvalidCueRange)?;
        let text = block[2..]
            .iter()
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        cues.push(SubtitleCue { range, text });
    }

    Ok(SubtitleTrack {
        language: String::new(),
        cues,
    })
}

pub fn build_dual_subtitle_track(
    original: &SubtitleTrack,
    translated: &SubtitleTrack,
) -> Result<SubtitleTrack, SubtitleError> {
    if original.cues.len() != translated.cues.len() {
        return Err(SubtitleError::CueCountMismatch {
            original: original.cues.len(),
            translated: translated.cues.len(),
        });
    }
    let mut cues = Vec::with_capacity(original.cues.len());
    for (index, (orig, trans)) in original.cues.iter().zip(&translated.cues).enumerate() {
        if orig.range != trans.range {
            return Err(SubtitleError::CueTimingMismatch { index });
        }
        let orig_text = sanitize_srt_text(&orig.text);
        let trans_text = sanitize_srt_text(&trans.text);
        let combined = match (trans_text.is_empty(), orig_text.is_empty()) {
            (true, true) => String::new(),
            (true, false) => orig_text,
            (false, true) => trans_text,
            (false, false) if trans_text == orig_text => trans_text,
            (false, false) => format!("{trans_text}\n{orig_text}"),
        };
        cues.push(SubtitleCue {
            range: orig.range,
            text: combined,
        });
    }
    let language = match (translated.language.is_empty(), original.language.is_empty()) {
        (true, true) => String::new(),
        (true, false) => original.language.clone(),
        (false, true) => translated.language.clone(),
        (false, false) if translated.language == original.language => translated.language.clone(),
        (false, false) => format!("{}+{}", translated.language, original.language),
    };
    Ok(SubtitleTrack { language, cues })
}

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

    #[test]
    fn srt_format_and_parse_roundtrip_with_boundaries_and_multiline_text() {
        let track = SubtitleTrack {
            language: "ko".into(),
            cues: vec![
                SubtitleCue {
                    range: ClipRange::new(0, 999).unwrap(),
                    text: "첫 줄\n둘째 줄".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(59_999, 60_000).unwrap(),
                    text: "경계값\n\n빈줄 제거".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(3_599_999, 3_600_000).unwrap(),
                    text: "   ".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(360_000_000, 360_001_005).unwrap(),
                    text: "100시간 초과".into(),
                },
            ],
        };
        let srt = format_srt(&track);
        assert!(srt.starts_with("1\n00:00:00,000 --> 00:00:00,999\n첫 줄\n둘째 줄\n\n"));
        assert!(srt.contains("2\n00:00:59,999 --> 00:01:00,000\n경계값\n빈줄 제거\n\n"));
        assert!(srt.contains("3\n00:59:59,999 --> 01:00:00,000\n\n\n"));
        assert!(srt.contains("4\n100:00:00,000 --> 100:00:01,005\n100시간 초과\n\n"));

        let parsed = parse_srt(&format!("\u{feff}{}", srt.replace('\n', "\r\n"))).unwrap();
        assert_eq!(parsed.cues.len(), 4);
        assert_eq!(parsed.cues[0].range, ClipRange::new(0, 999).unwrap());
        assert_eq!(parsed.cues[0].text, "첫 줄\n둘째 줄");
        assert_eq!(parsed.cues[1].text, "경계값\n빈줄 제거");
        assert_eq!(parsed.cues[2].text, "");
        assert_eq!(
            parsed.cues[3].range,
            ClipRange::new(360_000_000, 360_001_005).unwrap()
        );
        assert_eq!(parse_srt("").unwrap().cues.len(), 0);
    }

    #[test]
    fn srt_parser_rejects_invalid_timecodes_and_ranges() {
        for bad in [
            "0\n00:00:00,000 --> 00:00:01,000\nhi\n",
            "1\n00:00:01,000 --> 00:00:01,000\nhi\n",
            "1\n00:00:02,000 --> 00:00:01,000\nhi\n",
            "1\n00:60:00,000 --> 01:00:01,000\nhi\n",
            "1\n00:00:60,000 --> 00:01:01,000\nhi\n",
            "1\n00:00:00.000 --> 00:00:01.000\nhi\n",
            "1\n00:00:00,12 --> 00:00:01,000\nhi\n",
            "1\ninvalid line\nhi\n",
            "1\n",
        ] {
            assert!(parse_srt(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn dual_subtitle_combines_lines_and_deduplicates_identical_text() {
        let original = SubtitleTrack {
            language: "ja".into(),
            cues: vec![
                SubtitleCue {
                    range: ClipRange::new(0, 1000).unwrap(),
                    text: "こんにちは".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(1000, 2000).unwrap(),
                    text: "fallback line".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(2000, 3000).unwrap(),
                    text: "元文のみ".into(),
                },
            ],
        };
        let translated = SubtitleTrack {
            language: "ko".into(),
            cues: vec![
                SubtitleCue {
                    range: ClipRange::new(0, 1000).unwrap(),
                    text: "안녕하세요".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(1000, 2000).unwrap(),
                    text: "fallback line".into(),
                },
                SubtitleCue {
                    range: ClipRange::new(2000, 3000).unwrap(),
                    text: "   ".into(),
                },
            ],
        };
        let dual = build_dual_subtitle_track(&original, &translated).unwrap();
        assert_eq!(dual.language, "ko+ja");
        assert_eq!(dual.cues[0].text, "안녕하세요\nこんにちは");
        assert_eq!(dual.cues[1].text, "fallback line");
        assert_eq!(dual.cues[2].text, "元文のみ");

        let mismatched_len = SubtitleTrack {
            language: "ko".into(),
            cues: vec![translated.cues[0].clone()],
        };
        assert!(matches!(
            build_dual_subtitle_track(&original, &mismatched_len),
            Err(SubtitleError::CueCountMismatch { .. })
        ));
        let mut mismatched_time = translated.clone();
        mismatched_time.cues[1].range = ClipRange::new(1100, 2000).unwrap();
        assert!(matches!(
            build_dual_subtitle_track(&original, &mismatched_time),
            Err(SubtitleError::CueTimingMismatch { index: 1 })
        ));
    }

    #[test]
    fn stt_track_json_parser_validates_flat_engine_schema() {
        let valid =
            r#"{"language":"ja","cues":[{"start_ms":0,"end_ms":1200,"text":"テスト"}]}"#.as_bytes();
        let track = parse_stt_track_json(valid).unwrap();
        assert_eq!(track.language, "ja");
        assert_eq!(track.cues.len(), 1);
        assert_eq!(track.cues[0].range, ClipRange::new(0, 1200).unwrap());
        assert_eq!(track.cues[0].text, "テスト");

        let empty_cues = br#"{"language":"ja","cues":[]}"#;
        assert!(parse_stt_track_json(empty_cues).unwrap().cues.is_empty());

        for bad in [
            br#"{"language":"","cues":[]}"#.as_slice(),
            br#"{"language":"ja","cues":[{"start_ms":1000,"end_ms":1000,"text":"x"}]}"#.as_slice(),
            br#"{"language":"ja","cues":[{"start_ms":1000,"end_ms":500,"text":"x"}]}"#.as_slice(),
            br#"{"cues":[]}"#.as_slice(),
        ] {
            assert!(parse_stt_track_json(bad).is_err());
        }
    }
}
