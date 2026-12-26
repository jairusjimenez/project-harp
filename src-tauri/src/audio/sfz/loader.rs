//! Pure-Rust WAV/FLAC/OGG sample decoder and shared `SfzRegistry` cache.

use super::parser::{parse_sfz_file, SfzRegionSpec};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug, Clone)]
pub struct SfzSample {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct SfzRegion {
    pub spec: SfzRegionSpec,
    pub sample: Arc<SfzSample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfzVoiceProfile {
    StringsSustain,
    StringsSpiccato,
    Brass,
    Choir,
    GuitarLead,
    PluckedGuitar,
    Piano,
    Drums,
    Generic,
}

pub fn infer_voice_profile(
    id: &str,
    name: &str,
    sfz_path: &Path,
    _regions: &[SfzRegion],
) -> SfzVoiceProfile {
    let fname = sfz_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let combined = format!("{id} {name} {fname}").to_ascii_lowercase();
    if combined.contains("drum")
        || combined.contains("808")
        || combined.contains("kit")
        || combined.contains("perc")
    {
        SfzVoiceProfile::Drums
    } else if combined.contains("choir")
        || combined.contains("vocal")
        || combined.contains("chorus")
    {
        SfzVoiceProfile::Choir
    } else if combined.contains("spicc")
        || combined.contains("pizz")
        || combined.contains("stacc")
    {
        SfzVoiceProfile::StringsSpiccato
    } else if combined.contains("string")
        || combined.contains("violin")
        || combined.contains("viola")
        || combined.contains("cello")
        || combined.contains("contrabass")
        || combined.contains("ensemble")
    {
        SfzVoiceProfile::StringsSustain
    } else if combined.contains("brass")
        || combined.contains("horn")
        || combined.contains("trumpet")
        || combined.contains("trombone")
        || combined.contains("tuba")
    {
        SfzVoiceProfile::Brass
    } else if combined.contains("bass") {
        SfzVoiceProfile::Generic
    } else if combined.contains("distorted")
        || combined.contains("overdrive")
        || combined.contains("electric-guitar")
        || combined.contains("eguitar")
        || combined.contains("clean-guitar")
    {
        SfzVoiceProfile::GuitarLead
    } else if combined.contains("guitar")
        || combined.contains("nylon")
        || combined.contains("harp")
        || combined.contains("pluck")
    {
        SfzVoiceProfile::PluckedGuitar
    } else if combined.contains("piano")
        || combined.contains("grand")
        || combined.contains("keys")
        || combined.contains("epiano")
    {
        SfzVoiceProfile::Piano
    } else {
        SfzVoiceProfile::Generic
    }
}

#[derive(Debug, Clone)]
pub struct SfzInstrument {
    pub id: String,
    pub name: String,
    pub sfz_path: PathBuf,
    pub profile: SfzVoiceProfile,
    pub initial_cc: HashMap<u8, f32>,
    pub curves: HashMap<u16, Vec<(f32, f32)>>,
    pub regions: Vec<SfzRegion>,
    pub approx_ram_bytes: usize,
}

pub struct SfzRegistry {
    cache: RwLock<HashMap<String, Arc<SfzInstrument>>>,
}

impl Default for SfzRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SfzRegistry {
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub fn get_or_load(
        &self,
        id: &str,
        name: &str,
        sfz_path: &Path,
        pack_root: &Path,
    ) -> Result<Arc<SfzInstrument>, String> {
        if let Ok(guard) = self.cache.read() {
            if let Some(existing) = guard.get(id) {
                return Ok(Arc::clone(existing));
            }
        }
        let loaded = load_sfz_instrument(id, name, sfz_path, pack_root)?;
        if let Ok(mut guard) = self.cache.write() {
            let entry = guard
                .entry(id.to_string())
                .or_insert_with(|| Arc::clone(&loaded));
            return Ok(Arc::clone(entry));
        }
        Ok(loaded)
    }

    pub fn get_cached(&self, id: &str) -> Option<Arc<SfzInstrument>> {
        self.cache.read().ok()?.get(id).cloned()
    }

    pub fn evict_unused(&self, keep_ids: &HashSet<String>) -> usize {
        let Ok(mut guard) = self.cache.write() else {
            return 0;
        };
        let before = guard.len();
        guard.retain(|k, _| keep_ids.contains(k));
        before.saturating_sub(guard.len())
    }

    pub fn invalidate(&self, id: &str) {
        if let Ok(mut guard) = self.cache.write() {
            guard.remove(id);
        }
    }

    pub fn invalidate_pack(&self, pack_id: &str) -> usize {
        let Ok(mut guard) = self.cache.write() else {
            return 0;
        };
        let prefix = format!("{pack_id}:");
        let before = guard.len();
        guard.retain(|k, _| !k.starts_with(&prefix));
        before.saturating_sub(guard.len())
    }
}

#[inline]
fn sanitize_sample(s: f32) -> f32 {
    if s.is_finite() {
        s.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn try_decode_wav_hound(path: &Path) -> Result<SfzSample, String> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|e| format!("hound open '{}': {e}", path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let sample_rate = spec.sample_rate.max(8_000);
    let mut interleaved: Vec<f32> = Vec::new();

    match spec.sample_format {
        hound::SampleFormat::Float => {
            for s in reader.samples::<f32>() {
                let v = s.map_err(|e| format!("hound float sample: {e}"))?;
                interleaved.push(sanitize_sample(v));
            }
        }
        hound::SampleFormat::Int => {
            let bits = spec.bits_per_sample.clamp(1, 32);
            let scale = if bits == 32 {
                2_147_483_648.0_f32
            } else {
                (1_u64 << (bits - 1)) as f32
            };
            for s in reader.samples::<i32>() {
                let v = s.map_err(|e| format!("hound int sample: {e}"))?;
                interleaved.push(sanitize_sample(v as f32 / scale));
            }
        }
    }

    let frames = interleaved.len() / channels;
    if frames == 0 {
        return Err(format!("WAV file '{}' contains 0 frames", path.display()));
    }
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for frame in interleaved.chunks_exact(channels) {
        let l = frame[0];
        let r = if channels >= 2 { frame[1] } else { l };
        left.push(l);
        right.push(r);
    }
    Ok(SfzSample {
        sample_rate,
        left,
        right,
    })
}

fn decode_with_symphonia(path: &Path) -> Result<SfzSample, String> {
    let file = File::open(path)
        .map_err(|e| format!("Failed opening sample '{}': {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Failed probing audio '{}': {e}", path.display()))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| format!("No decodable audio track in '{}'", path.display()))?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Failed creating decoder for '{}': {e}", path.display()))?;

    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => {
                return Err(format!(
                    "Audio packet error while decoding '{}': {e}",
                    path.display()
                ));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(msg)) => {
                return Err(format!(
                    "Corrupt audio frame in '{}': {msg}",
                    path.display()
                ));
            }
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => {
                return Err(format!("Failed decoding '{}': {e}", path.display()));
            }
        };

        let spec = *decoded.spec();
        sample_rate = spec.rate.max(8_000);
        let ch = spec.channels.count().max(1);
        let buf = sample_buf.get_or_insert_with(|| {
            SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
        });
        if buf.capacity() < decoded.frames() * ch {
            *buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks_exact(ch) {
            let l = sanitize_sample(frame[0]);
            let r = if ch >= 2 { sanitize_sample(frame[1]) } else { l };
            left.push(l);
            right.push(r);
        }
    }

    if left.is_empty() {
        return Err(format!(
            "Decoded 0 audio frames from '{}'",
            path.display()
        ));
    }

    Ok(SfzSample {
        sample_rate,
        left,
        right,
    })
}

pub fn decode_audio_sample(path: &Path) -> Result<SfzSample, String> {
    if !path.is_file() {
        return Err(format!("Sample file missing: '{}'", path.display()));
    }
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("wav"))
        .unwrap_or(false);
    if is_wav {
        if let Ok(sample) = try_decode_wav_hound(path) {
            return Ok(sample);
        }
    }
    decode_with_symphonia(path)
}

pub fn load_sfz_instrument(
    id: &str,
    name: &str,
    sfz_path: &Path,
    pack_root: &Path,
) -> Result<Arc<SfzInstrument>, String> {
    let parsed = parse_sfz_file(sfz_path, pack_root)?;
    if parsed.regions.is_empty() {
        return Err(format!(
            "SFZ instrument '{}' contains no <region> entries",
            sfz_path.display()
        ));
    }

    let mut unique_paths: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for r in &parsed.regions {
        if seen.insert(r.sample.clone()) {
            unique_paths.push(r.sample.clone());
        }
    }

    let decoded_results: Vec<Result<(PathBuf, Arc<SfzSample>), String>> = unique_paths
        .par_iter()
        .map(|p| {
            let sample = decode_audio_sample(p)?;
            Ok((p.clone(), Arc::new(sample)))
        })
        .collect();

    let mut sample_map: HashMap<PathBuf, Arc<SfzSample>> =
        HashMap::with_capacity(unique_paths.len());
    let mut approx_ram_bytes = 0usize;
    for res in decoded_results {
        let (path, sample) = res?;
        approx_ram_bytes += (sample.left.len() + sample.right.len()) * std::mem::size_of::<f32>();
        sample_map.insert(path, sample);
    }

    let mut regions = Vec::with_capacity(parsed.regions.len());
    for spec in parsed.regions {
        let sample = sample_map
            .get(&spec.sample)
            .cloned()
            .ok_or_else(|| format!("Decoded sample missing for '{}'", spec.sample.display()))?;
        regions.push(SfzRegion { spec, sample });
    }

    let profile = infer_voice_profile(id, name, sfz_path, &regions);

    // Tight rhythmic attack alignment: trim leading near-silent sample padding via `spec.offset`
    // (backed off by 3 ms so natural bow/pick/drum transients remain intact and never click).
    let (trim_thresh, max_trim_ms): (f32, f32) = match profile {
        SfzVoiceProfile::StringsSpiccato => (0.14, 48.0),
        SfzVoiceProfile::StringsSustain | SfzVoiceProfile::Brass => (0.08, 35.0),
        SfzVoiceProfile::GuitarLead => (0.06, 18.0),
        SfzVoiceProfile::Drums => (0.04, 12.0),
        _ => (0.0, 0.0),
    };
    if trim_thresh > 0.0 {
        for r in &mut regions {
            if r.spec.offset > 0 {
                continue;
            }
            let total = r.sample.left.len().min(r.sample.right.len());
            let sr = r.sample.sample_rate.max(8_000) as f32;
            let scan_limit = ((sr * 0.25) as usize).min(total);
            if scan_limit < 64 {
                continue;
            }
            let mut peak = 0.0f32;
            for i in 0..scan_limit {
                let a = r.sample.left[i].abs().max(r.sample.right[i].abs());
                if a > peak {
                    peak = a;
                }
            }
            if peak <= 1e-4 {
                continue;
            }
            let thresh = peak * trim_thresh;
            if let Some(hit_idx) = (0..scan_limit).find(|&i| {
                r.sample.left[i].abs().max(r.sample.right[i].abs()) >= thresh
            }) {
                let backoff = ((sr * 0.003).round() as usize).min(hit_idx);
                let max_frames = (sr * (max_trim_ms / 1000.0)).round() as usize;
                let safe_cap = r
                    .spec
                    .loop_start
                    .unwrap_or(total)
                    .min(r.spec.end.unwrap_or(total))
                    .saturating_sub(64);
                let offset = (hit_idx - backoff).min(max_frames).min(safe_cap);
                if offset > 0 {
                    r.spec.offset = offset;
                }
            }
        }
    }

    Ok(Arc::new(SfzInstrument {
        id: id.to_string(),
        name: name.to_string(),
        sfz_path: sfz_path.to_path_buf(),
        profile,
        initial_cc: parsed.initial_cc,
        curves: parsed.curves,
        regions,
        approx_ram_bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tempfile_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "harp_{prefix}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_test_wav(path: &Path, sample_rate: u32, channels: u16, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let s = ((i as f32 * 0.05).sin() * 12000.0) as i16;
            for _ in 0..channels {
                writer.write_sample(s).unwrap();
            }
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn loads_wav_sfz_deduplicates_samples_and_evicts_unused() {
        let tmp = tempfile_dir("sfz_load");
        write_test_wav(&tmp.join("tone.wav"), 44_100, 2, 1024);
        let sfz = tmp.join("inst.sfz");
        std::fs::write(
            &sfz,
            "<region> lokey=48 hikey=59 sample=tone.wav\n<region> lokey=60 hikey=72 sample=tone.wav\n",
        )
        .unwrap();

        let reg = SfzRegistry::new();
        let inst = reg.get_or_load("test:tone", "Tone", &sfz, &tmp).expect("load ok");
        assert_eq!(inst.regions.len(), 2);
        assert!(Arc::ptr_eq(&inst.regions[0].sample, &inst.regions[1].sample));
        assert_eq!(inst.regions[0].sample.left.len(), 1024);

        let inst2 = reg.get_or_load("test:tone", "Tone", &sfz, &tmp).expect("cached");
        assert!(Arc::ptr_eq(&inst, &inst2));
        assert_eq!(reg.evict_unused(&HashSet::new()), 1);
        assert!(reg.get_cached("test:tone").is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn corrupt_or_missing_sample_returns_err_without_poisoning_registry() {
        let tmp = tempfile_dir("sfz_err");
        std::fs::write(tmp.join("bad.ogg"), b"not-an-ogg-file").unwrap();
        let bad_sfz = tmp.join("bad.sfz");
        std::fs::write(&bad_sfz, "<region> key=60 sample=bad.ogg\n").unwrap();
        let missing_sfz = tmp.join("missing.sfz");
        std::fs::write(&missing_sfz, "<region> key=60 sample=nope.flac\n").unwrap();

        let reg = SfzRegistry::new();
        assert!(reg.get_or_load("test:bad", "Bad", &bad_sfz, &tmp).is_err());
        assert!(reg.get_or_load("test:missing", "Missing", &missing_sfz, &tmp).is_err());
        assert!(reg.get_cached("test:bad").is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn invalidate_pack_evicts_only_matching_pack_entries() {
        let tmp = tempfile_dir("sfz_invalidate_pack");
        write_test_wav(&tmp.join("tone.wav"), 44_100, 1, 256);
        let sfz = tmp.join("inst.sfz");
        std::fs::write(&sfz, "<region> key=60 sample=tone.wav\n").unwrap();

        let reg = SfzRegistry::new();
        reg.get_or_load("studio-drums:trap-808", "Trap", &sfz, &tmp).unwrap();
        reg.get_or_load("studio-drums:hard-trap", "Hard", &sfz, &tmp).unwrap();
        reg.get_or_load("vsco2-orchestra:strings-sustain", "Str", &sfz, &tmp).unwrap();

        assert_eq!(reg.invalidate_pack("studio-drums"), 2);
        assert!(reg.get_cached("studio-drums:trap-808").is_none());
        assert!(reg.get_cached("studio-drums:hard-trap").is_none());
        assert!(reg.get_cached("vsco2-orchestra:strings-sustain").is_some());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn vpo3_timpani_is_never_classified_as_drums() {
        let prof = infer_voice_profile(
            "vpo3-orchestra:timpani",
            "Orchestral Timpani (VPO 3)",
            Path::new("harp_vpo3_timpani.sfz"),
            &[],
        );
        assert_ne!(prof, crate::audio::sfz::SfzVoiceProfile::Drums);
    }

    #[test]
    fn infer_voice_profile_detects_guitar_lead_and_choir() {
        assert_eq!(
            infer_voice_profile(
                "rock-band:distorted-guitar",
                "Distorted Electric Guitar",
                Path::new("harp_distorted_guitar.sfz"),
                &[],
            ),
            SfzVoiceProfile::GuitarLead
        );
        assert_eq!(
            infer_voice_profile(
                "rock-band:clean-guitar",
                "Clean Electric Guitar",
                Path::new("EGuitarFSBS-clean.sfz"),
                &[],
            ),
            SfzVoiceProfile::GuitarLead
        );
        assert_eq!(
            infer_voice_profile(
                "meta-guitars-piano:spanish-nylon",
                "Spanish Nylon Guitar",
                Path::new("nylon.sfz"),
                &[],
            ),
            SfzVoiceProfile::PluckedGuitar
        );
        assert_eq!(
            infer_voice_profile(
                "vpo3-orchestra:choir-mixed",
                "Mixed Choir (VPO 3)",
                Path::new("choir-MIXED-normal-mod-wheel.sfz"),
                &[],
            ),
            SfzVoiceProfile::Choir
        );
        // Electric bass in rock-band must NEVER inherit GuitarLead vibrato
        assert_eq!(
            infer_voice_profile(
                "rock-band:picked-bass",
                "Picked Electric Bass",
                Path::new("PickedBassYR 20190930.sfz"),
                &[],
            ),
            SfzVoiceProfile::Generic
        );
        assert_eq!(
            infer_voice_profile(
                "rock-band:finger-bass",
                "Finger Electric Bass",
                Path::new("FingerBassYR 20190930.sfz"),
                &[],
            ),
            SfzVoiceProfile::Generic
        );
    }
}
