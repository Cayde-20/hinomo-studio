use hinomo_core::domain::{ClipRange, PreviewSample, SourceMedia};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use thiserror::Error;

pub mod verify;
pub use verify::{DeepVerifyOptions, DeepVerifyReport, VerificationCheck, VerificationStatus};

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("invalid ffprobe JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("media has no usable video stream")]
    MissingVideo,
    #[error("media duration or frame rate is invalid")]
    InvalidTiming,
    #[error("Source Media and destination must be distinct and nonempty")]
    InvalidDestination,
    #[error("invalid Output Artifact: {0}")]
    InvalidArtifact(&'static str),
    #[error("media tool failed with exit code {0:?}")]
    ToolFailed(Option<i32>),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRate {
    pub numerator: u32,
    pub denominator: u32,
}

impl FrameRate {
    fn parse(value: &str) -> Option<Self> {
        let (numerator, denominator) = value.split_once('/')?;
        let rate = Self {
            numerator: numerator.parse().ok()?,
            denominator: denominator.parse().ok()?,
        };
        (rate.numerator > 0 && rate.denominator > 0).then_some(rate)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub duration_seconds: f64,
    pub video_duration_ms: Option<u64>,
    pub video_codec: String,
    pub pix_fmt: Option<String>,
    #[serde(default)]
    pub color_space: Option<String>,
    #[serde(default)]
    pub color_primaries: Option<String>,
    #[serde(default)]
    pub color_transfer: Option<String>,
    pub format_name: Option<String>,
    pub major_brand: Option<String>,
    pub audio_codecs: Vec<String>,
    #[serde(default)]
    pub subtitle_codecs: Vec<String>,
}

pub fn is_mp4_copy_compatible_audio_codec(codec: &str) -> bool {
    matches!(
        codec.trim().to_ascii_lowercase().as_str(),
        "aac" | "mp3" | "ac3" | "eac3" | "alac" | "opus" | "flac" | "mp2"
    )
}

/// Color names that the FFmpeg filters below accept. Anything else counts as undeclared.
const COLOR_SPACES: [&str; 7] = [
    "bt709",
    "fcc",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "bt2020nc",
    "bt2020c",
];
const COLOR_PRIMARIES: [&str; 8] = [
    "bt709",
    "bt470m",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "bt2020",
    "smpte431",
    "smpte432",
];
const COLOR_TRANSFERS: [&str; 12] = [
    "bt709",
    "bt470m",
    "bt470bg",
    "smpte170m",
    "smpte240m",
    "linear",
    "iec61966-2-1",
    "iec61966-2-4",
    "bt2020-10",
    "bt2020-12",
    "smpte2084",
    "arib-std-b67",
];

fn known<'a>(name: &'a Option<String>, names: &[&str]) -> Option<&'a str> {
    name.as_deref().filter(|name| names.contains(name))
}

impl MediaInfo {
    pub fn is_rgb(&self) -> bool {
        self.pix_fmt.as_deref().is_some_and(|format| {
            ["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr"]
                .iter()
                .any(|prefix| format.starts_with(prefix))
        })
    }

    /// The YUV matrix to read this video with, when FFmpeg would choose another one than players.
    pub fn undeclared_matrix(&self) -> Option<&'static str> {
        (!self.is_rgb() && known(&self.color_space, &COLOR_SPACES).is_none() && self.is_hd())
            .then_some("bt709")
    }

    fn is_hd(&self) -> bool {
        self.width >= 1280 || self.height > 576
    }

    /// The FFmpeg filter that writes RGB frames made from this source as YUV with its colors.
    /// An undeclared color space is the one that players use for the frame size;
    /// `source_color` in engines/sdk/video_color.py follows the same rule.
    pub fn rgb_to_yuv_filter(&self) -> String {
        let color_space = match known(&self.color_space, &COLOR_SPACES) {
            Some(name) => name,
            None if self.is_rgb() || self.is_hd() => "bt709",
            None => "smpte170m",
        };
        let matrix = match color_space {
            "bt470bg" | "smpte170m" => "bt601",
            "bt2020nc" | "bt2020c" => "bt2020",
            name => name,
        };
        let mut filter = format!(
            "scale=out_color_matrix={matrix}:out_range=tv,format=yuv420p,\
             setparams=range=tv:colorspace={color_space}"
        );
        if let Some(name) = known(&self.color_primaries, &COLOR_PRIMARIES) {
            filter.push_str(&format!(":color_primaries={name}"));
        }
        if let Some(name) = known(&self.color_transfer, &COLOR_TRANSFERS) {
            filter.push_str(&format!(":color_trc={name}"));
        }
        filter
    }

    pub fn audio_mp4_copy_compatible(&self) -> bool {
        self.audio_codecs
            .iter()
            .all(|codec| is_mp4_copy_compatible_audio_codec(codec))
    }

    pub fn is_mp4(&self) -> bool {
        self.is_mp4_container()
    }

    pub fn is_mp4_container(&self) -> bool {
        self.format_name
            .as_deref()
            .is_some_and(|names| names.split(',').any(|name| name == "mp4"))
            && self.major_brand.as_deref().is_some_and(|brand| {
                matches!(
                    brand.trim().to_ascii_lowercase().as_str(),
                    "isom"
                        | "iso2"
                        | "iso3"
                        | "iso4"
                        | "iso5"
                        | "iso6"
                        | "iso7"
                        | "iso8"
                        | "iso9"
                        | "mp41"
                        | "mp42"
                        | "avc1"
                        | "m4v"
                        | "dash"
                        | "av01"
                        | "hvc1"
                        | "hev1"
                )
            })
    }

    pub fn video_length_ms(&self) -> u64 {
        self.video_duration_ms
            .unwrap_or_else(|| (self.duration_seconds * 1000.0).round() as u64)
    }

    pub fn needs_video_duration_scan(&self) -> bool {
        self.video_duration_ms.is_none()
            && (!self.audio_codecs.is_empty() || !self.subtitle_codecs.is_empty())
    }

    pub fn expected_duration_bounds(
        &self,
        clip: Option<ClipRange>,
    ) -> Result<(u64, u64), MediaError> {
        let source = self.video_length_ms();
        let target = clip.map_or(source, |range| {
            range
                .duration_ms()
                .min(source.saturating_sub(range.start_ms()))
        });
        if target == 0 {
            return Err(MediaError::InvalidTiming);
        }
        const TOLERANCE_MS: u64 = 500;
        Ok((
            target.saturating_sub(TOLERANCE_MS).max(1),
            target.saturating_add(TOLERANCE_MS),
        ))
    }

    pub fn validate_decode(&self, output: &Output) -> Result<(), MediaError> {
        // FFprobe can return success after a demux or decode error.
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(MediaError::InvalidArtifact("video decode failed"));
        }
        #[derive(Deserialize)]
        struct Counts {
            nb_frames: Option<String>,
            nb_read_frames: Option<String>,
            nb_read_packets: Option<String>,
        }
        #[derive(Deserialize)]
        struct Scan {
            streams: Vec<Counts>,
        }
        let scan: Scan = serde_json::from_slice(&output.stdout)?;
        let counts = scan.streams.first().ok_or(MediaError::MissingVideo)?;
        let number = |value: &Option<String>| value.as_deref().and_then(|s| s.parse::<u64>().ok());
        let frames = number(&counts.nb_read_frames).unwrap_or(0);
        let packets = number(&counts.nb_read_packets).unwrap_or(0);
        // An MP4 edit list can discard leading packets after decoding.
        if frames == 0
            || packets == 0
            || number(&counts.nb_frames).is_some_and(|n| n != frames && n != packets)
        {
            return Err(MediaError::InvalidArtifact("incomplete video frames"));
        }
        Ok(())
    }

    pub fn require_audio(&self, required: bool) -> Result<(), MediaError> {
        if required && self.audio_codecs.is_empty() {
            return Err(MediaError::InvalidArtifact(
                "expected original audio stream",
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct ProbeResponse {
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    pub format_name: Option<String>,
    duration: Option<String>,
    tags: Option<FormatTags>,
}

#[derive(Deserialize)]
struct FormatTags {
    major_brand: Option<String>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: String,
    codec_name: Option<String>,
    pix_fmt: Option<String>,
    color_space: Option<String>,
    color_primaries: Option<String>,
    color_transfer: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    tags: Option<HashMap<String, String>>,
    nb_frames: Option<String>,
}

fn valid_duration(value: Option<&str>) -> Option<f64> {
    value
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn duration_tag_seconds(value: &str) -> Option<f64> {
    let value = value.trim();
    let Some((prefix, seconds)) = value.rsplit_once(':') else {
        return valid_duration(Some(value));
    };
    let seconds = seconds.parse::<f64>().ok()?;
    if !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let minutes = if let Some((hours, minutes)) = prefix.split_once(':') {
        let minutes = minutes.parse::<u64>().ok()?;
        if minutes >= 60 {
            return None;
        }
        hours
            .parse::<u64>()
            .ok()?
            .checked_mul(60)?
            .checked_add(minutes)?
    } else {
        prefix.parse::<u64>().ok()?
    };
    let total = minutes as f64 * 60.0 + seconds;
    (total > 0.0).then_some(total)
}

pub fn parse_ffprobe(json: &[u8]) -> Result<MediaInfo, MediaError> {
    let response: ProbeResponse = serde_json::from_slice(json)?;
    let video = response
        .streams
        .iter()
        .find(|stream| stream.codec_type == "video")
        .ok_or(MediaError::MissingVideo)?;
    let width = video
        .width
        .filter(|width| *width > 0)
        .ok_or(MediaError::MissingVideo)?;
    let height = video
        .height
        .filter(|height| *height > 0)
        .ok_or(MediaError::MissingVideo)?;
    let frame_rate = video
        .avg_frame_rate
        .as_deref()
        .and_then(FrameRate::parse)
        .or_else(|| video.r_frame_rate.as_deref().and_then(FrameRate::parse))
        .ok_or(MediaError::InvalidTiming)?;
    let video_seconds = valid_duration(video.duration.as_deref())
        .or_else(|| {
            video
                .tags
                .as_ref()?
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("duration"))
                .and_then(|(_, value)| duration_tag_seconds(value))
        })
        .or_else(|| {
            let frames = video.nb_frames.as_deref()?.parse::<u64>().ok()?;
            (frames > 0).then_some(
                frames as f64 * frame_rate.denominator as f64 / frame_rate.numerator as f64,
            )
        });
    let duration_seconds = valid_duration(
        response
            .format
            .as_ref()
            .and_then(|format| format.duration.as_deref()),
    )
    .or(video_seconds)
    .ok_or(MediaError::InvalidTiming)?;
    let video_codec = video
        .codec_name
        .clone()
        .filter(|codec| !codec.is_empty())
        .ok_or(MediaError::MissingVideo)?;
    let audio_codecs = response
        .streams
        .iter()
        .filter(|stream| stream.codec_type == "audio")
        .map(|stream| {
            stream
                .codec_name
                .clone()
                .filter(|codec| !codec.is_empty())
                .ok_or(MediaError::InvalidArtifact("audio codec missing"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let pix_fmt = video.pix_fmt.clone();
    let color_space = video.color_space.clone();
    let color_primaries = video.color_primaries.clone();
    let color_transfer = video.color_transfer.clone();
    let video_duration_ms = video_seconds.map(|s| (s * 1000.0).round() as u64);
    let subtitle_codecs = response
        .streams
        .into_iter()
        .filter(|stream| stream.codec_type == "subtitle")
        .filter_map(|stream| stream.codec_name.filter(|codec| !codec.is_empty()))
        .collect::<Vec<_>>();
    Ok(MediaInfo {
        width,
        height,
        frame_rate,
        duration_seconds,
        video_duration_ms,
        video_codec,
        pix_fmt,
        color_space,
        color_primaries,
        color_transfer,
        major_brand: response
            .format
            .as_ref()
            .and_then(|f| f.tags.as_ref())
            .and_then(|tags| tags.major_brand.clone()),
        format_name: response.format.and_then(|format| format.format_name),
        audio_codecs,
        subtitle_codecs,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl MediaCommand {
    pub fn output(&self) -> Result<Output, MediaError> {
        let output = hinomo_core::background_command(&self.program)
            .args(&self.args)
            .output()?;
        if !output.status.success() {
            return Err(MediaError::ToolFailed(output.status.code()));
        }
        Ok(output)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NvencCodec {
    #[default]
    Hevc,
    Av1,
    H264,
}

impl NvencCodec {
    fn encoding_args(self) -> Vec<OsString> {
        let cq = match self {
            Self::Hevc => "20",
            Self::H264 => "19",
            Self::Av1 => "22",
        };
        strings(["-c:v", self.encoder(), "-rc", "vbr", "-cq", cq, "-b:v", "0"])
    }

    pub fn encoder(self) -> &'static str {
        match self {
            Self::Hevc => "hevc_nvenc",
            Self::Av1 => "av1_nvenc",
            Self::H264 => "h264_nvenc",
        }
    }

    pub fn codec_name(self) -> &'static str {
        match self {
            Self::Hevc => "hevc",
            Self::Av1 => "av1",
            Self::H264 => "h264",
        }
    }

    pub fn file_extension(self) -> &'static str {
        match self {
            Self::Hevc | Self::Av1 | Self::H264 => "mp4",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaToolsSource {
    SystemPath,
    Bundled,
    Managed,
    Missing,
}

#[derive(Debug, Clone)]
pub struct MediaTools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Default for MediaTools {
    fn default() -> Self {
        Self::new("ffmpeg", "ffprobe")
    }
}

impl MediaTools {
    pub fn new(ffmpeg: impl Into<PathBuf>, ffprobe: impl Into<PathBuf>) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
        }
    }

    pub fn ffmpeg_path(&self) -> &Path {
        &self.ffmpeg
    }

    pub fn ffprobe_path(&self) -> &Path {
        &self.ffprobe
    }

    pub fn bin_dir(&self) -> Option<&Path> {
        let parent = self.ffmpeg.parent()?;
        if parent.as_os_str().is_empty() {
            None
        } else {
            Some(parent)
        }
    }

    pub fn probe_version(&self) -> Option<String> {
        let version = tool_version(&self.ffmpeg, "ffmpeg")?;
        self.has_valid_ffprobe().then_some(version)
    }

    pub fn has_valid_ffprobe(&self) -> bool {
        tool_version(&self.ffprobe, "ffprobe").is_some()
    }

    pub fn discover(
        app_dir: Option<&Path>,
        data_dir: Option<&Path>,
    ) -> Option<(Self, MediaToolsSource)> {
        Self::discover_verified(app_dir, data_dir).map(|(tools, source, _)| (tools, source))
    }

    pub fn discover_verified(
        app_dir: Option<&Path>,
        data_dir: Option<&Path>,
    ) -> Option<(Self, MediaToolsSource, String)> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        Self::discover_in(std::env::split_paths(&path), app_dir, data_dir)
    }

    fn discover_in(
        paths: impl Iterator<Item = PathBuf>,
        app_dir: Option<&Path>,
        data_dir: Option<&Path>,
    ) -> Option<(Self, MediaToolsSource, String)> {
        let paths: Vec<_> = paths.filter(|dir| !dir.as_os_str().is_empty()).collect();
        let mut system = paths
            .iter()
            .cloned()
            .map(|dir| (dir, MediaToolsSource::SystemPath));
        let verify = |(dir, source): (PathBuf, MediaToolsSource)| {
            let (ffmpeg, ffprobe) = pair_in_dir(&dir)?;
            let tools = Self::new(ffmpeg, ffprobe);
            let version = tools.probe_version()?;
            Some((tools, source, version))
        };
        system
            .find_map(verify)
            .or_else(|| split_path_pair(&paths))
            .or_else(|| fallback_directories(app_dir, data_dir).find_map(verify))
    }

    pub fn probe_command(&self, path: &Path) -> MediaCommand {
        let mut args = strings([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ]);
        args.push(path.as_os_str().into());
        MediaCommand {
            program: self.ffprobe.clone(),
            args,
        }
    }

    pub fn decode_scan_command(&self, path: &Path) -> MediaCommand {
        // ffprobe decodes on one thread by default, too slow for large FFV1 frames.
        let mut args = strings([
            "-v",
            "error",
            "-threads",
            "0",
            "-err_detect",
            "explode",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-count_packets",
            "-show_entries",
            "stream=nb_frames,nb_read_frames,nb_read_packets",
            "-of",
            "json",
        ]);
        args.push(path.as_os_str().into());
        MediaCommand {
            program: self.ffprobe.clone(),
            args,
        }
    }

    pub fn strict_decode_command(&self, path: &Path) -> MediaCommand {
        let mut args = strings([
            "-v",
            "error",
            "-xerror",
            "-err_detect",
            "explode",
            "-nostdin",
            "-i",
        ]);
        args.push(path.as_os_str().into());
        args.extend(strings([
            "-map",
            "0:v:0",
            "-fps_mode",
            "passthrough",
            // FFmpeg 6 rounds to the frame rate by default and warns about valid files.
            "-enc_time_base",
            "1:1000000",
            "-progress",
            "pipe:1",
            "-nostats",
            "-f",
            "null",
            "-",
        ]));
        MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        }
    }

    pub fn probe(&self, path: &Path) -> Result<MediaInfo, MediaError> {
        if path.as_os_str().is_empty() {
            return Err(MediaError::InvalidDestination);
        }
        let output = self.probe_command(path).output()?;
        parse_ffprobe(&output.stdout)
    }

    pub fn confirms_missing_video(&self, path: &Path, data_dir: Option<&Path>) -> bool {
        let system_path = std::env::var_os("PATH").unwrap_or_default();
        let app = std::env::current_exe().ok();
        let fallback = fallback_directories(app.as_deref().and_then(Path::parent), data_dir);
        let dirs = std::env::split_paths(&system_path)
            .filter(|dir| !dir.as_os_str().is_empty())
            .chain(fallback.map(|(dir, _)| dir));
        let mut seen = HashSet::new();
        if let Ok(selected) = self.ffprobe.canonicalize() {
            seen.insert(selected);
        }
        for dir in dirs {
            let probe = dir.join(tool_binary_names().1);
            if !probe.is_file()
                || !seen.insert(probe.canonicalize().unwrap_or_else(|_| probe.clone()))
            {
                continue;
            }
            let candidate = Self::new(&self.ffmpeg, probe);
            if candidate.has_valid_ffprobe()
                && !matches!(candidate.probe(path), Err(MediaError::MissingVideo))
            {
                return false;
            }
        }
        true
    }

    pub fn extract_frame_command(
        &self,
        source: &Path,
        timestamp_ms: u64,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        if source == destination
            || source.as_os_str().is_empty()
            || destination.as_os_str().is_empty()
        {
            return Err(MediaError::InvalidDestination);
        }
        let mut args = strings(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
        if timestamp_ms > 0 {
            args.extend(strings(["-ss", &seconds(timestamp_ms)]));
        }
        args.push("-i".into());
        args.push(source.as_os_str().into());
        args.extend(strings(["-frames:v", "1", "-c:v", "png"]));
        args.push(destination.as_os_str().into());
        Ok(MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        })
    }

    pub fn frame_png_command(
        &self,
        source: &Path,
        seek_ms: u64,
        matrix: Option<&str>,
    ) -> Result<MediaCommand, MediaError> {
        if source.as_os_str().is_empty() {
            return Err(MediaError::InvalidDestination);
        }
        let mut args = strings(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        if seek_ms > 0 {
            args.extend(strings(["-ss", &seconds(seek_ms)]));
        }
        args.push("-i".into());
        args.push(source.as_os_str().into());
        if let Some(matrix) = matrix {
            args.extend(strings(["-vf", &format!("scale=in_color_matrix={matrix}")]));
        }
        args.extend(strings([
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ]));
        Ok(MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        })
    }

    pub fn extract_frame_png(
        &self,
        source: &Path,
        timestamp_ms: u64,
    ) -> Result<Vec<u8>, MediaError> {
        let matrix = self
            .probe(source)
            .ok()
            .and_then(|info| info.undeclared_matrix());
        let run = |seek_ms| -> Result<Vec<u8>, MediaError> {
            let command = self.frame_png_command(source, seek_ms, matrix)?;
            Ok(command.output()?.stdout)
        };
        let bytes = run(timestamp_ms)?;
        let bytes = if bytes.is_empty() && timestamp_ms > 0 {
            run(0)?
        } else {
            bytes
        };
        Self::validate_frame_png(bytes)
    }

    pub fn validate_frame_png(bytes: Vec<u8>) -> Result<Vec<u8>, MediaError> {
        const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
        if !bytes.starts_with(PNG_SIGNATURE) {
            return Err(MediaError::InvalidArtifact("extracted frame is not a PNG"));
        }
        Ok(bytes)
    }

    pub fn extract_preview_clip(
        &self,
        source: &SourceMedia,
        sample: PreviewSample,
        destination: &Path,
    ) -> Result<MediaInfo, MediaError> {
        self.preview_command(source, sample, destination)?
            .output()?;
        self.probe(destination)
    }

    pub fn clip_range_command(
        &self,
        source: &SourceMedia,
        range: ClipRange,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        self.encode_command(source.path(), destination, Some(range), None)
    }

    pub fn checkpoint_command(
        &self,
        source: &Path,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        self.encode_command(source, destination, None, None)
    }

    pub fn preview_command(
        &self,
        source: &SourceMedia,
        sample: PreviewSample,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        self.clip_range_command(source, sample.range(), destination)
    }

    pub fn final_encode_command(
        &self,
        source: &Path,
        destination: &Path,
        codec: NvencCodec,
    ) -> Result<MediaCommand, MediaError> {
        self.encode_command(source, destination, None, Some(codec))
    }

    pub fn extract_audio_for_stt_command(
        &self,
        source: &Path,
        clip_range: Option<ClipRange>,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        if source == destination
            || source.as_os_str().is_empty()
            || destination.as_os_str().is_empty()
        {
            return Err(MediaError::InvalidDestination);
        }
        let mut args = strings(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
        if let Some(range) = clip_range {
            args.extend(strings([
                "-ss",
                &seconds(range.start_ms()),
                "-t",
                &seconds(range.duration_ms()),
            ]));
        }
        args.push("-i".into());
        args.push(source.as_os_str().into());
        args.extend(strings([
            "-vn",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "pcm_s16le",
        ]));
        args.push(destination.as_os_str().into());
        Ok(MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        })
    }

    pub fn final_encode_with_audio_command(
        &self,
        video_source: &Path,
        audio_source: &Path,
        clip_range: Option<ClipRange>,
        destination: &Path,
        codec: NvencCodec,
    ) -> Result<MediaCommand, MediaError> {
        self.final_encode_with_audio_and_subtitles_command(
            video_source,
            audio_source,
            clip_range,
            None,
            None,
            destination,
            codec,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn final_encode_with_audio_and_subtitles_command(
        &self,
        video_source: &Path,
        audio_source: &Path,
        clip_range: Option<ClipRange>,
        subtitle_path: Option<&Path>,
        subtitle_language: Option<&str>,
        destination: &Path,
        codec: NvencCodec,
    ) -> Result<MediaCommand, MediaError> {
        self.final_mux_with_audio_mode(
            video_source,
            audio_source,
            clip_range,
            subtitle_path,
            subtitle_language,
            destination,
            Some(codec),
            None,
            true,
        )
    }

    pub fn final_mux_copy_with_audio_and_subtitles_command(
        &self,
        video_source: &Path,
        audio_source: &Path,
        clip_range: Option<ClipRange>,
        subtitle_path: Option<&Path>,
        subtitle_language: Option<&str>,
        destination: &Path,
    ) -> Result<MediaCommand, MediaError> {
        self.final_mux_with_audio_mode(
            video_source,
            audio_source,
            clip_range,
            subtitle_path,
            subtitle_language,
            destination,
            None,
            None,
            true,
        )
    }

    /// `video_filter` only applies when `codec` is set, because copied video is not decoded.
    #[allow(clippy::too_many_arguments)]
    pub fn final_mux_with_audio_mode(
        &self,
        video_source: &Path,
        audio_source: &Path,
        clip_range: Option<ClipRange>,
        subtitle_path: Option<&Path>,
        subtitle_language: Option<&str>,
        destination: &Path,
        codec: Option<NvencCodec>,
        video_filter: Option<&str>,
        audio_copy: bool,
    ) -> Result<MediaCommand, MediaError> {
        if video_source == destination
            || audio_source == destination
            || subtitle_path.is_some_and(|path| path == destination || path.as_os_str().is_empty())
            || video_source.as_os_str().is_empty()
            || audio_source.as_os_str().is_empty()
            || destination.as_os_str().is_empty()
        {
            return Err(MediaError::InvalidDestination);
        }
        let subtitle_codec = if subtitle_path.is_some() {
            let ext = destination
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase);
            match ext.as_deref() {
                Some("mp4") => Some("mov_text"),
                Some("mkv") => Some("srt"),
                _ => return Err(MediaError::InvalidDestination),
            }
        } else {
            None
        };
        let mut args = strings(["-hide_banner", "-loglevel", "error", "-nostdin", "-n", "-i"]);
        args.push(video_source.as_os_str().into());
        if let Some(range) = clip_range {
            args.extend(strings([
                "-ss",
                &seconds(range.start_ms()),
                "-t",
                &seconds(range.duration_ms()),
            ]));
        }
        args.push("-i".into());
        args.push(audio_source.as_os_str().into());
        if let Some(subtitle) = subtitle_path {
            args.push("-i".into());
            args.push(subtitle.as_os_str().into());
        }
        args.extend(strings(["-map", "0:v:0", "-map", "1:a?"]));
        if let Some(codec) = codec {
            if let Some(filter) = video_filter {
                args.extend(strings(["-vf", filter]));
            }
            args.extend(codec.encoding_args());
            args.extend(strings(["-pix_fmt", "yuv420p"]));
        } else {
            args.extend(strings(["-c:v", "copy"]));
        }
        if !audio_copy
            && destination
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        {
            args.extend(strings(["-c:a", "aac", "-b:a", "256k"]));
        } else {
            args.extend(strings(["-c:a", "copy"]));
        }
        if let Some(sub_codec) = subtitle_codec {
            args.extend(strings(["-map", "2:s:0", "-c:s", sub_codec]));
            if let Some(lang) = subtitle_language
                .map(iso_639_2_language)
                .filter(|value| !value.is_empty())
            {
                args.extend(strings(["-metadata:s:s:0", &format!("language={lang}")]));
            }
        }
        args.push(destination.as_os_str().into());
        Ok(MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        })
    }

    fn encode_command(
        &self,
        source: &Path,
        destination: &Path,
        range: Option<ClipRange>,
        codec: Option<NvencCodec>,
    ) -> Result<MediaCommand, MediaError> {
        if source == destination
            || source.as_os_str().is_empty()
            || destination.as_os_str().is_empty()
        {
            return Err(MediaError::InvalidDestination);
        }
        let mut args = strings(["-hide_banner", "-loglevel", "error", "-nostdin", "-n", "-i"]);
        args.push(source.as_os_str().into());
        if let Some(range) = range {
            args.extend(strings([
                "-ss",
                &seconds(range.start_ms()),
                "-t",
                &seconds(range.duration_ms()),
            ]));
        }
        args.extend(strings(["-map", "0:v:0", "-map", "0:a?"]));
        if let Some(codec) = codec {
            args.extend(codec.encoding_args());
        } else {
            args.extend(strings([
                "-c:v",
                "ffv1",
                "-level",
                "3",
                "-g",
                "1",
                "-slicecrc",
                "1",
            ]));
        }
        args.extend(strings(["-c:a", "copy"]));
        args.push(destination.as_os_str().into());
        Ok(MediaCommand {
            program: self.ffmpeg.clone(),
            args,
        })
    }

    pub fn verify_artifact(
        &self,
        path: &Path,
        expected: &ArtifactExpectation,
    ) -> Result<MediaInfo, MediaError> {
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(MediaError::InvalidArtifact("not a nonempty file"));
        }
        let info = self.probe(path)?;
        if !info.needs_video_duration_scan() {
            expected.validate(&info)?;
        }
        info.validate_decode(&self.decode_scan_command(path).output()?)?;
        expected.validate_presentation(&info, &self.strict_decode_command(path).output()?)?;
        Ok(info)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ArtifactExpectation {
    pub dimensions: Option<(u32, u32)>,
    pub video_codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_video_codecs: Option<Vec<String>>,
    pub audio_codecs: Option<Vec<String>>,
    pub duration_ms: Option<(u64, u64)>,
}

impl ArtifactExpectation {
    pub fn duration_bounds(&self) -> Option<(u64, u64)> {
        self.duration_ms.map(|(a, b)| {
            // Earlier stored plans use (target, tolerance), with tolerance below target.
            if a > b {
                (a.saturating_sub(b), a.saturating_add(b))
            } else {
                (a, b)
            }
        })
    }

    pub fn constrain_duration(&mut self, (mut min, mut max): (u64, u64)) -> Result<(), MediaError> {
        if let Some((lower, upper)) = self.duration_bounds() {
            min = min.max(lower);
            max = max.min(upper);
        }
        if min > max {
            return Err(MediaError::InvalidTiming);
        }
        self.duration_ms = Some((min, max));
        Ok(())
    }

    fn validate_duration(&self, ms: u64) -> Result<(), MediaError> {
        if ms == 0
            || self
                .duration_bounds()
                .is_some_and(|(min, max)| !(min..=max).contains(&ms))
        {
            return Err(MediaError::InvalidArtifact("unexpected video duration"));
        }
        Ok(())
    }

    pub fn decoded_duration_ms(output: &Output) -> Result<u64, MediaError> {
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(MediaError::InvalidArtifact("strict video decode failed"));
        }
        let progress = String::from_utf8_lossy(&output.stdout);
        let ms = progress
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("out_time_us="))
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(MediaError::InvalidTiming)?
            / 1000;
        if ms == 0 {
            return Err(MediaError::InvalidTiming);
        }
        Ok(ms)
    }

    pub fn validate_presentation(
        &self,
        info: &MediaInfo,
        output: &Output,
    ) -> Result<(), MediaError> {
        let ms = Self::decoded_duration_ms(output)?;
        if info.needs_video_duration_scan() {
            return self.validate(&MediaInfo {
                video_duration_ms: Some(ms),
                ..info.clone()
            });
        }
        let (min, max) = info.expected_duration_bounds(None)?;
        if !(min..=max).contains(&ms) {
            return Err(MediaError::InvalidArtifact("inconsistent video duration"));
        }
        self.validate_duration(ms)
    }

    pub fn validate(&self, info: &MediaInfo) -> Result<(), MediaError> {
        if info.width == 0 || info.height == 0 {
            return Err(MediaError::InvalidArtifact("invalid video dimensions"));
        }
        if !info.duration_seconds.is_finite() || info.duration_seconds <= 0.0 {
            return Err(MediaError::InvalidArtifact("invalid video duration"));
        }
        if self
            .dimensions
            .is_some_and(|dimensions| dimensions != (info.width, info.height))
        {
            return Err(MediaError::InvalidArtifact("unexpected dimensions"));
        }
        if self
            .video_codec
            .as_ref()
            .is_some_and(|codec| codec != &info.video_codec)
            || self
                .allowed_video_codecs
                .as_ref()
                .is_some_and(|codecs| !codecs.contains(&info.video_codec))
        {
            return Err(MediaError::InvalidArtifact("unexpected video codec"));
        }
        if self
            .audio_codecs
            .as_ref()
            .is_some_and(|codecs| codecs != &info.audio_codecs)
        {
            return Err(MediaError::InvalidArtifact("unexpected audio codecs"));
        }
        self.validate_duration(info.video_length_ms())
    }
}

fn seconds(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

fn iso_639_2_language(code: &str) -> String {
    let trimmed = code.trim().to_ascii_lowercase();
    let base = trimmed.split(['-', '_']).next().unwrap_or("");
    match base {
        "ja" | "jpn" => "jpn".into(),
        "ko" | "kor" => "kor".into(),
        "en" | "eng" => "eng".into(),
        "zh" | "zho" | "chi" => "zho".into(),
        "fr" | "fra" | "fre" => "fra".into(),
        "de" | "deu" | "ger" => "deu".into(),
        "es" | "spa" => "spa".into(),
        other if !other.is_empty() && other.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            other.to_owned()
        }
        _ => String::new(),
    }
}

fn strings<const N: usize>(values: [&str; N]) -> Vec<OsString> {
    values.into_iter().map(OsString::from).collect()
}

fn fallback_directories<'a>(
    app_dir: Option<&'a Path>,
    data_dir: Option<&Path>,
) -> impl Iterator<Item = (PathBuf, MediaToolsSource)> + 'a {
    let bundled = app_dir.into_iter().flat_map(|dir| {
        ["tools/ffmpeg/bin", "tools/ffmpeg", "ffmpeg/bin", "ffmpeg"]
            .map(|rel| (dir.join(rel), MediaToolsSource::Bundled))
    });
    let managed = data_dir.map(|dir| (dir.join("tools/ffmpeg/bin"), MediaToolsSource::Managed));
    bundled.chain(managed)
}

fn tool_version(program: &Path, tool: &str) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut child = hinomo_core::background_command(program)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    let reader = thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        if stdout.take(64 * 1024).read_to_end(&mut bytes).is_ok() {
            let _ = sender.send(bytes);
        }
    });
    let status = loop {
        if reader.is_err() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let bytes = receiver
        .recv_timeout(deadline.checked_duration_since(Instant::now())?)
        .ok()?;
    let output = String::from_utf8_lossy(&bytes);
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut tokens = line.split_whitespace();
    (tokens.next()?.eq_ignore_ascii_case(tool) && tokens.next()?.eq_ignore_ascii_case("version"))
        .then(|| line.to_owned())
}

fn tool_binary_names() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("ffmpeg.exe", "ffprobe.exe")
    } else {
        ("ffmpeg", "ffprobe")
    }
}

fn pair_in_dir(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let (ffmpeg_name, ffprobe_name) = tool_binary_names();
    let ffmpeg = dir.join(ffmpeg_name);
    let ffprobe = dir.join(ffprobe_name);
    (ffmpeg.is_file() && ffprobe.is_file()).then_some((ffmpeg, ffprobe))
}

fn split_path_pair(paths: &[PathBuf]) -> Option<(MediaTools, MediaToolsSource, String)> {
    let (ff, fp) = tool_binary_names();
    for dir in paths {
        let ffmpeg = dir.join(ff);
        if !ffmpeg.is_file() {
            continue;
        }
        for other in paths.iter().filter(|other| *other != dir) {
            let ffprobe = other.join(fp);
            if ffprobe.is_file() {
                let tools = MediaTools::new(&ffmpeg, ffprobe);
                if let Some(version) = tools.probe_version() {
                    return Some((tools, MediaToolsSource::SystemPath, version));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE: &[u8] = br#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"30000/1001"},{"codec_type":"audio","codec_name":"aac"}],"format":{"duration":"2.002"}}"#;

    #[test]
    fn mkv_video_duration_prefers_stream_then_tag_then_frame_count_over_longer_subtitles() {
        let mut probe = serde_json::json!({
            "format": {"format_name":"matroska,webm","duration":"241.000"},
            "streams": [
                {"codec_type":"video","codec_name":"h264","width":320,"height":240,
                 "avg_frame_rate":"24/1","duration":"N/A","tags":{"DURATION":"00:04:00.000000000"}},
                {"codec_type":"audio","codec_name":"aac","tags":{"DURATION":"00:04:00.021000000"}},
                {"codec_type":"subtitle","codec_name":"subrip","duration":"241"}
            ]
        });
        let parse =
            |value: &serde_json::Value| parse_ffprobe(&serde_json::to_vec(value).unwrap()).unwrap();
        let info = parse(&probe);
        assert_eq!(info.duration_seconds, 241.0);
        assert_eq!(info.video_duration_ms, Some(240000));
        assert_eq!(
            info.expected_duration_bounds(None).unwrap(),
            (239500, 240500)
        );
        probe["streams"][0]["nb_frames"] = "5760".into();
        for tag in ["04:00.125", "240.125", "00:04:00.125000000"] {
            probe["streams"][0]["tags"] = serde_json::json!({"DuRaTiOn":tag});
            assert_eq!(parse(&probe).video_duration_ms, Some(240125));
        }
        probe["streams"][0]["duration"] = "239.875".into();
        assert_eq!(parse(&probe).video_duration_ms, Some(239875));
        probe["streams"][0]["duration"] = "0".into();
        probe["streams"][0]["tags"] = serde_json::json!({"DURATION":"invalid"});
        assert_eq!(parse(&probe).video_duration_ms, Some(240000));
        probe["streams"][0]["nb_frames"] = "N/A".into();
        assert!(parse(&probe).needs_video_duration_scan());
    }

    #[test]
    fn source_video_duration_clamps_clips_and_intersects_stage_expectations() {
        let mut source = parse_ffprobe(PROBE).unwrap();
        source.duration_seconds = 10.0;
        assert_eq!(
            source.expected_duration_bounds(None).unwrap(),
            (9500, 10500)
        );
        source.video_duration_ms = Some(6000);
        let bounds = source
            .expected_duration_bounds(Some(ClipRange::new(2000, 9500).unwrap()))
            .unwrap();
        assert_eq!(bounds, (3500, 4500));
        assert!(source
            .expected_duration_bounds(Some(ClipRange::new(6000, 7000).unwrap()))
            .is_err());
        let mut stage = ArtifactExpectation {
            duration_ms: Some((4300, 300)),
            ..Default::default()
        };
        stage.constrain_duration(bounds).unwrap();
        assert_eq!(stage.duration_ms, Some((4000, 4500)));
        assert!(stage.constrain_duration((5000, 6000)).is_err());
        assert_eq!(stage.duration_ms, Some((4000, 4500)));
        source.video_duration_ms = Some(3600000);
        assert_eq!(
            source.expected_duration_bounds(None).unwrap(),
            (3599500, 3600500)
        );
    }

    #[test]
    fn mp4_copy_requires_recognized_brand_and_format() {
        let mut info = parse_ffprobe(PROBE).unwrap();
        info.format_name = Some("mov,mp4,m4a,3gp,3g2,mj2".into());
        assert!(!info.is_mp4_container());
        for brand in ["qt  ", "unknown", ""] {
            info.major_brand = Some(brand.into());
            assert!(!info.is_mp4_container());
        }
        for brand in ["isom", "iso6", " MP42 ", "M4V ", "dash", "avc1"] {
            info.major_brand = Some(brand.into());
            assert!(info.is_mp4_container());
        }
        info.format_name = Some("matroska,webm".into());
        assert!(!info.is_mp4_container());
    }

    #[test]
    fn ffprobe_parser_preserves_fractional_fps_and_audio() {
        let info = parse_ffprobe(PROBE).unwrap();
        assert_eq!((info.width, info.height), (1920, 1080));
        assert_eq!(
            info.frame_rate,
            FrameRate {
                numerator: 30000,
                denominator: 1001
            }
        );
        assert_eq!(info.duration_seconds, 2.002);
        assert_eq!(info.audio_codecs, ["aac"]);
        assert!(parse_ffprobe(br#"{"streams":[],"format":{}}"#).is_err());
    }

    #[test]
    fn video_expectation_checks_pixel_metadata_codecs_and_integrity() {
        assert_eq!(parse_ffprobe(PROBE).unwrap().pix_fmt, None);
        let mut json: serde_json::Value = serde_json::from_slice(PROBE).unwrap();
        json["streams"][0]["pix_fmt"] = "yuv420p".into();
        let mut info = parse_ffprobe(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(info.pix_fmt.as_deref(), Some("yuv420p"));
        let mut expected = ArtifactExpectation {
            allowed_video_codecs: Some(vec!["h264".into(), "hevc".into(), "av1".into()]),
            ..Default::default()
        };
        for codec in ["h264", "hevc", "av1"] {
            info.video_codec = codec.into();
            expected.validate(&info).unwrap();
        }
        expected.video_codec = Some("hevc".into());
        assert!(expected.validate(&info).is_err());
        expected.video_codec = None;
        info.video_codec = "ffv1".into();
        assert!(expected.validate(&info).is_err());
        let expected = ArtifactExpectation::default();
        for invalid in [
            MediaInfo {
                width: 0,
                ..info.clone()
            },
            MediaInfo {
                height: 0,
                ..info.clone()
            },
            MediaInfo {
                duration_seconds: 0.0,
                ..info.clone()
            },
            MediaInfo {
                duration_seconds: f64::NAN,
                ..info
            },
        ] {
            assert!(expected.validate(&invalid).is_err());
        }
    }

    #[test]
    fn clip_checkpoint_and_preview_use_lossless_encoding_without_overwriting() {
        let tools = MediaTools::default();
        let source = SourceMedia::new("source media.mp4").unwrap();
        let range = ClipRange::new(1500, 3500).unwrap();
        let clip = tools
            .clip_range_command(&source, range, Path::new("checkpoint.mkv"))
            .unwrap();
        let args: Vec<_> = clip.args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|pair| pair == ["-ss", "1.500"]));
        assert!(args.windows(2).any(|pair| pair == ["-t", "2.000"]));
        assert!(args.windows(2).any(|pair| pair == ["-c:v", "ffv1"]));
        assert!(args.windows(2).any(|pair| pair == ["-c:a", "copy"]));
        assert!(args.contains(&"-n"));
        assert!(args.contains(&"source media.mp4"));
        assert!(tools
            .checkpoint_command(source.path(), source.path())
            .is_err());
        let checkpoint = tools
            .checkpoint_command(source.path(), Path::new("checkpoint.mkv"))
            .unwrap();
        assert!(!checkpoint.args.contains(&OsString::from("-ss")));
        assert_eq!(
            tools
                .preview_command(
                    &source,
                    PreviewSample::new(range).unwrap(),
                    Path::new("checkpoint.mkv")
                )
                .unwrap(),
            clip
        );
    }

    #[test]
    fn mp4_audio_copy_requires_every_stream_to_be_compatible() {
        let mut info = parse_ffprobe(PROBE).unwrap();
        info.audio_codecs.clear();
        assert!(info.audio_mp4_copy_compatible());
        for codec in ["aac", "MP3", "ac3", "EAC3", "alac", "opus", "flac", "mp2"] {
            assert!(is_mp4_copy_compatible_audio_codec(codec));
            info.audio_codecs.push(codec.into());
        }
        assert!(info.audio_mp4_copy_compatible());
        for codec in [
            "wmav1",
            "wmav2",
            "WMAPro",
            "wmalossless",
            "wmavoice",
            "pcm_s16le",
            "vorbis",
            "dts",
            "adpcm_ima_wav",
            "",
        ] {
            assert!(!is_mp4_copy_compatible_audio_codec(codec));
            info.audio_codecs.push(codec.into());
            assert!(!info.audio_mp4_copy_compatible());
            info.audio_codecs.pop();
        }
    }

    #[test]
    fn incompatible_audio_becomes_aac_only_in_mp4_for_both_video_modes() {
        for codec in [None, Some(NvencCodec::Hevc)] {
            for (dest, copy, aac) in [
                ("out.MP4", false, true),
                ("out.mp4", true, false),
                ("out.mkv", false, false),
            ] {
                let command = MediaTools::default()
                    .final_mux_with_audio_mode(
                        Path::new("restored.mp4"),
                        Path::new("input.wmv"),
                        Some(ClipRange::new(500, 1500).unwrap()),
                        Some(Path::new("subs.srt")),
                        Some("ko"),
                        Path::new(dest),
                        codec,
                        None,
                        copy,
                    )
                    .unwrap();
                let args: Vec<_> = command.args.iter().map(|a| a.to_str().unwrap()).collect();
                assert_eq!(
                    args.windows(4)
                        .any(|w| w == ["-c:a", "aac", "-b:a", "256k"]),
                    aac
                );
                assert_eq!(args.windows(2).any(|w| w == ["-c:a", "copy"]), !aac);
                assert_eq!(
                    args.windows(2).any(|w| w == ["-c:v", "copy"]),
                    codec.is_none()
                );
                assert!(args.windows(2).any(|w| w == ["-map", "1:a?"]));
                assert!(args.contains(&"language=kor"));
            }
        }
    }

    #[test]
    fn final_encode_uses_the_selected_nvenc_codec_and_audio_passthrough() {
        let tools = MediaTools::default();
        let video = Path::new("checkpoint.mkv");
        let output = Path::new("output.mp4");
        for (codec, cq) in [
            (NvencCodec::Hevc, "20"),
            (NvencCodec::Av1, "22"),
            (NvencCodec::H264, "19"),
        ] {
            for command in [
                tools.final_encode_command(video, output, codec).unwrap(),
                tools
                    .final_encode_with_audio_command(
                        video,
                        Path::new("audio.mp4"),
                        None,
                        output,
                        codec,
                    )
                    .unwrap(),
            ] {
                let args: Vec<_> = command
                    .args
                    .iter()
                    .map(|arg| arg.to_str().unwrap())
                    .collect();
                assert!(args
                    .windows(2)
                    .any(|pair| pair == ["-c:v", codec.encoder()]));
                assert!(args.windows(2).any(|pair| pair == ["-c:a", "copy"]));
                assert!(args
                    .windows(6)
                    .any(|opts| opts == ["-rc", "vbr", "-cq", cq, "-b:v", "0"]));
            }
        }
        assert_eq!(NvencCodec::default(), NvencCodec::Hevc);
    }

    #[test]
    fn copy_mux_trims_only_audio_and_maps_soft_subtitles() {
        for (dest, sub) in [("out.mp4", "mov_text"), ("out.mkv", "srt")] {
            let command = MediaTools::default()
                .final_mux_copy_with_audio_and_subtitles_command(
                    Path::new("video.mp4"),
                    Path::new("source.mp4"),
                    Some(ClipRange::new(1500, 3500).unwrap()),
                    Some(Path::new("subs.srt")),
                    Some("ko-KR"),
                    Path::new(dest),
                )
                .unwrap();
            let args: Vec<_> = command
                .args
                .iter()
                .map(|arg| arg.to_str().unwrap())
                .collect();
            assert!(args.windows(7).any(|opts| opts
                == [
                    "video.mp4",
                    "-ss",
                    "1.500",
                    "-t",
                    "2.000",
                    "-i",
                    "source.mp4"
                ]));
            for pair in [
                ["-c:v", "copy"],
                ["-c:a", "copy"],
                ["-map", "2:s:0"],
                ["-c:s", sub],
                ["-metadata:s:s:0", "language=kor"],
            ] {
                assert!(args.windows(2).any(|opts| opts == pair));
            }
            assert!(!args
                .iter()
                .any(|arg| matches!(*arg, "-pix_fmt" | "-rc" | "-cq" | "-b:v")));
        }
    }

    #[test]
    fn final_encode_with_audio_and_frame_extract_commands_protect_sources() {
        let tools = MediaTools::default();
        let video = Path::new("processed.mkv");
        let audio = Path::new("source.mp4");
        let dest = Path::new("final.mp4");
        let range = ClipRange::new(1000, 3500).unwrap();

        assert!(tools
            .final_encode_with_audio_command(video, audio, Some(range), audio, NvencCodec::Hevc)
            .is_err());
        assert!(tools
            .final_encode_with_audio_command(video, audio, Some(range), video, NvencCodec::Hevc)
            .is_err());

        let cmd = tools
            .final_encode_with_audio_command(video, audio, Some(range), dest, NvencCodec::Hevc)
            .unwrap();
        let args: Vec<_> = cmd.args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|pair| pair == ["-ss", "1.000"]));
        assert!(args.windows(2).any(|pair| pair == ["-t", "2.500"]));
        assert!(args.windows(2).any(|pair| pair == ["-map", "0:v:0"]));
        assert!(args.windows(2).any(|pair| pair == ["-map", "1:a?"]));
        assert!(args.windows(2).any(|pair| pair == ["-c:v", "hevc_nvenc"]));
        assert!(args.windows(2).any(|pair| pair == ["-pix_fmt", "yuv420p"]));
        assert!(args.windows(2).any(|pair| pair == ["-c:a", "copy"]));

        let frame = tools
            .extract_frame_command(audio, 1250, Path::new("frame.png"))
            .unwrap();
        let frame_args: Vec<_> = frame.args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert!(frame_args.windows(2).any(|pair| pair == ["-ss", "1.250"]));
        assert!(frame_args.windows(2).any(|pair| pair == ["-frames:v", "1"]));
        assert!(tools.extract_frame_command(audio, 0, audio).is_err());

        let wav = Path::new("stt.wav");
        let stt_cmd = tools
            .extract_audio_for_stt_command(audio, Some(range), wav)
            .unwrap();
        let stt_args: Vec<_> = stt_cmd
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(stt_args.windows(2).any(|pair| pair == ["-ss", "1.000"]));
        assert!(stt_args.windows(2).any(|pair| pair == ["-t", "2.500"]));
        assert!(stt_args.windows(2).any(|pair| pair == ["-ac", "1"]));
        assert!(stt_args.windows(2).any(|pair| pair == ["-ar", "16000"]));
        assert!(stt_args
            .windows(2)
            .any(|pair| pair == ["-c:a", "pcm_s16le"]));
        assert!(tools
            .extract_audio_for_stt_command(audio, None, audio)
            .is_err());

        let srt = Path::new("subs.srt");
        let mp4_sub = tools
            .final_encode_with_audio_and_subtitles_command(
                video,
                audio,
                Some(range),
                Some(srt),
                Some("ko"),
                Path::new("out.mp4"),
                NvencCodec::Hevc,
            )
            .unwrap();
        let mp4_args: Vec<_> = mp4_sub
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(mp4_args.windows(2).any(|pair| pair == ["-map", "2:s:0"]));
        assert!(mp4_args.windows(2).any(|pair| pair == ["-c:s", "mov_text"]));
        assert!(mp4_args
            .windows(2)
            .any(|pair| pair == ["-metadata:s:s:0", "language=kor"]));

        let mkv_sub = tools
            .final_encode_with_audio_and_subtitles_command(
                video,
                audio,
                None,
                Some(srt),
                Some("ja"),
                Path::new("out.mkv"),
                NvencCodec::Hevc,
            )
            .unwrap();
        let mkv_args: Vec<_> = mkv_sub
            .args
            .iter()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(mkv_args.windows(2).any(|pair| pair == ["-c:s", "srt"]));
        assert!(mkv_args
            .windows(2)
            .any(|pair| pair == ["-metadata:s:s:0", "language=jpn"]));
        assert!(tools
            .final_encode_with_audio_and_subtitles_command(
                video,
                audio,
                None,
                Some(srt),
                Some("ko"),
                Path::new("out.avi"),
                NvencCodec::Hevc,
            )
            .is_err());
        assert!(tools
            .final_encode_with_audio_and_subtitles_command(
                video,
                audio,
                None,
                Some(srt),
                Some("ko"),
                srt,
                NvencCodec::Hevc,
            )
            .is_err());
    }

    fn version_fixture(name: &str, cases: &[&str]) -> (PathBuf, Vec<PathBuf>) {
        let root =
            std::env::temp_dir().join(format!("hinomo-versions-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let stub = root.join("stub.rs");
        fs::write(
            &stub,
            r#"
fn main() {
    let path = std::env::current_exe().unwrap();
    let tool = path.file_stem().unwrap().to_str().unwrap();
    match path.parent().unwrap().file_name().unwrap().to_str().unwrap() {
        "wrong" => println!("ffmpeg version wrong"),
        "empty" => {},
        "bad-ffmpeg" if tool == "ffmpeg" => println!("ffmpeg versionless 7.0"),
        "bad-ffprobe" if tool == "ffprobe" => println!("ffprobe versionless 7.0"),
        "hang" => {
            println!("{} version hanging", tool);
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
        _ => println!("\n  {} VERSION valid", tool.to_uppercase()),
    }
}
"#,
        )
        .unwrap();
        let result = hinomo_core::background_command("rustc")
            .arg(stub)
            .arg("--out-dir")
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let exe = root.join(format!("stub{}", std::env::consts::EXE_SUFFIX));
        let (ff, fp) = tool_binary_names();
        let paths = cases
            .iter()
            .map(|name| {
                let dir = root.join(name);
                fs::create_dir_all(&dir).unwrap();
                for binary in [ff, fp] {
                    fs::copy(&exe, dir.join(binary)).unwrap();
                }
                dir
            })
            .collect();
        (root, paths)
    }

    #[test]
    fn discovery_rejects_wrong_empty_and_hanging_versions() {
        let (root, paths) = version_fixture("invalid", &["wrong", "empty", "hang", "valid"]);
        let (ff, fp) = tool_binary_names();
        let start = Instant::now();
        let (tools, source, version) =
            MediaTools::discover_in(paths.clone().into_iter(), None, None).unwrap();
        assert_eq!(source, MediaToolsSource::SystemPath);
        assert_eq!(tools.bin_dir(), Some(paths[3].as_path()));
        assert_eq!(version, "FFMPEG VERSION valid");
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(MediaTools::new(paths[3].join(ff), paths[1].join(fp))
            .probe_version()
            .is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_rejects_versionless_for_both_tools() {
        let (root, paths) = version_fixture(
            "versionless",
            &["bad-ffmpeg", "bad-ffprobe", "valid", "probe-only"],
        );
        for invalid in &paths[..2] {
            let candidates = [invalid.clone(), paths[2].clone()];
            let (tools, _, _) =
                MediaTools::discover_in(candidates.into_iter(), None, None).unwrap();
            assert_eq!(tools.bin_dir(), Some(paths[2].as_path()));
        }
        let (ff, fp) = tool_binary_names();
        fs::remove_file(paths[2].join(fp)).unwrap();
        fs::remove_file(paths[3].join(ff)).unwrap();
        let (tools, _, _) =
            MediaTools::discover_in(paths[2..].iter().cloned(), None, None).unwrap();
        assert_eq!(tools.ffmpeg_path(), paths[2].join(ff));
        assert_eq!(tools.ffprobe_path(), paths[3].join(fp));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_skips_broken_path_and_bundled_pairs() {
        let (system, _) = MediaTools::discover(None, None).unwrap();
        let dir = std::env::temp_dir().join(format!("hinomo-fallback-{}", std::process::id()));
        let broken = dir.join("tools/ffmpeg/bin");
        let data = dir.join("data");
        let managed = data.join("tools/ffmpeg/bin");
        fs::create_dir_all(&broken).unwrap();
        fs::create_dir_all(&managed).unwrap();
        let (ff, fp) = tool_binary_names();
        fs::write(broken.join(ff), b"broken").unwrap();
        fs::write(broken.join(fp), b"broken").unwrap();
        let paths = [
            broken.clone(),
            system.ffmpeg_path().parent().unwrap().to_path_buf(),
            system.ffprobe_path().parent().unwrap().to_path_buf(),
        ];
        let (tools, source, _) =
            MediaTools::discover_in(paths.into_iter(), Some(&dir), Some(&data)).unwrap();
        assert_eq!(source, MediaToolsSource::SystemPath);
        assert_eq!(tools.ffmpeg_path(), system.ffmpeg_path());
        assert_eq!(tools.ffprobe_path(), system.ffprobe_path());
        for (source, name) in [(system.ffmpeg_path(), ff), (system.ffprobe_path(), fp)] {
            let source = source.canonicalize().unwrap();
            let target = managed.join(name);
            if fs::hard_link(&source, &target).is_err() {
                fs::copy(source, target).unwrap();
            }
        }
        let (tools, source, _) =
            MediaTools::discover_in([broken].into_iter(), Some(&dir), Some(&data)).unwrap();
        assert_eq!(source, MediaToolsSource::Managed);
        assert_eq!(tools.bin_dir(), Some(managed.as_path()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pair_in_dir_and_bin_dir_detect_local_tools() {
        let dir =
            std::env::temp_dir().join(format!("hinomo-media-discover-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bin = dir.join("tools").join("ffmpeg").join("bin");
        fs::create_dir_all(&bin).unwrap();
        let (ff_name, fp_name) = tool_binary_names();
        fs::write(bin.join(ff_name), b"").unwrap();
        assert!(pair_in_dir(&bin).is_none());
        fs::write(bin.join(fp_name), b"").unwrap();
        let (ff, fp) = pair_in_dir(&bin).unwrap();
        let tools = MediaTools::new(ff, fp);
        assert_eq!(tools.bin_dir(), Some(bin.as_path()));
        assert_eq!(MediaTools::default().bin_dir(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
