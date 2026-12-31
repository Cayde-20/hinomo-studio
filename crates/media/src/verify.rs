use crate::{parse_ffprobe, ArtifactExpectation, MediaError, MediaInfo, MediaTools};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerificationStatus {
    Pass,
    Warn,
    Fail,
    Inconclusive,
}
use VerificationStatus::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationCheck {
    pub name: String,
    pub status: VerificationStatus,
    pub message: String,
    pub metrics: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeepVerifyReport {
    pub overall: VerificationStatus,
    pub path: String,
    pub media_info: Option<MediaInfo>,
    pub checks: Vec<VerificationCheck>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeepVerifyOptions {
    pub expectation: ArtifactExpectation,
    pub expected_video_streams: Option<usize>,
    pub expected_audio_streams: Option<usize>,
    pub min_video_frames: Option<u64>,
    pub full_decode: bool,
    pub check_av_sync: bool,
    pub max_av_drift_ms: u64,
    pub detect_black_screen: bool,
    pub fail_on_black_screen: bool,
    pub max_black_ratio: f64,
    pub subtitle_path: Option<PathBuf>,
}

impl Default for DeepVerifyOptions {
    fn default() -> Self {
        Self {
            expectation: ArtifactExpectation::default(),
            expected_video_streams: Some(1),
            expected_audio_streams: None,
            min_video_frames: None,
            full_decode: true,
            check_av_sync: true,
            max_av_drift_ms: 250,
            detect_black_screen: true,
            fail_on_black_screen: false,
            max_black_ratio: 0.90,
            subtitle_path: None,
        }
    }
}

impl DeepVerifyReport {
    fn record(
        &mut self,
        name: &str,
        status: VerificationStatus,
        message: impl Into<String>,
        metrics: Option<Value>,
    ) {
        self.overall = match (self.overall, status) {
            (Fail, _) | (_, Fail) => Fail,
            (Inconclusive, _) | (_, Inconclusive) => Inconclusive,
            (Warn, _) | (_, Warn) => Warn,
            _ => Pass,
        };
        self.checks.push(VerificationCheck {
            name: name.into(),
            status,
            message: message.into(),
            metrics,
        });
    }

    fn check(&mut self, name: &str, passed: bool, message: &str, metrics: Value) {
        self.record(
            name,
            if passed { Pass } else { Fail },
            message,
            Some(metrics),
        );
    }
}

#[derive(Deserialize)]
struct Stream {
    codec_type: String,
    start_time: Option<String>,
    duration: Option<String>,
    nb_read_frames: Option<String>,
}

impl Stream {
    fn timing(&self) -> Option<(f64, f64)> {
        let start = self.start_time.as_ref()?.parse::<f64>().ok()?;
        let duration = self.duration.as_ref()?.parse::<f64>().ok()?;
        (start.is_finite() && duration.is_finite() && duration > 0.0).then_some((start, duration))
    }
}

impl MediaTools {
    pub fn verify_artifact_deep(
        &self,
        path: &Path,
        options: &DeepVerifyOptions,
    ) -> DeepVerifyReport {
        let mut report = DeepVerifyReport {
            overall: Pass,
            path: path.to_string_lossy().into_owned(),
            media_info: None,
            checks: Vec::new(),
        };
        let Some((info, streams)) = self.deep_probe(path, options, &mut report) else {
            return report;
        };
        match options.expectation.validate(&info) {
            Ok(()) => report.record("expectation", Pass, "Artifact matches expectations", None),
            Err(error) => report.record("expectation", Fail, error.to_string(), None),
        }
        let videos: Vec<_> = streams.iter().filter(|s| s.codec_type == "video").collect();
        let audios: Vec<_> = streams.iter().filter(|s| s.codec_type == "audio").collect();
        for (name, actual, expected) in [
            (
                "video_streams",
                videos.len(),
                options.expected_video_streams,
            ),
            (
                "audio_streams",
                audios.len(),
                options.expected_audio_streams,
            ),
        ] {
            if let Some(expected) = expected {
                report.check(
                    name,
                    actual == expected,
                    &format!("Expected {expected}, found {actual}"),
                    json!({"expected": expected, "actual": actual}),
                );
            }
        }
        for (index, video) in videos.iter().enumerate() {
            if let Some(minimum) = options.min_video_frames {
                match video
                    .nb_read_frames
                    .as_ref()
                    .and_then(|value| value.parse::<u64>().ok())
                {
                    Some(frames) => report.check(
                        "video_frames",
                        frames >= minimum,
                        &format!("Video {index}: {frames} frames, minimum {minimum}"),
                        json!({"video": index, "frames": frames, "minimum": minimum}),
                    ),
                    None => report.record(
                        "video_frames",
                        Inconclusive,
                        format!("Video {index}: frame count unavailable"),
                        None,
                    ),
                }
            }
            if options.check_av_sync {
                for (audio_index, audio) in audios.iter().enumerate() {
                    check_sync(
                        &mut report,
                        video,
                        audio,
                        index,
                        audio_index,
                        options.max_av_drift_ms,
                    );
                }
            }
        }
        if options.full_decode {
            self.check_streams(
                path,
                "full_decode",
                &["-map", "0:v?", "-map", "0:a?"],
                "Video and audio decoded",
                &mut report,
            );
            if streams.iter().any(|s| s.codec_type == "subtitle") {
                self.check_streams(
                    path,
                    "subtitle_streams",
                    &["-map", "0:s", "-c:s", "copy"],
                    "Subtitle packets read",
                    &mut report,
                );
            }
        }
        if options.detect_black_screen {
            // Limited-range 8-bit luma below 16 + 0.10 * 219 matches the original black threshold.
            let filter = "format=yuv420p,blackframe=amount=0:threshold=38,metadata=mode=print:key=lavfi.blackframe.pblack:file=-";
            let result = self.decode(path, &["-map", "0:v:0", "-vf", filter]);
            if let Some(output) = tool_output(&mut report, "black_screen", result) {
                check_black(&mut report, &output, options);
            }
        }
        if let Some(path) = &options.subtitle_path {
            let tolerance = options
                .expectation
                .duration_bounds()
                .map_or(250, |(min, max)| (max - min) / 2);
            check_subtitles(
                &mut report,
                path,
                info.duration_seconds * 1000.0 + tolerance as f64,
            );
        }
        report.media_info = Some(info);
        report
    }

    fn deep_probe(
        &self,
        path: &Path,
        options: &DeepVerifyOptions,
        report: &mut DeepVerifyReport,
    ) -> Option<(MediaInfo, Vec<Stream>)> {
        match fs::metadata(path) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => {}
            Ok(_) => {
                report.record("probe", Fail, "Expected a nonempty file", None);
                return None;
            }
            Err(error) => {
                let status = if error.kind() == std::io::ErrorKind::NotFound {
                    Fail
                } else {
                    Inconclusive
                };
                report.record("probe", status, error.to_string(), None);
                return None;
            }
        }
        let mut command = self.probe_command(path);
        command.args.insert(0, "-show_error".into());
        if options.min_video_frames.is_some() {
            command.args.insert(0, "-count_frames".into());
        }
        let output = hinomo_core::background_command(&command.program)
            .args(&command.args)
            .output();
        let output = tool_output(report, "probe", output)?;
        let info = match parse_ffprobe(&output.stdout) {
            Ok(info) => info,
            Err(error) => {
                let status = if matches!(error, MediaError::Json(_)) {
                    Inconclusive
                } else {
                    Fail
                };
                report.record("probe", status, error.to_string(), None);
                return None;
            }
        };
        #[derive(Deserialize)]
        struct Streams {
            streams: Vec<Stream>,
        }
        match serde_json::from_slice::<Streams>(&output.stdout) {
            Ok(data) => {
                report.record("probe", Pass, "Media metadata read", None);
                Some((info, data.streams))
            }
            Err(error) => {
                report.record("probe", Inconclusive, error.to_string(), None);
                None
            }
        }
    }

    fn decode(&self, path: &Path, args: &[&str]) -> std::io::Result<Output> {
        hinomo_core::background_command(self.ffmpeg_path())
            .args([
                "-hide_banner",
                "-nostdin",
                "-nostats",
                "-v",
                "error",
                "-xerror",
                "-i",
            ])
            .arg(path)
            .args(args)
            .args(["-f", "null", "-"])
            .output()
    }

    fn check_streams(
        &self,
        path: &Path,
        name: &str,
        args: &[&str],
        success: &str,
        report: &mut DeepVerifyReport,
    ) {
        if let Some(output) = tool_output(report, name, self.decode(path, args)) {
            if output.stderr.is_empty() {
                report.record(name, Pass, success, None);
            } else {
                report.record(name, Fail, diagnostic(&output), None);
            }
        }
    }
}

fn diagnostic(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let tail = stderr.lines().rev().take(4).collect::<Vec<_>>();
    format!(
        "{}: {}",
        output.status,
        tail.into_iter().rev().collect::<Vec<_>>().join("\n")
    )
}

fn tool_output(
    report: &mut DeepVerifyReport,
    name: &str,
    result: std::io::Result<Output>,
) -> Option<Output> {
    let output = match result {
        Ok(output) => output,
        Err(error) => {
            report.record(name, Inconclusive, error.to_string(), None);
            return None;
        }
    };
    if output.status.success() {
        return Some(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let invalid_data = if name == "probe" {
        serde_json::from_slice::<Value>(&output.stdout)
            .is_ok_and(|data| data["error"]["code"] == -1094995529)
    } else {
        [
            "Invalid data found when processing input",
            "corrupt input packet",
            "Error while decoding",
            "Invalid NAL unit size",
        ]
        .iter()
        .any(|message| stderr.contains(message))
    };
    report.record(
        name,
        if invalid_data { Fail } else { Inconclusive },
        diagnostic(&output),
        None,
    );
    None
}

fn check_sync(
    report: &mut DeepVerifyReport,
    video: &Stream,
    audio: &Stream,
    video_index: usize,
    audio_index: usize,
    limit: u64,
) {
    let (Some((vs, vd)), Some((as_, ad))) = (video.timing(), audio.timing()) else {
        report.record(
            "av_sync",
            Inconclusive,
            "Stream start time or duration unavailable",
            None,
        );
        return;
    };
    let start_ms = (vs - as_).abs() * 1000.0;
    let duration_ms = (vd - ad).abs() * 1000.0;
    let end_ms = ((vs + vd) - (as_ + ad)).abs() * 1000.0;
    let drift = start_ms.max(duration_ms).max(end_ms);
    report.check(
        "av_sync",
        drift <= limit as f64,
        &format!("Video {video_index}, audio {audio_index}: {drift:.3} ms drift, limit {limit} ms"),
        json!({
            "video": video_index, "audio": audio_index, "start_drift_ms": start_ms,
            "duration_drift_ms": duration_ms, "end_drift_ms": end_ms, "max_av_drift_ms": limit
        }),
    );
}

fn check_black(report: &mut DeepVerifyReport, output: &Output, options: &DeepVerifyOptions) {
    let metadata = String::from_utf8_lossy(&output.stdout);
    let mut total_frames = 0_u64;
    let mut black_frames = 0_u64;
    for value in metadata
        .lines()
        .filter_map(|line| line.strip_prefix("lavfi.blackframe.pblack="))
    {
        let Ok(percent @ 0..=100) = value.parse::<u8>() else {
            report.record(
                "black_screen",
                Inconclusive,
                "Invalid black pixel percentage",
                None,
            );
            return;
        };
        total_frames += 1;
        black_frames += u64::from(percent >= 98);
    }
    if total_frames == 0 || !output.stderr.is_empty() {
        report.record(
            "black_screen",
            Inconclusive,
            "Black frame measurement unavailable",
            None,
        );
        return;
    }
    let ratio = black_frames as f64 / total_frames as f64;
    let status = if !(0.0..=1.0).contains(&options.max_black_ratio) {
        Inconclusive
    } else if ratio <= options.max_black_ratio {
        Pass
    } else if options.fail_on_black_screen {
        Fail
    } else {
        Warn
    };
    report.record(
        "black_screen",
        status,
        format!(
            "Black frames: {:.2}%, limit {:.2}%",
            ratio * 100.0,
            options.max_black_ratio * 100.0
        ),
        Some(json!({
            "black_frames": black_frames, "total_frames": total_frames,
            "black_ratio": ratio, "max_black_ratio": options.max_black_ratio
        })),
    );
}

fn timestamp_ms(value: &str) -> Option<u64> {
    let (clock, millis) = value.split_once(',')?;
    let (hours, rest) = clock.split_once(':')?;
    let (minutes, seconds) = rest.split_once(':')?;
    if hours.len() < 2
        || minutes.len() != 2
        || seconds.len() != 2
        || millis.len() != 3
        || ![hours, minutes, seconds, millis]
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let minutes = minutes.parse::<u64>().ok()?;
    let seconds = seconds.parse::<u64>().ok()?;
    if minutes >= 60 || seconds >= 60 {
        return None;
    }
    hours
        .parse::<u64>()
        .ok()?
        .checked_mul(3_600_000)?
        .checked_add(minutes * 60_000 + seconds * 1000 + millis.parse::<u64>().ok()?)
}

fn parse_cue(cue: &[&str]) -> Option<u64> {
    let mut lines = cue.iter();
    let number = lines.next()?.trim();
    if !number.bytes().all(|byte| byte.is_ascii_digit()) || number.parse::<u64>().ok()? == 0 {
        return None;
    }
    let (start, end) = lines.next()?.split_once("-->")?;
    let start = timestamp_ms(start.trim())?;
    let end = timestamp_ms(end.trim())?;
    (end > start && lines.any(|line| !line.trim().is_empty())).then_some(end)
}

fn check_subtitles(report: &mut DeepVerifyReport, path: &Path, limit_ms: f64) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            let status = match error.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData => Fail,
                _ => Inconclusive,
            };
            report.record("subtitle", status, error.to_string(), None);
            return;
        }
    };
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut count = 0;
    let mut last_end = 0;
    let lines: Vec<_> = text.lines().collect();
    for cue in lines
        .split(|line| line.trim().is_empty())
        .filter(|cue| !cue.is_empty())
    {
        count += 1;
        let Some(end) = parse_cue(cue) else {
            report.record("subtitle", Fail, format!("Invalid SRT cue {count}"), None);
            return;
        };
        last_end = last_end.max(end);
    }
    report.check(
        "subtitle",
        count > 0 && last_end as f64 <= limit_ms,
        &format!("{count} cues, latest end {last_end} ms, limit {limit_ms} ms"),
        json!({"cues": count, "latest_end_ms": last_end, "limit_ms": limit_ms}),
    );
}
