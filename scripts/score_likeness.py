#!/usr/bin/env python3
"""Objective audio likeness scorer for Project Harp's MP3-to-MIDI-to-MP3 pipeline.

Aligns a reference track and a generated track by onset/downbeat cross-correlation,
then prints a JSON score (0-100%) with:
  - chroma_score   (50% weight): frame-wise cosine similarity of CQT chromagrams
  - rhythm_score   (30% weight): Pearson correlation of onset strength envelopes
  - dynamics_score (20% weight): Pearson correlation of RMS loudness contours
  - overall_score  (weighted sum)

Usage:
  python scripts/score_likeness.py <reference.mp3> <generated.mp3> [--sections]
"""

from __future__ import annotations

import argparse
import json
import sys
import warnings

import librosa
import numpy as np


def safe_pearson(a: np.ndarray, b: np.ndarray) -> float:
    """Return Pearson correlation clamped to [0.0, 1.0], safe against constant arrays."""
    if len(a) < 2 or len(b) < 2:
        return 0.0
    a_c = a - np.mean(a)
    b_c = b - np.mean(b)
    denom = float(np.linalg.norm(a_c) * np.linalg.norm(b_c))
    if denom <= 1e-12:
        return 0.0
    r = float(np.dot(a_c, b_c) / denom)
    if not np.isfinite(r):
        return 0.0
    return float(np.clip(r, 0.0, 1.0))


def align_by_onset(
    y_ref: np.ndarray,
    y_gen: np.ndarray,
    sr: int,
    max_lag_sec: float = 5.0,
    align_hop: int = 256,
) -> tuple[np.ndarray, np.ndarray, float]:
    """Align y_gen to y_ref by maximizing onset-strength envelope correlation.

    Returns (y_ref_aligned, y_gen_aligned, offset_sec) where positive offset_sec
    means y_gen was trimmed at the start (y_gen started later than y_ref), and
    negative offset_sec means y_ref was trimmed at the start.
    """
    o_ref = librosa.onset.onset_strength(y=y_ref, sr=sr, hop_length=align_hop)
    o_gen = librosa.onset.onset_strength(y=y_gen, sr=sr, hop_length=align_hop)

    max_lag_frames = int(round(max_lag_sec * sr / align_hop))
    max_lag_frames = min(max_lag_frames, max(0, min(len(o_ref), len(o_gen)) // 4))

    best_lag = 0
    best_corr = -1.0
    for lag in range(-max_lag_frames, max_lag_frames + 1):
        if lag >= 0:
            a = o_ref
            b = o_gen[lag:]
        else:
            a = o_ref[-lag:]
            b = o_gen
        n = min(len(a), len(b))
        if n < 16:
            continue
        r = safe_pearson(a[:n], b[:n])
        if r > best_corr:
            best_corr = r
            best_lag = lag

    shift_samples = best_lag * align_hop
    if shift_samples >= 0:
        y_ref_al = y_ref
        y_gen_al = y_gen[shift_samples:]
    else:
        y_ref_al = y_ref[-shift_samples:]
        y_gen_al = y_gen

    n_samples = min(len(y_ref_al), len(y_gen_al))
    return y_ref_al[:n_samples], y_gen_al[:n_samples], shift_samples / float(sr)


def compute_scores(
    ref_path: str,
    gen_path: str,
    sr: int = 22050,
    hop_length: int = 512,
    print_sections: bool = False,
) -> dict[str, float]:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        y_ref, _ = librosa.load(ref_path, sr=sr, mono=True)
        y_gen, _ = librosa.load(gen_path, sr=sr, mono=True)

    y_ref, y_gen, offset_sec = align_by_onset(y_ref, y_gen, sr=sr)

    # 1. Chroma similarity (50% weight): cosine similarity of CQT chromagrams
    c_ref = librosa.feature.chroma_cqt(y=y_ref, sr=sr, hop_length=hop_length)
    c_gen = librosa.feature.chroma_cqt(y=y_gen, sr=sr, hop_length=hop_length)

    # 2. Rhythm correlation (30% weight): onset strength envelope correlation
    o_ref = librosa.onset.onset_strength(y=y_ref, sr=sr, hop_length=hop_length)
    o_gen = librosa.onset.onset_strength(y=y_gen, sr=sr, hop_length=hop_length)

    # 3. Dynamics correlation (20% weight): RMS loudness contour correlation
    rms_ref = librosa.feature.rms(y=y_ref, frame_length=2048, hop_length=hop_length)[0]
    rms_gen = librosa.feature.rms(y=y_gen, frame_length=2048, hop_length=hop_length)[0]

    n_frames = min(
        c_ref.shape[1],
        c_gen.shape[1],
        len(o_ref),
        len(o_gen),
        len(rms_ref),
        len(rms_gen),
    )
    c_ref = c_ref[:, :n_frames]
    c_gen = c_gen[:, :n_frames]
    o_ref = o_ref[:n_frames]
    o_gen = o_gen[:n_frames]
    rms_ref = rms_ref[:n_frames]
    rms_gen = rms_gen[:n_frames]

    # Active mask: exclude trailing/leading frames where BOTH tracks are silent
    active = (rms_ref > 1e-4) | (rms_gen > 1e-4)
    if not np.any(active):
        active = np.ones(n_frames, dtype=bool)

    dot = np.sum(c_ref * c_gen, axis=0)
    norms = np.linalg.norm(c_ref, axis=0) * np.linalg.norm(c_gen, axis=0)
    cos = np.where(norms > 1e-8, dot / np.maximum(norms, 1e-8), 0.0)
    cos = np.clip(cos, 0.0, 1.0)
    # Frames where reference has sound but generated is silent score 0.0
    ref_only_silent_gen = (rms_ref > 5e-4) & (rms_gen <= 1e-4)
    cos = np.where(ref_only_silent_gen, 0.0, cos)

    chroma_score = float(np.mean(cos[active]) * 100.0)
    rhythm_score = float(safe_pearson(o_ref, o_gen) * 100.0)
    dynamics_score = float(safe_pearson(rms_ref, rms_gen) * 100.0)
    overall_score = 0.50 * chroma_score + 0.30 * rhythm_score + 0.20 * dynamics_score

    if print_sections:
        frames_per_sec = sr / float(hop_length)
        win_sec = 15.0
        total_sec = n_frames / frames_per_sec
        print(
            f"[sections] aligned_duration={total_sec:.1f}s offset={offset_sec:+.3f}s",
            file=sys.stderr,
        )
        t0 = 0.0
        while t0 < total_sec - 1.0:
            t1 = min(total_sec, t0 + win_sec)
            i0 = int(round(t0 * frames_per_sec))
            i1 = min(n_frames, int(round(t1 * frames_per_sec)))
            if i1 <= i0 + 2:
                break
            act_w = active[i0:i1]
            c_w = float(np.mean(cos[i0:i1][act_w]) * 100.0) if np.any(act_w) else 0.0
            r_w = float(safe_pearson(o_ref[i0:i1], o_gen[i0:i1]) * 100.0)
            d_w = float(safe_pearson(rms_ref[i0:i1], rms_gen[i0:i1]) * 100.0)
            ov_w = 0.50 * c_w + 0.30 * r_w + 0.20 * d_w
            print(
                f"  {t0:5.1f}-{t1:5.1f}s | chroma={c_w:5.1f}% rhythm={r_w:5.1f}% dyn={d_w:5.1f}% overall={ov_w:5.1f}% "
                f"| rms_ref={np.mean(rms_ref[i0:i1]):.4f} rms_gen={np.mean(rms_gen[i0:i1]):.4f}",
                file=sys.stderr,
            )
            t0 += win_sec

    return {
        "chroma_score": round(chroma_score, 2),
        "rhythm_score": round(rhythm_score, 2),
        "dynamics_score": round(dynamics_score, 2),
        "overall_score": round(overall_score, 2),
        "alignment_offset_sec": round(offset_sec, 4),
    }


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Compute objective musical likeness score (0-100%) between two audio files."
    )
    parser.add_argument("reference", help="Path to reference audio (e.g., test-track.mp3)")
    parser.add_argument("generated", help="Path to generated audio (e.g., generated.mp3)")
    parser.add_argument(
        "--sections",
        action="store_true",
        help="Print 15-second section diagnostics to stderr",
    )
    args = parser.parse_args()

    result = compute_scores(
        args.reference,
        args.generated,
        print_sections=args.sections,
    )
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
