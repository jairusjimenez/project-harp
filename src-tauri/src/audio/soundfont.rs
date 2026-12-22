//! SoundFont (.sf2) synthesizer wrapper powered by `rustysynth` with per-bus
//! channel isolation (sharing a single `Arc<SoundFont>` ROM) and automatic
//! fallback to the built-in 32-voice ADSR synthesizer when no `.sf2` file is present.

use crate::audio::fx::MAX_FX_BUSES;
pub use crate::audio::sfz::HARP_SFZ_BANK;
use crate::audio::sfz::{SfzEngine, SfzInstrument};
use crate::audio::studio_synth::{Studio808Synth, HARP_STUDIO_SYNTH_BANK};
use crate::audio::synth::FallbackSynth;
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SoundFontPresetInfo {
    pub bank: u16,
    pub program: u8,
    pub name: String,
    pub is_drum: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundFontStatus {
    pub loaded: bool,
    pub name: Option<String>,
    pub path: Option<String>,
    pub label: String,
    pub preset_count: usize,
    pub drum_kit_count: usize,
}

impl SoundFontStatus {
    pub fn fallback() -> Self {
        Self {
            loaded: false,
            name: None,
            path: None,
            label: "Built-in Synth (drop .sf2 in resources/)".to_string(),
            preset_count: 0,
            drum_kit_count: 0,
        }
    }

    pub fn loaded(name: String, path: String, preset_count: usize, drum_kit_count: usize) -> Self {
        let label = format!("SF2: {name}");
        Self {
            loaded: true,
            name: Some(name),
            path: Some(path),
            label,
            preset_count,
            drum_kit_count,
        }
    }
}

/// Extracts and sorts all presets (melodic + Bank 128 drum kits) from a loaded `SoundFont`.
pub fn extract_soundfont_presets(sf: &SoundFont) -> Vec<SoundFontPresetInfo> {
    let mut seen = std::collections::HashSet::<(u16, u8)>::new();
    let mut out = Vec::new();
    for p in sf.get_presets() {
        let bank = p.get_bank_number().max(0) as u16;
        let program = p.get_patch_number().clamp(0, 127) as u8;
        let name = p.get_name().trim().to_string();
        if name.is_empty() || !seen.insert((bank, program)) {
            continue;
        }
        out.push(SoundFontPresetInfo {
            bank,
            program,
            name,
            is_drum: bank == 128,
        });
    }
    // Order: Drum kits (bank 128) sorted by program, melodic presets sorted by (bank, program)
    out.sort_by(|a, b| {
        b.is_drum
            .cmp(&a.is_drum)
            .then(a.bank.cmp(&b.bank))
            .then(a.program.cmp(&b.program))
    });
    out
}

/// Resolves the internal `rustysynth` Freeverb send (`CC 91`) for a bus:
/// - Drums & Bass (`32..=39`, `43`) are always dry internally (`0`) so low-end stays tight.
/// - Any bus whose FX Rack already has an active Reverb slot gets `0` (single reverb source).
/// - Raw melodic tracks without FX Rack Reverb keep a light `24` room body.
#[inline]
pub fn resolve_sf2_reverb_send(is_drum: bool, program: u8, fx_has_reverb: bool) -> u8 {
    if is_drum || matches!(program, 32..=39 | 43) || fx_has_reverb {
        0
    } else {
        24
    }
}

/// 32 isolated `rustysynth::Synthesizer` buses sharing a single `Arc<SoundFont>` sample ROM,
/// enabling true per-track FX processing (e.g., Guitar Amp only on Guitar, Reverb only on Piano).
pub struct SoundFontBank {
    synths: Vec<Synthesizer>,
    channel_banks: [u16; MAX_FX_BUSES],
    channel_programs: [u8; MAX_FX_BUSES],
    channel_used: [bool; MAX_FX_BUSES],
    bus_fx_has_reverb: [bool; MAX_FX_BUSES],
    bus_is_drum: [bool; MAX_FX_BUSES],
    channel_expression: [u8; MAX_FX_BUSES],
    channel_sustain: [bool; MAX_FX_BUSES],
}

impl SoundFontBank {
    pub fn new(sf: &Arc<SoundFont>, sample_rate: u32) -> Result<Self, String> {
        let mut settings = SynthesizerSettings::new(sample_rate.clamp(16_000, 192_000) as i32);
        settings.maximum_polyphony = 48;

        let mut synths = Vec::with_capacity(MAX_FX_BUSES);
        for _ in 0..MAX_FX_BUSES {
            let mut synth = Synthesizer::new(sf, &settings)
                .map_err(|e| format!("failed to create synthesizer bus: {e}"))?;
            // Zero rustysynth's default internal Freeverb (CC 91=40) and Chorus (CC 93) on init.
            synth.process_midi_message(0, 0xB0, 91, 0);
            synth.process_midi_message(0, 0xB0, 93, 0);
            synth.process_midi_message(9, 0xB0, 91, 0);
            synth.process_midi_message(9, 0xB0, 93, 0);
            synths.push(synth);
        }

        Ok(Self {
            synths,
            channel_banks: [u16::MAX; MAX_FX_BUSES],
            channel_programs: [255; MAX_FX_BUSES],
            channel_used: [false; MAX_FX_BUSES],
            bus_fx_has_reverb: [false; MAX_FX_BUSES],
            bus_is_drum: [false; MAX_FX_BUSES],
            channel_expression: [127; MAX_FX_BUSES],
            channel_sustain: [false; MAX_FX_BUSES],
        })
    }

    #[inline]
    fn apply_bus_spatial_sends(&mut self, bus: usize) {
        let is_drum = self.bus_is_drum[bus];
        let program = if self.channel_programs[bus] == 255 {
            0
        } else {
            self.channel_programs[bus]
        };
        let rev = resolve_sf2_reverb_send(is_drum, program, self.bus_fx_has_reverb[bus]) as i32;
        let synth = &mut self.synths[bus];
        if is_drum {
            synth.process_midi_message(9, 0xB0, 91, 0);
            synth.process_midi_message(9, 0xB0, 93, 0);
        } else {
            synth.process_midi_message(0, 0xB0, 91, rev);
            synth.process_midi_message(0, 0xB0, 93, 0);
        }
    }
}

enum SynthInner {
    SoundFont(Box<SoundFontBank>),
    Fallback(Box<FallbackSynth>),
}

pub struct SynthBackend {
    inner: SynthInner,
    studio: Box<Studio808Synth>,
    bus_is_studio: [bool; MAX_FX_BUSES],
    sfz: Box<SfzEngine>,
    bus_is_sfz: [bool; MAX_FX_BUSES],
    bus_is_drum_flag: [bool; MAX_FX_BUSES],
}

impl SynthBackend {
    pub fn fallback() -> Self {
        Self {
            inner: SynthInner::Fallback(Box::default()),
            studio: Box::new(Studio808Synth::new()),
            bus_is_studio: [false; MAX_FX_BUSES],
            sfz: Box::new(SfzEngine::new()),
            bus_is_sfz: [false; MAX_FX_BUSES],
            bus_is_drum_flag: [false; MAX_FX_BUSES],
        }
    }

    pub fn from_bank(bank: Box<SoundFontBank>) -> Self {
        Self {
            inner: SynthInner::SoundFont(bank),
            studio: Box::new(Studio808Synth::new()),
            bus_is_studio: [false; MAX_FX_BUSES],
            sfz: Box::new(SfzEngine::new()),
            bus_is_sfz: [false; MAX_FX_BUSES],
            bus_is_drum_flag: [false; MAX_FX_BUSES],
        }
    }

    pub fn set_bus_sfz(
        &mut self,
        bus: usize,
        inst: Option<Arc<SfzInstrument>>,
    ) -> Option<Arc<SfzInstrument>> {
        let idx = bus % MAX_FX_BUSES;
        self.bus_is_sfz[idx] = inst.is_some();
        self.sfz.set_bus_instrument(idx, inst)
    }

    pub fn swap_sfz_state_from(&mut self, other: &mut SynthBackend) {
        std::mem::swap(&mut self.sfz, &mut other.sfz);
        self.bus_is_sfz = other.bus_is_sfz;
        self.bus_is_drum_flag = other.bus_is_drum_flag;
    }

    #[inline]
    pub fn bus_is_drum(&self, bus: usize) -> bool {
        self.bus_is_drum_flag[bus % MAX_FX_BUSES]
    }

    #[allow(clippy::too_many_arguments)]
    pub fn note_on(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        bank: u16,
        program: u8,
        is_drum: bool,
        sample_rate: f32,
    ) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        self.bus_is_drum_flag[bus] = is_drum;
        if bank == HARP_SFZ_BANK && self.sfz.has_bus_instrument(bus) {
            self.bus_is_sfz[bus] = true;
            self.bus_is_studio[bus] = false;
            self.sfz.note_on(bus, note, velocity, sample_rate);
            return;
        }
        if self.bus_is_sfz[bus] {
            self.sfz.release_bus_voices(bus);
        }
        self.bus_is_sfz[bus] = false;
        if bank == HARP_STUDIO_SYNTH_BANK {
            self.bus_is_studio[bus] = true;
            self.studio
                .note_on(bus as u8, note, velocity, program, is_drum, sample_rate);
            return;
        }
        self.bus_is_studio[bus] = false;
        let effective_bank = if bank == HARP_SFZ_BANK {
            if is_drum {
                128
            } else {
                0
            }
        } else {
            bank
        };
        match &mut self.inner {
            SynthInner::SoundFont(sf_bank) => {
                if is_drum {
                    // Each bus owns an isolated Synthesizer; MIDI channel 9 inside it is GM/GS percussion (Bank 128).
                    let switched = !sf_bank.bus_is_drum[bus]
                        || sf_bank.channel_banks[bus] != 128
                        || sf_bank.channel_programs[bus] != program;
                    if switched {
                        sf_bank.synths[bus].process_midi_message(9, 0xC0, (program & 0x7F) as i32, 0);
                        sf_bank.channel_programs[bus] = program;
                        sf_bank.channel_banks[bus] = 128;
                        sf_bank.bus_is_drum[bus] = true;
                        sf_bank.apply_bus_spatial_sends(bus);
                    }
                    sf_bank.synths[bus].note_on(9, note as i32, velocity as i32);
                } else {
                    let target_bank = effective_bank.min(127);
                    let switched = sf_bank.bus_is_drum[bus]
                        || sf_bank.channel_banks[bus] != target_bank
                        || sf_bank.channel_programs[bus] != program;
                    if switched {
                        // CC 0 = Bank Select MSB, followed by Program Change (0xC0) on MIDI channel 0.
                        sf_bank.synths[bus].process_midi_message(0, 0xB0, 0, target_bank as i32);
                        sf_bank.synths[bus].process_midi_message(0, 0xC0, (program & 0x7F) as i32, 0);
                        sf_bank.channel_banks[bus] = target_bank;
                        sf_bank.channel_programs[bus] = program;
                        sf_bank.bus_is_drum[bus] = false;
                        sf_bank.apply_bus_spatial_sends(bus);
                    }
                    sf_bank.synths[bus].note_on(0, note as i32, velocity as i32);
                }
                sf_bank.channel_used[bus] = true;
            }
            SynthInner::Fallback(fb) => {
                fb.note_on(bus as u8, note, velocity, program, is_drum, sample_rate);
            }
        }
    }

    /// Notify the backend whether `bus`'s FX Rack currently has an active Reverb slot,
    /// preventing double-reverb wash between `rustysynth` Freeverb and the visible FX Rack.
    #[inline]
    pub fn set_bus_fx_has_reverb(&mut self, bus: usize, has_reverb: bool) {
        let idx = bus % MAX_FX_BUSES;
        if let SynthInner::SoundFont(sf_bank) = &mut self.inner {
            sf_bank.bus_fx_has_reverb[idx] = has_reverb;
            sf_bank.apply_bus_spatial_sends(idx);
        }
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        self.sfz.note_off(bus, note);
        self.studio.note_off(bus as u8, note);
        match &mut self.inner {
            SynthInner::SoundFont(bank) => {
                // Release on both melodic (0) and percussion (9) MIDI channels of this bus's isolated synth.
                bank.synths[bus].note_off(0, note as i32);
                bank.synths[bus].note_off(9, note as i32);
            }
            SynthInner::Fallback(fb) => {
                fb.note_off(bus as u8, note);
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        self.sfz.all_notes_off();
        self.studio.all_notes_off();
        match &mut self.inner {
            SynthInner::SoundFont(bank) => {
                for synth in &mut bank.synths {
                    synth.note_off_all(false);
                }
            }
            SynthInner::Fallback(fb) => {
                fb.all_notes_off();
            }
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        let cc = controller.min(127);
        let val = value.min(127);
        self.sfz.control_change(bus, cc, val);
        self.studio.control_change(bus as u8, cc, val);
        match &mut self.inner {
            SynthInner::SoundFont(bank) => {
                if cc == 11 {
                    bank.channel_expression[bus] = val;
                } else if cc == 64 {
                    bank.channel_sustain[bus] = val >= 64;
                }
                let midi_ch = if bank.bus_is_drum[bus] { 9 } else { 0 };
                bank.synths[bus].process_midi_message(midi_ch, 0xB0, cc as i32, val as i32);
            }
            SynthInner::Fallback(fb) => {
                fb.control_change(bus as u8, cc, val);
            }
        }
    }

    pub fn pitch_bend(&mut self, channel: u8, value14: u16) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        let val = value14.min(16_383);
        self.sfz.pitch_bend(bus, val);
        self.studio.pitch_bend(bus as u8, val);
        let val_i = val as i32;
        let lsb = val_i & 0x7F;
        let msb = (val_i >> 7) & 0x7F;
        if let SynthInner::SoundFont(bank) = &mut self.inner {
            let midi_ch = if bank.bus_is_drum[bus] { 9 } else { 0 };
            bank.synths[bus].process_midi_message(midi_ch, 0xE0, lsb, msb);
        }
    }

    pub fn reset_controllers_all(&mut self) {
        self.studio.reset_controllers_all();
        match &mut self.inner {
            SynthInner::SoundFont(bank) => {
                bank.channel_expression = [127; MAX_FX_BUSES];
                bank.channel_sustain = [false; MAX_FX_BUSES];
                for synth in &mut bank.synths {
                    for midi_ch in [0, 9] {
                        synth.process_midi_message(midi_ch, 0xB0, 64, 0);
                        synth.process_midi_message(midi_ch, 0xB0, 11, 127);
                        synth.process_midi_message(midi_ch, 0xB0, 1, 0);
                        synth.process_midi_message(midi_ch, 0xE0, 0, 64); // center = 8192
                    }
                }
            }
            SynthInner::Fallback(fb) => {
                fb.reset_controllers_all();
            }
        }
    }

    #[cfg(test)]
    pub fn debug_channel_expression(&self, channel: u8) -> u8 {
        let bus = (channel as usize) % MAX_FX_BUSES;
        match &self.inner {
            SynthInner::SoundFont(bank) => bank.channel_expression[bus],
            SynthInner::Fallback(fb) => fb.debug_channel_expression(bus as u8),
        }
    }

    #[cfg(test)]
    pub fn debug_channel_sustain(&self, channel: u8) -> bool {
        let bus = (channel as usize) % MAX_FX_BUSES;
        match &self.inner {
            SynthInner::SoundFont(bank) => bank.channel_sustain[bus],
            SynthInner::Fallback(fb) => fb.debug_channel_sustain(bus as u8),
        }
    }

    /// Render a single bus (`0..MAX_FX_BUSES`) into `left` and `right` (which must be zeroed by caller).
    /// Returns `true` if this bus had potential audio activity.
    #[inline]
    pub fn render_bus_stereo(
        &mut self,
        bus: usize,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
    ) -> bool {
        let frames = left.len().min(right.len());
        let bus_idx = bus % MAX_FX_BUSES;
        let sfz_active = if self.bus_is_sfz[bus_idx] {
            self.sfz
                .render_bus_stereo(bus_idx, &mut left[..frames], &mut right[..frames], sample_rate)
        } else {
            false
        };
        let studio_active = self.studio.render_bus_stereo(
            bus_idx as u8,
            &mut left[..frames],
            &mut right[..frames],
            sample_rate,
        );
        let inner_active = if self.bus_is_studio[bus_idx] || self.bus_is_sfz[bus_idx] {
            false
        } else {
            match &mut self.inner {
                SynthInner::SoundFont(bank) => {
                    if bus_idx >= bank.synths.len() || !bank.channel_used[bus_idx] {
                        false
                    } else {
                        bank.synths[bus_idx].render(&mut left[..frames], &mut right[..frames]);
                        true
                    }
                }
                SynthInner::Fallback(fb) => fb.render_channel_block(
                    bus_idx as u8,
                    &mut left[..frames],
                    &mut right[..frames],
                    sample_rate,
                ),
            }
        };
        sfz_active || studio_active || inner_active
    }

    /// Render all active buses summed into `left` and `right` (used by unit tests).
    pub fn render_stereo(&mut self, left: &mut [f32], right: &mut [f32], sample_rate: f32) {
        let frames = left.len().min(right.len());
        left[..frames].fill(0.0);
        right[..frames].fill(0.0);
        let mut bus_l = vec![0.0f32; frames];
        let mut bus_r = vec![0.0f32; frames];
        for bus in 0..MAX_FX_BUSES {
            bus_l.fill(0.0);
            bus_r.fill(0.0);
            if self.render_bus_stereo(bus, &mut bus_l, &mut bus_r, sample_rate) {
                for i in 0..frames {
                    left[i] += bus_l[i];
                    right[i] += bus_r[i];
                }
            }
        }
    }
}

/// Scans candidate directories in order and returns the first `.sf2` file found.
pub fn find_first_sf2(search_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in search_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut matches: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("sf2"))
                        .unwrap_or(false)
            })
            .collect();
        matches.sort();
        if let Some(first) = matches.into_iter().next() {
            return Some(first);
        }
    }
    None
}

/// Loads a `.sf2` SoundFont off the audio thread and creates a ready-to-render `SoundFontBank`,
/// also returning the shared `Arc<SoundFont>` ROM so offline MP3 export can reuse it without re-reading disk.
pub fn load_soundfont_synthesizer(
    path: &Path,
    sample_rate: u32,
) -> Result<(Box<SoundFontBank>, Arc<SoundFont>, SoundFontStatus), String> {
    let mut file =
        File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let sf = Arc::new(
        SoundFont::new(&mut file)
            .map_err(|e| format!("invalid SoundFont {}: {e}", path.display()))?,
    );
    let bank = SoundFontBank::new(&sf, sample_rate)?;

    let display_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("soundfont.sf2")
        .to_string();

    let presets = extract_soundfont_presets(&sf);
    let drum_kit_count = presets.iter().filter(|p| p.is_drum).count();
    let preset_count = presets.len();

    let status = SoundFontStatus::loaded(
        display_name,
        path.display().to_string(),
        preset_count,
        drum_kit_count,
    );
    Ok((Box::new(bank), sf, status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_directory_gracefully_returns_none() {
        let missing = vec![PathBuf::from("nonexistent_dir_for_harp_test")];
        assert!(find_first_sf2(&missing).is_none());
    }

    #[test]
    fn fallback_backend_renders_stereo_audio() {
        let mut backend = SynthBackend::fallback();
        backend.note_on(0, 60, 100, 0, 0, false, 48_000.0);
        let mut left = vec![0.0f32; 512];
        let mut right = vec![0.0f32; 512];
        backend.render_stereo(&mut left, &mut right, 48_000.0);
        let peak = left.iter().fold(0.0f32, |acc, &x| acc.max(x.abs()));
        assert!(peak > 0.05, "expected audible stereo peak, got {peak}");
        assert_eq!(left[100], right[100]);
    }

    #[test]
    fn sf2_reverb_send_zeroes_bass_drums_and_fx_reverb_buses() {
        assert_eq!(resolve_sf2_reverb_send(true, 0, false), 0); // Drums always dry internally
        assert_eq!(resolve_sf2_reverb_send(false, 33, false), 0); // Finger Bass always dry internally
        assert_eq!(resolve_sf2_reverb_send(false, 43, false), 0); // Contrabass always dry internally
        assert_eq!(resolve_sf2_reverb_send(false, 48, true), 0); // Strings with FX Rack Reverb -> 0
        assert_eq!(resolve_sf2_reverb_send(false, 0, false), 24); // Raw Piano without FX Reverb -> gentle 24
    }

    #[test]
    fn engine_supports_32_isolated_buses() {
        assert_eq!(MAX_FX_BUSES, 32);
        let mut backend = SynthBackend::fallback();
        backend.note_on(25, 64, 100, 0, 48, false, 48_000.0);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        assert!(backend.render_bus_stereo(25, &mut l, &mut r, 48_000.0));
        assert!(l.iter().any(|&s| s.abs() > 0.01));
    }

    #[test]
    fn sfz_bank_falls_back_to_gm_when_bus_has_no_sfz_loaded() {
        let mut backend = SynthBackend::fallback();
        backend.note_on(0, 60, 100, HARP_SFZ_BANK, 48, false, 48_000.0);
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        assert!(backend.render_bus_stereo(0, &mut l, &mut r, 48_000.0));
        assert!(l.iter().any(|&s| s.abs() > 0.01));
    }
}
