"""Verify native recording pixels/timing/audio, independently decoding its actual files."""
import json
import math
from fractions import Fraction
from pathlib import Path
import subprocess
import sys

import numpy as np
from PIL import Image

root = Path(sys.argv[1]).resolve()
evidence = json.loads((root / "results.json").read_text(encoding="utf-8-sig"))
checks = []


def check(ok, name, value=None):
    checks.append({"name": name, "passed": bool(ok), "evidence": value})
    if not ok:
        raise AssertionError(f"{name}: {value}")


# Capture-excluded countdown uses the same final executable's in-process GDI renderer.
# These frames are explicitly render evidence, never represented as desktop captures.
if evidence.get("countdown_frames"):
    samples=[np.asarray(Image.open(p).convert("RGB")) for p in evidence["countdown_frames"]]
    check(all(((a[:,:,2]>180)&(a[:,:,0]<100)&(a[:,:,1]<180)).sum()>100 for a in samples),"Countdown native renders contain blue digits and ring")
    check(all(((a[:,:,:3]>240).all(axis=2)).sum()>1000 for a in samples),"Countdown native renders contain the white countdown surface")
    check(len({a.tobytes() for a in samples})>4,"Countdown native renders change across the animation")


def probe(path):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", str(path)
    ]))


def decode(path):
    metadata = probe(path)
    video = next(stream for stream in metadata["streams"] if stream["codec_type"] == "video")
    width, height = video["width"], video["height"]
    raw = subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", str(path), "-an", "-fps_mode", "passthrough",
        "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1"
    ])
    frames = np.frombuffer(raw, dtype=np.uint8).reshape(-1, height, width, 3)
    return frames, metadata


def resized(array, size, mask=False):
    if (array.shape[1], array.shape[0]) == size:
        return array
    return np.asarray(Image.fromarray(array).resize(size, Image.Resampling.NEAREST if mask else Image.Resampling.BILINEAR))


def pixelated(array, mark):
    result = array.copy()
    a, b = mark["points"][0], mark["points"][-1]
    left, right = sorted([a[0], b[0]])
    top, bottom = sorted([a[1], b[1]])
    block = max(8, min(64, mark.get("width", 3) * 4))
    for y in range(top, bottom, block):
        for x in range(left, right, block):
            tile = array[y:min(y + block, bottom), x:min(x + block, right)]
            result[y:min(y + block, bottom), x:min(x + block, right)] = tile.mean(axis=(0, 1)).astype(np.uint8)
    return result


try:
    check(evidence["status"] == "passed", "Native UI acceptance completed")
    check(evidence.get("fixture_visible") is True, "Controlled fixture was visible and uncovered")
    clip = evidence["clip"]
    source_path = Path(clip["directory"]) / "source.mp4"
    original, metadata = decode(source_path)
    source_video = next(stream for stream in metadata["streams"] if stream["codec_type"] == "video")
    check(source_video["codec_name"] == "h264", "Source uses H.264")
    check(original.shape == (clip["frames"], clip["height"], clip["width"], 3), "Source frame count and dimensions match recording", list(original.shape))
    check(Fraction(source_video["avg_frame_rate"]) == 15, "Source is 15 fps")
    check(bool([stream for stream in metadata["streams"] if stream["codec_type"] == "audio"]) == clip["audio"], "Source audio presence follows chosen toggles")
    if clip["audio"]:
        audio = next(stream for stream in metadata["streams"] if stream["codec_type"] == "audio")
        check(audio["codec_name"] == "aac" and audio["sample_rate"] == "48000" and audio["channels"] == 2, "Source audio is stereo 48 kHz AAC")
        wave = (Path(clip["directory"]) / "sound.wav").read_bytes()
        check(wave[:4] == b"RIFF" and wave[8:12] == b"WAVE", "Preview uses a finalized WAV")
        check(len(wave) - 44 == clip["frames"] * 3200 * 4, "Audio excludes pauses and spans the video exactly", len(wave) - 44)
        real_audio = evidence["resources"][1]["diagnostics"]["audio"]["sources"]
        expected_sources = 2 if evidence["audio_mode"] == "both" else 1
        check(len(real_audio) == expected_sources and all(source["device_frames"] > 0 for source in real_audio), "Selected actual WASAPI endpoints delivered packets", real_audio)
    clean_strip=original[:,int(clip["height"]*.72):,int(clip["width"]*.98):].astype(np.int16)
    error=np.abs(clean_strip-np.array([242,247,252])).mean(axis=(1,2,3))
    check(float(error.max())<4,"Controlled fixture background stays clear of external overlays",float(error.max()))
    check(float(np.abs(original[0].astype(np.int16) - original[-1].astype(np.int16)).mean()) > 0.02, "Real moving content was recorded")

    for kind in ("gif", "mp4"):
        path = root / f"export.{kind}"
        if not path.exists():
            continue
        state = evidence.get(f"{kind}_export_state", evidence["final"])
        trim_start, trim_end = state["trim"]
        fps = 15 if kind == "gif" else 10 if f"{kind}_export_state" in evidence else 15
        requested_width = 960 if kind == "gif" else 640 if f"{kind}_export_state" in evidence else clip["width"]
        width = min(requested_width, clip["width"]) // 2 * 2
        height = max(2, (clip["height"] * width // clip["width"]) // 2 * 2)
        count = math.ceil((trim_end - trim_start + 1) * fps / 15)
        actual, exported_meta = decode(path)
        check(actual.shape == (count, height, width, 3), f"{kind}: actual exported size/frame count honors trim and parameters", list(actual.shape))
        if kind == "gif":
            with Image.open(path) as image:
                delay = 0
                for index in range(image.n_frames):
                    image.seek(index)
                    delay += image.info.get("duration", 0)
                check(abs(delay - count * 1000 / fps) < 10.01, "GIF centisecond timing does not accelerate playback", {"actual_ms": delay, "expected_ms": count * 1000 / fps})
            check(not any(stream["codec_type"] == "audio" for stream in exported_meta["streams"]), "GIF is silent")
        else:
            video = next(stream for stream in exported_meta["streams"] if stream["codec_type"] == "video")
            check(Fraction(video["avg_frame_rate"]) == fps, "MP4 frame-rate parameter is applied")
            if clip["audio"]:
                samples = np.frombuffer(subprocess.check_output(["ffmpeg", "-v", "error", "-i", str(path), "-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]), dtype="<f4")
                rms = float(np.sqrt(np.mean(samples.astype(np.float64) ** 2)))
                check(rms > 0.001, "MP4 keeps the real system-loopback test tone", rms)

        outside_errors, mosaic_errors, mosaic_signal = [], [], []
        red_frames, expected_red = [], []
        for index, frame in enumerate(actual):
            source_index = min(trim_start + index * 15 // fps, trim_end)
            source = original[source_index]
            active = [mark for mark in state["marks"] if mark["range"][0] <= source_index <= mark["range"][1]]
            mask = np.ones((clip["height"], clip["width"]), dtype=np.uint8) * 255
            expected = source.copy()
            for mark in active:
                points = np.asarray(mark["points"])
                left, top = points.min(axis=0) - 24
                right, bottom = points.max(axis=0) + 25
                mask[max(0, top):min(clip["height"], bottom), max(0, left):min(clip["width"], right)] = 0
                if mark["mosaic"]:
                    expected = pixelated(expected, mark)
            mask = resized(mask, (width, height), True) > 0
            reference = resized(source, (width, height))
            error = np.abs(frame.astype(np.int16) - reference.astype(np.int16))
            outside_errors.append(float(error[mask].mean()))
            # With no arrow active, the full expected picture is independently
            # reconstructed using the fixed mosaic rectangle.
            if active and all(mark["mosaic"] for mark in active):
                target = resized(expected, (width, height))
                mosaic_errors.append(float(np.abs(frame.astype(np.int16) - target.astype(np.int16)).mean()))
                mosaic_signal.append(float(np.abs(reference.astype(np.int16) - target.astype(np.int16)).mean()))
            red = (frame[:, :, 0] > 150) & (frame[:, :, 1] < 90) & (frame[:, :, 2] < 90)
            if int(red.sum()) > 60:
                red_frames.append(index)
            if any(not mark["mosaic"] and not mark["text"] and mark["range"][0] == mark["range"][1] == source_index for mark in active):
                expected_red.append(index)
        check(max(outside_errors) < 8, f"{kind}: decoded rows/colors stay intact outside annotations", {"max_mean_rgb_error": max(outside_errors)})
        check(red_frames == expected_red, f"{kind}: single-frame arrow appears only on the matching sampled frame", {"actual": red_frames, "expected": expected_red})
        check(mosaic_errors and max(mosaic_errors) < 8 and max(mosaic_signal) > 0.05, f"{kind}: fixed mosaic matches its independent pixel reference", {"max_mean_error": max(mosaic_errors, default=0), "effect": max(mosaic_signal, default=0)})
        saved = root / f"saved.{kind}"
        check(saved.exists() and saved.stat().st_size > 100, f"{kind}: native save produced a media file")
        check(decode(saved)[0].shape == actual.shape, f"{kind}: copied and saved media use the same parameters")

    output = {"status": "passed", "checks": checks, "limits": ["Actual WASAPI microphone packets are verified; human speech intelligibility and physical monitoring are not asserted."]}
except Exception as error:
    output = {"status": "failed", "checks": checks, "error": str(error)}
    raise
finally:
    (root / "media-analysis.json").write_text(json.dumps(output, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(output, ensure_ascii=False, indent=2))
