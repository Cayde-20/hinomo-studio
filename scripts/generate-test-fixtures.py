"""Generate deterministic, synthetic media fixtures using local FFmpeg."""
import argparse
import hashlib
import json
import subprocess
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Fixture:
    width: int = 1280
    height: int = 720
    fps: int = 30
    tones: tuple = (440,)
    video_filter: str = ""
    black: bool = False
    truncated: bool = False
    seconds: int = 3


def generate(directory, name, fixture, *, force=False):
    filename = name + ".mp4"
    path = directory / filename
    width, height = fixture.width, fixture.height
    source = "color=c=black:" if fixture.black else "testsrc2="
    source_width = width + 640 if name == "1080p_fast_motion" else width
    video = f"{source}size={source_width}x{height}:rate={fixture.fps}:duration={fixture.seconds}"
    args = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y" if force else "-n",
            "-filter_threads", "1", "-f", "lavfi", "-i", video]
    for tone in fixture.tones:
        audio = f"sine=frequency={tone}:sample_rate=48000:duration={fixture.seconds}"
        args.extend(["-f", "lavfi", "-i", audio])
    args.extend(["-map", "0:v:0"])
    for index in range(len(fixture.tones)):
        args.extend(["-map", f"{index + 1}:a:0"])
    if fixture.video_filter:
        args.extend(["-vf", fixture.video_filter])
    args.extend(["-fps_mode", "vfr", "-c:v", "libx264", "-preset", "ultrafast",
                 "-threads:v", "1", "-pix_fmt", "yuv420p", "-flags:v", "+bitexact"])
    if fixture.tones:
        args.extend(["-c:a", "aac", "-ac", "2", "-ar", "48000", "-threads:a", "1",
                     "-flags:a", "+bitexact"])
    args.extend(["-map_metadata", "-1", "-fflags", "+bitexact", "-movflags", "+faststart",
                 filename])
    subprocess.run(["ffmpeg", *args], cwd=directory, check=True)
    if fixture.truncated:
        with path.open("r+b") as stream:
            stream.truncate(path.stat().st_size // 2)
    with path.open("rb") as stream:
        digest = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return {
        "id": name, "filename": filename, "sha256": digest.hexdigest(),
        "width": width, "height": height, "expected_audio_streams": len(fixture.tones),
        "is_corrupted": fixture.truncated, "is_black_screen": fixture.black,
        "duration_seconds": fixture.seconds, "ffmpeg_args": args,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--force", action="store_true", help="Overwrite selected videos and manifest.json")
    parser.add_argument("--include-4k", action="store_true")
    parser.add_argument("--include-long", action="store_true")
    parser.add_argument("--long-seconds", type=int, default=120)
    parser.add_argument("--only", help="Comma-separated fixture IDs or filenames")
    options = parser.parse_args()
    if options.long_seconds <= 0:
        parser.error("--long-seconds must be positive")

    fixtures = {
        "360p_lowres": Fixture(640, 360),
        "720p_standard": Fixture(video_filter="drawbox=x=32:y=32:w=180:h=64:color=white:t=fill"),
        "1080p_fast_motion": Fixture(1920, 1080, 60, video_filter="crop=1920:1080:'mod(n*48,640)':0"),
        "vertical_720x1280": Fixture(720, 1280),
        "vfr_variable_fps": Fixture(video_filter="select='lt(n,30)+not(mod(n,2))'"),
        "no_audio": Fixture(tones=()),
        "multi_audio": Fixture(tones=(440, 880)),
        "corrupted_truncated": Fixture(truncated=True),
        "black_screen": Fixture(black=True),
        "unicode_한글_日本語": Fixture(),
    }
    selected = set(fixtures)
    fixtures["4k_2160p"] = Fixture(3840, 2160)
    fixtures["long_duration"] = Fixture(seconds=options.long_seconds)
    if options.include_4k:
        selected.add("4k_2160p")
    if options.include_long:
        selected.add("long_duration")
    if options.only is not None:
        selected = {name.strip().removesuffix(".mp4") for name in options.only.split(",")}
        unknown = selected - fixtures.keys()
        if unknown:
            parser.error(f"Unknown fixtures: {sorted(unknown)}")

    directory = options.output_dir.resolve()
    manifest_path = directory / "manifest.json"
    targets = [directory / f"{name}.mp4" for name in fixtures if name in selected]
    if not options.force:
        conflicts = [p.name for p in [*targets, manifest_path] if p.exists() or p.is_symlink()]
        if conflicts:
            parser.error(f"Output files already exist: {', '.join(conflicts)}. Use --force to overwrite.")
    directory.mkdir(parents=True, exist_ok=True)
    manifest = [generate(directory, name, fixture, force=options.force) for name, fixture in fixtures.items()
                if name in selected]
    with manifest_path.open("w" if options.force else "x", encoding="utf-8", newline="\n") as stream:
        json.dump(manifest, stream, ensure_ascii=False, indent=2)
        stream.write("\n")


if __name__ == "__main__":
    main()
