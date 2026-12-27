//! Pure-Rust audio analysis for Song Import:
//! - `stratum-dsp` BPM, Musical Key, and Downbeat Grid analysis (via `analyze_file`)
//! - Onset-envelope autocorrelation BPM fallback (60–180 BPM)
//! - YIN pitch tracking + note segmentation for melodic stem-to-MIDI transcription
//!
//! Pure Rust — compiles identically on desktop and mobile.

use crate::audio::clips::load_wav_mono;
use serde::{Deserialize, Serialize};
use std::path::Path;
use stratum_dsp::{analyze_audio, AnalysisConfig, Key};

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SongAnalysisResult {
    pub bpm: f32,
    pub bpm_confidence: f32,
    pub key: Option<String>,
    pub first_downbeat_sec: f64,
    pub downbeats: Vec<f64>,
}

/// Converts a `stratum_dsp::Key` into a beginner-friendly label such as
/// `"A Minor"`, `"C Major"`, or `"F# Minor"`.
pub fn format_key_friendly(key: Key) -> String {
    match key {
        Key::Major(pc) => format!("{} Major", NOTE_NAMES[(pc as usize) % 12]),
        Key::Minor(pc) => format!("{} Minor", NOTE_NAMES[(pc as usize) % 12]),
    }
}

/// Decodes an audio file (`.wav`, `.flac`, `.ogg`) via `clips::load_wav_mono`
/// and runs `stratum-dsp` to detect BPM, confidence, musical key, and downbeat timestamps.
pub fn analyze_audio_file(path: &Path) -> Result<SongAnalysisResult, String> {
    if !path.is_file() {
        return Err(format!("Audio file not found: {}", path.display()));
    }

    let (samples, sample_rate) = load_wav_mono(path)?;
    if samples.is_empty() {
        return Err(format!("Audio file is empty: {}", path.display()));
    }
    let config = AnalysisConfig::default();
    let result = analyze_audio(&samples, sample_rate, &config)
        .map_err(|e| format!("Audio analysis failed for {}: {e}", path.display()))?;

    let downbeats: Vec<f64> = result
        .beat_grid
        .downbeats
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0)
        .map(|t| t as f64)
        .collect();

    let first_downbeat_sec = downbeats.first().copied().unwrap_or(0.0);
    let bpm = if result.bpm.is_finite() && result.bpm > 0.0 {
        result.bpm
    } else {
        0.0
    };
    let bpm_confidence = if result.confidence.bpm_confidence.is_finite() {
        result.confidence.bpm_confidence.clamp(0.0, 1.0)
    } else {
        0.0
    };

    Ok(SongAnalysisResult {
        bpm,
        bpm_confidence,
        key: result.key.map(format_key_friendly),
        first_downbeat_sec,
        downbeats,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedNote {
    pub pitch: u8,
    pub start_beat: f64,
    pub duration_beats: f64,
    pub velocity: u8,
    pub label: String,
}

pub fn midi_to_label(midi: u8) -> String {
    let name = NOTE_NAMES[(midi % 12) as usize];
    let octave = (midi as i32 / 12) - 1;
    format!("{name}{octave}")
}

fn freq_to_midi(freq_hz: f32) -> f32 {
    69.0 + 12.0 * (freq_hz / 440.0).log2()
}

fn midi_to_freq(midi: u8) -> f32 {
    440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0)
}

/// Estimates song tempo (BPM) from mono audio samples using a 512-sample onset
/// energy novelty curve and normalized autocorrelation over 60–180 BPM.
pub fn detect_bpm(samples: &[f32], sample_rate: u32) -> f32 {
    if samples.len() < 4096 || sample_rate < 8_000 {
        return 120.0;
    }

    // Analyze up to 90 seconds from the middle/beginning of the track for speed.
    let max_samples = (sample_rate as usize) * 90;
    let slice = if samples.len() > max_samples {
        let start = (samples.len() - max_samples) / 4;
        &samples[start..start + max_samples]
    } else {
        samples
    };

    let hop: usize = 512;
    let win: usize = 1024;
    if slice.len() < win + hop * 8 {
        return 120.0;
    }

    let num_frames = (slice.len() - win) / hop;
    let mut energies = Vec::with_capacity(num_frames);
    for i in 0..num_frames {
        let start = i * hop;
        let mut sum_sq = 0.0f32;
        for &s in &slice[start..start + win] {
            sum_sq += s * s;
        }
        let rms = (sum_sq / win as f32).sqrt();
        // Log-compressed amplitude emphasizes rhythmic transients cleanly.
        energies.push((1.0 + 100.0 * rms).ln());
    }

    // Half-wave rectified first difference = onset novelty curve.
    let mut novelty = Vec::with_capacity(num_frames);
    novelty.push(0.0f32);
    for i in 1..num_frames {
        let diff = energies[i] - energies[i - 1];
        novelty.push(diff.max(0.0));
    }

    // Subtract mean so autocorrelation measures periodicity rather than DC offset.
    let mean = novelty.iter().sum::<f32>() / novelty.len() as f32;
    let mut energy_sum = 0.0f32;
    for v in &mut novelty {
        *v -= mean;
        energy_sum += *v * *v;
    }
    if energy_sum < 1e-6 {
        return 120.0;
    }

    let frame_rate = sample_rate as f32 / hop as f32;
    let min_lag = ((60.0 * frame_rate) / 185.0).floor().max(2.0) as usize;
    let max_lag = ((60.0 * frame_rate) / 58.0)
        .ceil()
        .min((novelty.len() / 2) as f32) as usize;

    if max_lag <= min_lag + 2 {
        return 120.0;
    }

    let mut corr = vec![0.0f32; max_lag + 1];
    for lag in min_lag..=max_lag {
        let n = novelty.len() - lag;
        let mut sum = 0.0f32;
        for i in 0..n {
            sum += novelty[i] * novelty[i + lag];
        }
        corr[lag] = sum / (n as f32);
    }

    // Score each lag with harmonic reinforcement (2x lag = half tempo, 0.5x lag = double tempo)
    // and a gentle perceptual prior centered around ~115 BPM so we avoid half/double-time traps.
    let mut best_lag = min_lag;
    let mut best_score = f32::NEG_INFINITY;
    for lag in min_lag..=max_lag {
        let bpm = 60.0 * frame_rate / lag as f32;
        let mut score = corr[lag];
        if lag * 2 <= max_lag {
            score += 0.35 * corr[lag * 2].max(0.0);
        }
        if lag / 2 >= min_lag {
            score += 0.25 * corr[lag / 2].max(0.0);
        }
        // Mild Gaussian prior favoring 75–155 BPM over extreme 60/180 edges.
        let dist = (bpm - 115.0) / 48.0;
        let prior = (-0.5 * dist * dist).exp();
        let weighted = score * (0.75 + 0.25 * prior);
        if weighted > best_score {
            best_score = weighted;
            best_lag = lag;
        }
    }

    // Parabolic interpolation around best_lag for sub-frame BPM accuracy.
    let refined_lag = if best_lag > min_lag && best_lag < max_lag {
        let y0 = corr[best_lag - 1];
        let y1 = corr[best_lag];
        let y2 = corr[best_lag + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-9 {
            let delta = 0.5 * (y0 - y2) / denom;
            (best_lag as f32) + delta.clamp(-0.5, 0.5)
        } else {
            best_lag as f32
        }
    } else {
        best_lag as f32
    };

    let mut bpm = 60.0 * frame_rate / refined_lag;
    while bpm < 72.0 {
        bpm *= 2.0;
    }
    while bpm > 165.0 {
        bpm *= 0.5;
    }

    // Snap very close integer BPMs (most produced music is integer BPM).
    let nearest = bpm.round();
    if (bpm - nearest).abs() <= 0.35 {
        nearest.clamp(40.0, 240.0)
    } else {
        ((bpm * 10.0).round() / 10.0).clamp(40.0, 240.0)
    }
}

/// Runs the YIN fundamental frequency estimator on a single audio frame.
/// Returns `Some(freq_hz)` when a confident pitched fundamental is found within `[min_lag, max_lag]`.
fn yin_pitch_frame(frame: &[f32], sample_rate: u32, min_lag: usize, max_lag: usize) -> Option<f32> {
    let half = frame.len() / 2;
    let max_tau = max_lag.min(half);
    if min_lag >= max_tau || max_tau < 4 {
        return None;
    }

    // Step 1: Difference function d(tau)
    let mut diff = vec![0.0f32; max_tau + 1];
    for tau in 1..=max_tau {
        let mut sum = 0.0f32;
        for j in 0..half {
            let d = frame[j] - frame[j + tau];
            sum += d * d;
        }
        diff[tau] = sum;
    }

    // Step 2: Cumulative mean normalized difference function (CMNDF)
    let mut cmndf = vec![1.0f32; max_tau + 1];
    let mut running_sum = 0.0f32;
    for tau in 1..=max_tau {
        running_sum += diff[tau];
        if running_sum > 1e-9 {
            cmndf[tau] = diff[tau] * (tau as f32) / running_sum;
        } else {
            cmndf[tau] = 1.0;
        }
    }

    // Step 3: Absolute threshold (first local minimum below 0.16)
    const YIN_THRESHOLD: f32 = 0.16;
    let mut tau_est: Option<usize> = None;
    let mut tau = min_lag.max(2);
    while tau < max_tau {
        if cmndf[tau] < YIN_THRESHOLD {
            while tau + 1 < max_tau && cmndf[tau + 1] < cmndf[tau] {
                tau += 1;
            }
            tau_est = Some(tau);
            break;
        }
        tau += 1;
    }

    let best_tau = tau_est?;

    // Step 4: Parabolic interpolation for sub-sample period accuracy
    let refined_tau = if best_tau > 1 && best_tau < max_tau {
        let s0 = cmndf[best_tau - 1];
        let s1 = cmndf[best_tau];
        let s2 = cmndf[best_tau + 1];
        let denom = s0 - 2.0 * s1 + s2;
        if denom.abs() > 1e-9 {
            (best_tau as f32) + (0.5 * (s0 - s2) / denom).clamp(-0.5, 0.5)
        } else {
            best_tau as f32
        }
    } else {
        best_tau as f32
    };

    if refined_tau <= 0.0 {
        return None;
    }
    Some(sample_rate as f32 / refined_tau)
}

/// Transcribes a monophonic or lead melodic stem (e.g. Bass, Guitar, Piano) into
/// beat-quantized editable MIDI notes using YIN pitch detection + note segmentation.
pub fn transcribe_melodic_stem(
    samples: &[f32],
    sample_rate: u32,
    bpm: f32,
    min_midi: u8,
    max_midi: u8,
) -> Vec<TranscribedNote> {
    if samples.is_empty() || sample_rate < 8_000 || min_midi >= max_midi {
        return Vec::new();
    }

    let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
    let hop = ((sample_rate as f32) * 0.020).round() as usize; // 20 ms hop
    let win = ((sample_rate as f32) * 0.046).round() as usize; // 46 ms window (~22 Hz min)
    if samples.len() < win || hop == 0 {
        return Vec::new();
    }

    let min_freq = midi_to_freq(min_midi);
    let max_freq = midi_to_freq(max_midi);
    let min_lag = ((sample_rate as f32) / max_freq).floor().max(2.0) as usize;
    let max_lag = ((sample_rate as f32) / min_freq).ceil() as usize;

    let num_frames = (samples.len() - win) / hop + 1;
    let mut frame_rms = Vec::with_capacity(num_frames);
    let mut max_rms = 0.0f32;
    for i in 0..num_frames {
        let start = i * hop;
        let mut sum_sq = 0.0f32;
        for &s in &samples[start..start + win] {
            sum_sq += s * s;
        }
        let rms = (sum_sq / win as f32).sqrt();
        if rms > max_rms {
            max_rms = rms;
        }
        frame_rms.push(rms);
    }

    if max_rms < 0.008 {
        return Vec::new();
    }

    let rms_gate = (max_rms * 0.12).max(0.012);
    let mut raw_pitches: Vec<Option<u8>> = Vec::with_capacity(num_frames);

    for (i, &rms) in frame_rms.iter().enumerate().take(num_frames) {
        if rms < rms_gate {
            raw_pitches.push(None);
            continue;
        }
        let start = i * hop;
        if let Some(freq) = yin_pitch_frame(&samples[start..start + win], sample_rate, min_lag, max_lag) {
            let midi_f = freq_to_midi(freq);
            let midi_i = midi_f.round() as i32;
            if midi_i >= min_midi as i32 && midi_i <= max_midi as i32 {
                raw_pitches.push(Some(midi_i as u8));
            } else {
                raw_pitches.push(None);
            }
        } else {
            raw_pitches.push(None);
        }
    }

    // 3-frame median smoothing to suppress 1-frame pitch glitches.
    let mut smoothed = raw_pitches.clone();
    if num_frames >= 3 {
        for i in 1..(num_frames - 1) {
            let mut vals = Vec::with_capacity(3);
            for m in [raw_pitches[i - 1], raw_pitches[i], raw_pitches[i + 1]]
                .into_iter()
                .flatten()
            {
                vals.push(m);
            }
            if vals.len() == 3 {
                vals.sort_unstable();
                smoothed[i] = Some(vals[1]);
            } else if vals.len() == 2 && raw_pitches[i].is_none() && vals[0] == vals[1] {
                // Bridge 1-frame dropout inside a sustained note.
                smoothed[i] = Some(vals[0]);
            }
        }
    }

    // Segment contiguous runs of the same MIDI pitch.
    let min_frames = 3usize; // >= 60 ms
    let frame_dur_secs = hop as f64 / sample_rate as f64;
    let mut notes = Vec::new();
    let mut i = 0usize;

    while i < smoothed.len() {
        let Some(pitch) = smoothed[i] else {
            i += 1;
            continue;
        };
        let start_frame = i;
        let mut rms_sum = 0.0f32;
        while i < smoothed.len() && smoothed[i] == Some(pitch) {
            rms_sum += frame_rms[i];
            i += 1;
        }
        let count = i - start_frame;
        if count < min_frames {
            continue;
        }

        let start_secs = start_frame as f64 * frame_dur_secs;
        let dur_secs = count as f64 * frame_dur_secs;

        let raw_start_beat = start_secs * (safe_bpm / 60.0);
        let raw_dur_beats = dur_secs * (safe_bpm / 60.0);

        // Quantize to 1/16th-note grid (0.25 beats).
        let start_beat = (raw_start_beat * 4.0).round() / 4.0;
        let duration_beats = ((raw_dur_beats * 4.0).round() / 4.0).max(0.25);

        let avg_rms = rms_sum / count as f32;
        let norm_vel = (avg_rms / max_rms).clamp(0.0, 1.0);
        let velocity = (58.0 + norm_vel * 60.0).round().clamp(40.0, 122.0) as u8;

        // Avoid duplicate identical pitch starting on the exact same quantized beat.
        if let Some(prev) = notes.last_mut() {
            let prev_note: &mut TranscribedNote = prev;
            if prev_note.pitch == pitch && (prev_note.start_beat - start_beat).abs() < 0.01 {
                prev_note.duration_beats = prev_note.duration_beats.max(duration_beats);
                continue;
            }
        }

        notes.push(TranscribedNote {
            pitch,
            start_beat,
            duration_beats,
            velocity,
            label: midi_to_label(pitch),
        });
    }

    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn make_click_track(bpm: f32, sample_rate: u32, duration_secs: f32) -> Vec<f32> {
        let total = (sample_rate as f32 * duration_secs) as usize;
        let mut buf = vec![0.0f32; total];
        let beat_samples = (sample_rate as f32 * 60.0 / bpm) as usize;
        let click_len = (sample_rate as f32 * 0.03) as usize;

        let mut pos = 0usize;
        while pos < total {
            for j in 0..click_len.min(total - pos) {
                let env = (-(j as f32) / (sample_rate as f32 * 0.006)).exp();
                let tone = (TAU * 120.0 * (j as f32) / sample_rate as f32).sin();
                buf[pos + j] += 0.9 * env * tone;
            }
            pos += beat_samples;
        }
        buf
    }

    #[test]
    fn detect_bpm_accurately_identifies_90_and_120_bpm_pulses() {
        let sr = 44_100;
        let track_120 = make_click_track(120.0, sr, 12.0);
        let est_120 = detect_bpm(&track_120, sr);
        assert!(
            (est_120 - 120.0).abs() <= 2.0,
            "Expected ~120 BPM, got {est_120}"
        );

        let track_90 = make_click_track(90.0, sr, 12.0);
        let est_90 = detect_bpm(&track_90, sr);
        assert!(
            (est_90 - 90.0).abs() <= 2.0,
            "Expected ~90 BPM, got {est_90}"
        );
    }

    #[test]
    fn transcribe_melodic_stem_extracts_exact_sine_melody_notes() {
        let sr = 44_100u32;
        let bpm = 120.0f32; // 1 beat = 0.5 seconds
        let melody: [(u8, f32); 4] = [(60, 0.5), (64, 0.5), (67, 0.5), (72, 0.5)]; // C4 E4 G4 C5
        let mut samples = Vec::new();
        for (midi, dur_secs) in melody {
            let freq = midi_to_freq(midi);
            let n = (sr as f32 * dur_secs) as usize;
            for i in 0..n {
                // Gentle fade-in/out to prevent clicks
                let env = if i < 200 {
                    i as f32 / 200.0
                } else if i + 200 > n {
                    (n - i) as f32 / 200.0
                } else {
                    1.0
                };
                let s = 0.7 * env * (TAU * freq * (i as f32) / sr as f32).sin();
                samples.push(s);
            }
        }

        let notes = transcribe_melodic_stem(&samples, sr, bpm, 48, 84);
        let pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
        assert_eq!(
            pitches,
            vec![60, 64, 67, 72],
            "Expected C4-E4-G4-C5, got {notes:?}"
        );
        assert_eq!(notes[0].label, "C4");
        assert!((notes[0].start_beat - 0.0).abs() <= 0.25);
        assert!((notes[1].start_beat - 1.0).abs() <= 0.25);
        assert!((notes[2].start_beat - 2.0).abs() <= 0.25);
        assert!((notes[3].start_beat - 3.0).abs() <= 0.25);
    }

    #[test]
    fn format_key_friendly_produces_beginner_readable_names() {
        assert_eq!(format_key_friendly(Key::Major(0)), "C Major");
        assert_eq!(format_key_friendly(Key::Minor(9)), "A Minor");
        assert_eq!(format_key_friendly(Key::Major(6)), "F# Major");
        assert_eq!(format_key_friendly(Key::Minor(1)), "C# Minor");
        assert_eq!(format_key_friendly(Key::Major(11)), "B Major");
    }

    #[test]
    fn analyze_audio_file_detects_bpm_and_downbeats_from_wav() {
        let sr = 44_100u32;
        let samples = make_click_track(120.0, sr, 10.0);
        let tmp = std::env::temp_dir().join("project_harp_stratum_test_120bpm.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut writer = hound::WavWriter::create(&tmp, spec).expect("create test wav");
            for &s in &samples {
                let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                writer.write_sample(v).expect("write wav sample");
            }
            writer.finalize().expect("finalize wav");
        }

        let res = analyze_audio_file(&tmp).expect("analyze_audio_file should succeed");
        let _ = std::fs::remove_file(&tmp);

        assert!(
            (res.bpm - 120.0).abs() <= 3.0 || (res.bpm - 60.0).abs() <= 2.0,
            "Expected ~120 BPM (or half-time 60), got {}",
            res.bpm
        );
        assert!(res.first_downbeat_sec >= 0.0);
        assert!((0.0..=1.0).contains(&res.bpm_confidence));
    }

    #[test]
    fn analyze_audio_file_errors_cleanly_on_missing_path() {
        let missing = std::env::temp_dir().join("project_harp_definitely_missing_12345.wav");
        let err = analyze_audio_file(&missing).expect_err("should fail for missing file");
        assert!(err.contains("not found"));
    }
}
