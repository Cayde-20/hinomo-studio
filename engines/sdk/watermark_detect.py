"""RGB frame detectors. Dry fixtures are {frame_index: [{box: xywh, text: str}]}.
Text patterns are case-insensitive substrings, or regular expressions prefixed with re:.
"""

import math
import os
import re
from dataclasses import dataclass
from importlib.util import find_spec
from pathlib import Path


class EngineFailure(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


def require(condition, field):
    if not condition:
        raise EngineFailure("INVALID_INPUT", f"invalid {field}")


def number(value):
    return type(value) in (int, float) and -1e308 <= value <= 1e308


def normalize_box(box, *, clamp=False):
    require(isinstance(box, (list, tuple)) and len(box) == 4 and all(map(number, box)), "xywh")
    x, y, w, h = box
    if not clamp:
        require(min(x, y) >= 0 and max(x + w, y + h) <= 1, "normalized bounds")
    x1, y1 = max(0, x), max(0, y)
    x2, y2 = min(1, x + w), min(1, y + h)
    require(x2 > x1 and y2 > y1, "box area")
    return x1, y1, x2 - x1, y2 - y1


def regions(raw):
    require(isinstance(raw, list), "regions")
    return [normalize_box(box) for box in raw]


def _patterns(values):
    try:
        return [re.compile(v[3:] if v.startswith("re:") else re.escape(v), re.I) for v in values]
    except (re.error, OverflowError) as exc:
        raise EngineFailure("INVALID_INPUT", "invalid text expression") from exc


@dataclass(frozen=True)
class Detection:
    box: tuple
    text: str = ""
    visual: bool = False


def _fixtures(raw):
    require(isinstance(raw, (list, dict)), "dry_run_detections")
    result = {}
    items = raw.items() if isinstance(raw, dict) else enumerate(raw)
    for index, rows in items:
        if isinstance(rows, dict):
            index = rows.get("frame", rows.get("frame_index", index))
            rows = rows.get("detections", [rows])
        require(type(index) in (int, str) and re.fullmatch(r"[0-9]{1,18}", str(index)), "frame")
        require(isinstance(rows, list), "detections")
        frame = result.setdefault(int(index), [])
        for row in rows:
            if isinstance(row, dict):
                box, text = row.get("box", row.get("bbox")), row.get("text", "")
            else:
                box, text = row, ""
            require(isinstance(text, str), "text")
            frame.append(Detection(normalize_box(box, clamp=True), text))
    return result


DEFAULT_MODEL = "microsoft/Florence-2-base"
DEFAULT_REVISION = "5ca5edf5bd017b9919c05d08aebef5e4c7ac3bac"


def parse_auto_detect(raw, *, has_manual_mask=False):
    require(isinstance(raw, dict) and type(raw.get("enabled")) is bool, "auto_detect.enabled")
    cfg = dict(enabled=raw["enabled"], backend="auto", prompts=[], target_texts=[], preserve_texts=[],
               sample_interval_frames=5, keep_zone_overlap_threshold=0.15, padding_px=0,
               dilate_px=0, max_track_distance=0.25, min_iou=0.1, model_id=DEFAULT_MODEL,
               dry_run_detections={})
    require(raw.keys() <= cfg.keys(), "auto_detect fields")
    cfg.update(raw)
    require(cfg["backend"] in ("auto", "florence2", "ocr", "dry_run"), "backend")
    require(isinstance(cfg["model_id"], str) and cfg["model_id"].strip(), "model_id")
    for key in ("prompts", "target_texts", "preserve_texts"):
        require(isinstance(cfg[key], list) and all(isinstance(s, str) and s.strip() and s.strip() != "re:"
                                                for s in cfg[key]), key)
    if cfg["enabled"] and cfg["backend"] in ("auto", "florence2") and not has_manual_mask:
        require(cfg["target_texts"] or cfg["prompts"], "auto_detect requires target_texts or prompts without a manual mask")
    if cfg["backend"] == "ocr" and not cfg["target_texts"]:
        raise EngineFailure("INVALID_INPUT", "OCR requires explicit target_texts; visual prompts are unsupported")
    for key in ("target_texts", "preserve_texts"):
        cfg[key] = _patterns(cfg[key])
    for key in ("sample_interval_frames", "padding_px", "dilate_px"):
        require(type(cfg[key]) is int and cfg[key] >= int(key == "sample_interval_frames"), key)
    for key in ("keep_zone_overlap_threshold", "max_track_distance", "min_iou"):
        require(number(cfg[key]) and 0 <= cfg[key] <= 1, key)
    cfg["dry_run_detections"] = _fixtures(cfg["dry_run_detections"])
    return cfg


def intersection(a, b):
    return math.prod(max(0, min(a[i] + a[i+2], b[i] + b[i+2]) - max(a[i], b[i]))
                     for i in (0, 1))


def _allow_expansion(box, zones, threshold):
    for zone in zones:
        area = intersection(box, zone)
        if area > 0 and area >= threshold * box[2] * box[3]:
            return False
    return True


def select(detections, cfg, zones):
    targets = cfg["target_texts"]
    keep = [d.box for d in detections if any(p.search(d.text) for p in cfg["preserve_texts"])]
    selected = [d for d in detections if d.box not in keep
                and (d.visual or any(p.search(d.text) for p in targets)
                     or (not targets and cfg["backend"] == "dry_run"))]
    return selected, [Detection(box) for box in keep]


def interpolate(left, right, fraction, cfg):
    if fraction == 0:
        return left
    if fraction == 1:
        return right
    candidates = []
    for i, a in enumerate(left):
        for j, b in enumerate(right):
            x, y = a.box, b.box
            overlap = intersection(x, y)
            union = x[2]*x[3] + y[2]*y[3] - overlap
            iou = overlap / union if union else 0
            distance = math.hypot(*(x[k]-y[k] + (x[k+2]-y[k+2])/2 for k in (0, 1)))
            if (iou > 0 and iou >= cfg["min_iou"]) or distance <= cfg["max_track_distance"]:
                candidates.append((a.text.casefold() != b.text.casefold(), -iou, distance, i, j))
    matched, used = set(), set()
    result = []
    for _, _, _, i, j in sorted(candidates):
        if i in matched or j in used:
            continue
        matched.add(i)
        used.add(j)
        box = tuple(a + fraction * (b-a) for a, b in zip(left[i].box, right[j].box))
        result.append(Detection(box, left[i].text))
    return result


def render_mask(width, height, static, dynamic, zones, cfg, dilation=0, preserved=()):
    import numpy as np

    mask = np.zeros((height, width), dtype=np.uint8)

    def paint(box, pad, value):
        x, y, w, h = box
        x1, y1 = math.floor(x*width), math.floor(y*height)
        x2, y2 = math.ceil((x+w)*width), math.ceil((y+h)*height)
        mask[max(0, y1-pad):min(height, y2+pad), max(0, x1-pad):min(width, x2+pad)] = value

    for box in static:
        paint(box, dilation, 255)
    for detection in dynamic:
        pad = dilation + cfg["padding_px"] + cfg["dilate_px"]
        if not _allow_expansion(detection.box, zones, cfg["keep_zone_overlap_threshold"]):
            pad = 0
        paint(detection.box, pad, 255)
    for box in zones:
        paint(box, 0, 0)
    for detection in preserved:
        paint(detection.box, 0, 0)
    return mask


def _pixels(points, text, width, height):
    xs, ys = points[::2], points[1::2]
    x, y = max(0, min(xs)), max(0, min(ys))
    w, h = min(width, max(xs)) - x, min(height, max(ys)) - y
    if w > 0 and h > 0:
        yield Detection((x/width, y/height, w/width, h/height), text)


def _ocr(offline):
    try:
        from rapidocr_onnxruntime import RapidOCR
        reader = RapidOCR()

        def read(rgb):
            return reader(rgb[:, :, ::-1].copy())[0]
    except OSError as exc:
        raise EngineFailure("MODEL_MISSING", "RapidOCR weights unavailable") from exc
    except ImportError:
        if offline and find_spec("easyocr") is not None:
            base = os.getenv("EASYOCR_MODULE_PATH") or os.getenv("MODULE_PATH") or Path.home() / ".EasyOCR"
            weights = Path(base) / "model"
            if not all((weights / name).is_file() for name in ("craft_mlt_25k.pth", "english_g2.pth")):
                raise EngineFailure("MODEL_MISSING", "EasyOCR weights unavailable")
        try:
            import easyocr
            reader = easyocr.Reader(["en"], download_enabled=not offline)
            read = reader.readtext
        except ImportError as exc:
            raise EngineFailure("UNSUPPORTED", "OCR dependencies unavailable") from exc
        except OSError as exc:
            raise EngineFailure("MODEL_MISSING", "OCR weights unavailable") from exc

    def detect(index, rgb):
        h, w = rgb.shape[:2]
        return [d for quad, text, _ in read(rgb) or []
                for d in _pixels([float(v) for pt in quad for v in pt], text, w, h)]
    return detect


def _florence(cfg, offline):
    model_id = cfg["model_id"]
    revision = DEFAULT_REVISION if model_id == DEFAULT_MODEL else None
    if offline and not Path(model_id).is_dir():
        try:
            from huggingface_hub import snapshot_download
            model_id = snapshot_download(model_id, revision=revision, local_files_only=True)
        except (ImportError, OSError, ValueError) as exc:
            raise EngineFailure("MODEL_MISSING", "Florence-2 not cached") from exc
    if offline and not any(f.is_file() and f.stat().st_size for f in Path(model_id).glob("*.safetensors")):
        raise EngineFailure("MODEL_MISSING", "Florence-2 weights missing")
    try:
        import torch
        from PIL import Image
        from transformers import AutoModelForCausalLM, AutoProcessor
        options = dict(local_files_only=offline, trust_remote_code=revision is not None, revision=revision)
        processor = AutoProcessor.from_pretrained(model_id, **options)
        device = "cuda" if torch.cuda.is_available() else "cpu"
        model = AutoModelForCausalLM.from_pretrained(
            model_id, use_safetensors=True, attn_implementation="eager", **options
        ).eval().to(device)
    except OSError as exc:
        raise EngineFailure("MODEL_MISSING", "Florence-2 files unavailable") from exc
    except (ImportError, ValueError) as exc:
        raise EngineFailure("UNSUPPORTED", "Florence-2 dependencies or model unsupported") from exc

    @torch.inference_mode()
    def detect(index, rgb):
        image = Image.fromarray(rgb)
        tasks = [("<CAPTION_TO_PHRASE_GROUNDING>", s) for s in cfg["prompts"]]
        if not tasks or cfg["target_texts"] or cfg["preserve_texts"]:
            tasks.append(("<OCR_WITH_REGION>", ""))
        result = []
        for task, prompt in tasks:
            inputs = processor(text=task+prompt, images=image, return_tensors="pt").to(device)
            ids = model.generate(**inputs, max_new_tokens=1024, do_sample=False, num_beams=3)
            text = processor.batch_decode(ids, skip_special_tokens=False)[0]
            data = processor.post_process_generation(text, task=task, image_size=image.size)[task]
            for points, label in zip(data.get("quad_boxes", data.get("bboxes", [])), data["labels"]):
                result.extend(Detection(d.box, d.text, bool(prompt))
                              for d in _pixels(points, label, *image.size))
        return result
    return detect


def make_detector(cfg, *, private_mode, allow_download):
    if not cfg["enabled"] or cfg["backend"] == "dry_run":
        return lambda index, rgb: cfg["dry_run_detections"].get(index, []) if cfg["enabled"] else []
    offline = private_mode or not allow_download
    if cfg["backend"] != "ocr":
        try:
            return _florence(cfg, offline)
        except EngineFailure as failure:
            if cfg["backend"] != "auto" or (cfg["prompts"] and not cfg["target_texts"]):
                raise
            try:
                return _ocr(offline)
            except EngineFailure as fallback:
                if failure.code == "MODEL_MISSING" and fallback.code == "UNSUPPORTED":
                    raise failure
                raise
    return _ocr(offline)
