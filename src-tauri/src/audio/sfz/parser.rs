//! Pure-Rust SFZ v1 + practical SFZ v2 text preprocessor & parser.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

const MAX_INCLUDE_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfzLoopMode {
    NoLoop,
    OneShot,
    LoopContinuous,
    LoopSustain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfzTrigger {
    Attack,
    Release,
    First,
    Legato,
    ReleaseKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfzOffMode {
    Fast,
    Normal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SfzCcMod {
    pub opcode: String,
    pub cc: u8,
    pub value: f32,
    pub curve_idx: Option<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SfzRegionSpec {
    pub sample: PathBuf,
    pub lokey: u8,
    pub hikey: u8,
    pub pitch_keycenter: u8,
    pub lovel: u8,
    pub hivel: u8,
    pub amp_veltrack: f32,
    pub tune_cents: f32,
    pub transpose: i8,
    pub volume_db: f32,
    pub amplitude_pct: f32,
    pub pan: f32,
    pub offset: usize,
    pub end: Option<usize>,
    pub loop_mode: SfzLoopMode,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
    pub ampeg_attack: f32,
    pub ampeg_hold: f32,
    pub ampeg_decay: f32,
    pub ampeg_sustain: f32,
    pub ampeg_release: f32,
    pub trigger: SfzTrigger,
    pub group: Option<u32>,
    pub off_by: Option<u32>,
    pub off_mode: SfzOffMode,
    pub seq_length: u8,
    pub seq_position: u8,
    pub lorand: f32,
    pub hirand: f32,
    pub sw_lokey: Option<u8>,
    pub sw_hikey: Option<u8>,
    pub sw_last: Option<u8>,
    pub sw_default: Option<u8>,
    pub bend_up_cents: f32,
    pub bend_down_cents: f32,
    pub note_polyphony: Option<u8>,
    pub cutoff: Option<f32>,
    pub fil_veltrack: f32,
    pub cutoff_oncc: Vec<(u8, f32)>,
    pub ampeg_release_oncc: Vec<(u8, f32)>,
    pub cc_gates: Vec<(u8, f32, f32)>,
    pub cc_mods: Vec<SfzCcMod>,
}

#[derive(Debug, Clone)]
pub struct ParsedSfz {
    pub default_path: String,
    pub initial_cc: HashMap<u8, f32>,
    pub curves: HashMap<u16, Vec<(f32, f32)>>,
    pub regions: Vec<SfzRegionSpec>,
    pub ignored_opcodes: usize,
}

#[derive(Debug, Clone)]
struct RegionDraft {
    sample_raw: Option<String>,
    lokey: u8,
    hikey: u8,
    pitch_keycenter: Option<u8>,
    lovel: u8,
    hivel: u8,
    amp_veltrack: f32,
    tune_cents: f32,
    transpose: i8,
    volume_db: f32,
    amplitude_pct: f32,
    pan: f32,
    offset: usize,
    end: Option<usize>,
    loop_mode: SfzLoopMode,
    loop_start: Option<usize>,
    loop_end: Option<usize>,
    ampeg_attack: f32,
    ampeg_hold: f32,
    ampeg_decay: f32,
    ampeg_sustain: f32,
    ampeg_release: f32,
    trigger: SfzTrigger,
    group: Option<u32>,
    off_by: Option<u32>,
    off_mode: SfzOffMode,
    seq_length: u8,
    seq_position: u8,
    lorand: f32,
    hirand: f32,
    sw_lokey: Option<u8>,
    sw_hikey: Option<u8>,
    sw_last: Option<u8>,
    sw_default: Option<u8>,
    bend_up_cents: f32,
    bend_down_cents: f32,
    note_polyphony: Option<u8>,
    cutoff: Option<f32>,
    fil_veltrack: f32,
    cutoff_oncc: Vec<(u8, f32)>,
    ampeg_release_oncc: Vec<(u8, f32)>,
    locc: HashMap<u8, f32>,
    hicc: HashMap<u8, f32>,
    cc_mods: Vec<SfzCcMod>,
    cc_curves: HashMap<(String, u8), u16>,
}

impl Default for RegionDraft {
    fn default() -> Self {
        Self {
            sample_raw: None,
            lokey: 0,
            hikey: 127,
            pitch_keycenter: None,
            lovel: 0,
            hivel: 127,
            amp_veltrack: 100.0,
            tune_cents: 0.0,
            transpose: 0,
            volume_db: 0.0,
            amplitude_pct: 100.0,
            pan: 0.0,
            offset: 0,
            end: None,
            loop_mode: SfzLoopMode::NoLoop,
            loop_start: None,
            loop_end: None,
            ampeg_attack: 0.002,
            ampeg_hold: 0.0,
            ampeg_decay: 0.0,
            ampeg_sustain: 100.0,
            ampeg_release: 0.15,
            trigger: SfzTrigger::Attack,
            group: None,
            off_by: None,
            off_mode: SfzOffMode::Fast,
            seq_length: 1,
            seq_position: 1,
            lorand: 0.0,
            hirand: 1.0,
            sw_lokey: None,
            sw_hikey: None,
            sw_last: None,
            sw_default: None,
            bend_up_cents: 200.0,
            bend_down_cents: -200.0,
            note_polyphony: None,
            cutoff: None,
            fil_veltrack: 0.0,
            cutoff_oncc: Vec::new(),
            ampeg_release_oncc: Vec::new(),
            locc: HashMap::new(),
            hicc: HashMap::new(),
            cc_mods: Vec::new(),
            cc_curves: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Control,
    Global,
    Master,
    Group,
    Region,
    Curve,
    Unknown,
}

/// Parse an SFZ note name (`c4` = 60, `c-1` = 0, `f#4` / `gb4` = 66) or MIDI number (`0..=127`).
pub fn parse_note_name(token: &str) -> Option<u8> {
    let s = token.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<u8>() {
        if n <= 127 {
            return Some(n);
        }
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let base_semi: i32 = match bytes[0] {
        b'c' => 0,
        b'd' => 2,
        b'e' => 4,
        b'f' => 5,
        b'g' => 7,
        b'a' => 9,
        b'b' => 11,
        _ => return None,
    };
    let mut idx = 1;
    let mut accidental = 0i32;
    if idx < bytes.len() {
        match bytes[idx] {
            b'#' => {
                accidental = 1;
                idx += 1;
            }
            b'b' => {
                accidental = -1;
                idx += 1;
            }
            _ => {}
        }
    }
    let oct_str = std::str::from_utf8(&bytes[idx..]).ok()?;
    let octave: i32 = oct_str.parse().ok()?;
    let midi = (octave + 1) * 12 + base_semi + accidental;
    if (0..=127).contains(&midi) {
        Some(midi as u8)
    } else {
        None
    }
}

fn normalize_slashes(raw: &str) -> String {
    raw.replace('\\', "/")
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn ensure_within_pack_root(candidate: &Path, pack_root_canon: &Path) -> Result<PathBuf, String> {
    if candidate.exists() {
        let canon = candidate
            .canonicalize()
            .map_err(|e| format!("Failed to canonicalize '{}': {e}", candidate.display()))?;
        if !canon.starts_with(pack_root_canon) {
            return Err(format!(
                "Path '{}' escapes pack root '{}'",
                candidate.display(),
                pack_root_canon.display()
            ));
        }
        return Ok(canon);
    }

    let lex = normalize_lexical(candidate);
    if lex.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "Path '{}' escapes pack root '{}'",
            candidate.display(),
            pack_root_canon.display()
        ));
    }
    let mut probe = lex.as_path();
    while let Some(parent) = probe.parent() {
        if parent.exists() {
            let parent_canon = parent
                .canonicalize()
                .map_err(|e| format!("Failed to canonicalize '{}': {e}", parent.display()))?;
            if !parent_canon.starts_with(pack_root_canon) {
                return Err(format!(
                    "Path '{}' escapes pack root '{}'",
                    candidate.display(),
                    pack_root_canon.display()
                ));
            }
            break;
        }
        probe = parent;
    }
    Ok(lex)
}

fn strip_line_comment(line: &str) -> &str {
    if let Some(pos) = line.find("//") {
        &line[..pos]
    } else {
        line
    }
}

fn expand_defines(text: &str, defines: &HashMap<String, String>) -> String {
    if defines.is_empty() || !text.contains('$') {
        return text.to_string();
    }
    let mut keys: Vec<&String> = defines.keys().collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    let mut out = text.to_string();
    for key in keys {
        if let Some(val) = defines.get(key) {
            if out.contains(key.as_str()) {
                out = out.replace(key.as_str(), val);
            }
        }
    }
    out
}

fn preprocess_sfz_recursive(
    file_path: &Path,
    pack_root_canon: &Path,
    active_stack: &mut HashSet<PathBuf>,
    depth: usize,
    defines: &mut HashMap<String, String>,
    out_lines: &mut Vec<(PathBuf, String)>,
) -> Result<(), String> {
    if depth > MAX_INCLUDE_DEPTH {
        return Err(format!(
            "SFZ #include depth exceeded {MAX_INCLUDE_DEPTH} at '{}'",
            file_path.display()
        ));
    }
    let canon = ensure_within_pack_root(file_path, pack_root_canon)?;
    if !canon.is_file() {
        return Err(format!("SFZ file does not exist: '{}'", canon.display()));
    }
    if !active_stack.insert(canon.clone()) {
        return Err(format!(
            "Cyclic SFZ #include detected for '{}'",
            canon.display()
        ));
    }

    let content = std::fs::read_to_string(&canon)
        .map_err(|e| format!("Failed reading SFZ '{}': {e}", canon.display()))?;
    let base_dir = canon
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| pack_root_canon.to_path_buf());

    for raw_line in content.lines() {
        let stripped = strip_line_comment(raw_line).trim();
        if stripped.is_empty() {
            continue;
        }
        if let Some(rest) = stripped.strip_prefix("#define") {
            let trimmed = rest.trim();
            if let Some((key, val)) = split_first_whitespace(trimmed) {
                if key.starts_with('$') {
                    defines.insert(key.to_string(), val.trim().to_string());
                }
            }
            continue;
        }
        if let Some(rest) = stripped.strip_prefix("#include") {
            let expanded = expand_defines(rest.trim(), defines);
            let inc_raw = expanded.trim().trim_matches('"').trim_matches('\'').trim();
            if inc_raw.is_empty() {
                return Err(format!("Empty #include in '{}'", canon.display()));
            }
            let inc_norm = normalize_slashes(inc_raw);
            let inc_path = base_dir.join(Path::new(&inc_norm));
            preprocess_sfz_recursive(
                &inc_path,
                pack_root_canon,
                active_stack,
                depth + 1,
                defines,
                out_lines,
            )?;
            continue;
        }
        let expanded = expand_defines(stripped, defines);
        out_lines.push((base_dir.clone(), expanded));
    }

    active_stack.remove(&canon);
    Ok(())
}

fn split_first_whitespace(s: &str) -> Option<(&str, &str)> {
    let mut split_idx = None;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() {
            split_idx = Some(i);
            break;
        }
    }
    split_idx.map(|idx| (&s[..idx], s[idx..].trim_start()))
}

fn is_opcode_key_char(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
}

fn find_next_opcode_start(s: &str, from: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'<' {
                return Some(j);
            }
            let key_start = j;
            while j < bytes.len() && is_opcode_key_char(bytes[j]) {
                j += 1;
            }
            if j > key_start && j < bytes.len() && bytes[j] == b'=' {
                return Some(key_start);
            }
        }
        i += 1;
    }
    None
}

#[derive(Debug)]
enum Token {
    Header(String),
    Opcode(String, String),
}

fn tokenize_sfz_line(line: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'<' {
            if let Some(rel_end) = line[i..].find('>') {
                let header = line[i + 1..i + rel_end].trim().to_ascii_lowercase();
                tokens.push(Token::Header(header));
                i = i + rel_end + 1;
                continue;
            } else {
                break;
            }
        }
        if let Some(eq_rel) = line[i..].find('=') {
            let eq_idx = i + eq_rel;
            let key = line[i..eq_idx].trim().to_ascii_lowercase();
            let val_start = eq_idx + 1;
            let next_start = if key == "sample" || key == "default_path" {
                find_next_opcode_start(line, val_start)
            } else {
                let mut k = val_start;
                while k < bytes.len() && !bytes[k].is_ascii_whitespace() && bytes[k] != b'<' {
                    k += 1;
                }
                if k < bytes.len() {
                    Some(k)
                } else {
                    None
                }
            };
            let val_end = next_start.unwrap_or(bytes.len());
            let val = line[val_start..val_end].trim().to_string();
            tokens.push(Token::Opcode(key, val));
            i = val_end;
        } else {
            break;
        }
    }
    tokens
}

fn parse_cc_suffix(key: &str, prefix: &str) -> Option<u8> {
    key.strip_prefix(prefix)?.parse::<u8>().ok().filter(|&cc| cc <= 127)
}

fn parse_oncc_opcode(key: &str) -> Option<(&str, u8)> {
    if let Some(idx) = key.find("_oncc") {
        let base = &key[..idx];
        let cc = key[idx + 5..].parse::<u8>().ok().filter(|&c| c <= 127)?;
        return Some((base, cc));
    }
    if let Some(idx) = key.find("_cc") {
        let base = &key[..idx];
        if !base.is_empty() {
            let cc = key[idx + 3..].parse::<u8>().ok().filter(|&c| c <= 127)?;
            return Some((base, cc));
        }
    }
    None
}

fn parse_curvecc_opcode(key: &str) -> Option<(&str, u8)> {
    let idx = key.find("_curvecc")?;
    let base = &key[..idx];
    let cc = key[idx + 8..].parse::<u8>().ok().filter(|&c| c <= 127)?;
    Some((base, cc))
}

fn apply_region_opcode(draft: &mut RegionDraft, key: &str, val: &str, ignored_opcodes: &mut usize) {
    match key {
        "sample" => draft.sample_raw = Some(val.to_string()),
        "key" => {
            if let Some(n) = parse_note_name(val) {
                draft.lokey = n;
                draft.hikey = n;
                draft.pitch_keycenter = Some(n);
            }
        }
        "lokey" => {
            if let Some(n) = parse_note_name(val) {
                draft.lokey = n;
            }
        }
        "hikey" => {
            if let Some(n) = parse_note_name(val) {
                draft.hikey = n;
            }
        }
        "pitch_keycenter" => {
            if let Some(n) = parse_note_name(val) {
                draft.pitch_keycenter = Some(n);
            }
        }
        "lovel" => {
            if let Ok(v) = val.parse::<u8>() {
                draft.lovel = v.min(127);
            }
        }
        "hivel" => {
            if let Ok(v) = val.parse::<u8>() {
                draft.hivel = v.min(127);
            }
        }
        "amp_veltrack" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.amp_veltrack = v.clamp(-100.0, 100.0);
                }
            }
        }
        "tune" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.tune_cents = v.clamp(-2400.0, 2400.0);
                }
            }
        }
        "transpose" => {
            if let Ok(v) = val.parse::<i8>() {
                draft.transpose = v;
            }
        }
        "volume" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.volume_db = v.clamp(-144.0, 24.0);
                }
            }
        }
        "amplitude" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.amplitude_pct = v.clamp(0.0, 400.0);
                }
            }
        }
        "pan" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.pan = (v / 100.0).clamp(-1.0, 1.0);
                }
            }
        }
        "offset" => {
            if let Ok(v) = val.parse::<usize>() {
                draft.offset = v;
            }
        }
        "end" => {
            if let Ok(v) = val.parse::<usize>() {
                draft.end = Some(v);
            }
        }
        "loop_mode" => match val.to_ascii_lowercase().as_str() {
            "no_loop" => draft.loop_mode = SfzLoopMode::NoLoop,
            "one_shot" => draft.loop_mode = SfzLoopMode::OneShot,
            "loop_continuous" => draft.loop_mode = SfzLoopMode::LoopContinuous,
            "loop_sustain" => draft.loop_mode = SfzLoopMode::LoopSustain,
            _ => {}
        },
        "loop_start" | "loopstart" => {
            if let Ok(v) = val.parse::<usize>() {
                draft.loop_start = Some(v);
            }
        }
        "loop_end" | "loopend" => {
            if let Ok(v) = val.parse::<usize>() {
                draft.loop_end = Some(v);
            }
        }
        "ampeg_attack" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.ampeg_attack = v.clamp(0.0005, 30.0);
                }
            }
        }
        "ampeg_hold" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.ampeg_hold = v.clamp(0.0, 30.0);
                }
            }
        }
        "ampeg_decay" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.ampeg_decay = v.clamp(0.0, 60.0);
                }
            }
        }
        "ampeg_sustain" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.ampeg_sustain = v.clamp(0.0, 100.0);
                }
            }
        }
        "ampeg_release" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.ampeg_release = v.clamp(0.002, 60.0);
                }
            }
        }
        "trigger" => match val.to_ascii_lowercase().as_str() {
            "attack" => draft.trigger = SfzTrigger::Attack,
            "release" => draft.trigger = SfzTrigger::Release,
            "first" => draft.trigger = SfzTrigger::First,
            "legato" => draft.trigger = SfzTrigger::Legato,
            "release_key" => draft.trigger = SfzTrigger::ReleaseKey,
            _ => {}
        },
        "group" => {
            if let Ok(v) = val.parse::<u32>() {
                draft.group = Some(v);
            }
        }
        "off_by" => {
            if let Ok(v) = val.parse::<u32>() {
                draft.off_by = Some(v);
            }
        }
        "off_mode" => match val.to_ascii_lowercase().as_str() {
            "fast" => draft.off_mode = SfzOffMode::Fast,
            "normal" => draft.off_mode = SfzOffMode::Normal,
            _ => {}
        },
        "seq_length" => {
            if let Ok(v) = val.parse::<u8>() {
                draft.seq_length = v.max(1);
            }
        }
        "seq_position" => {
            if let Ok(v) = val.parse::<u8>() {
                draft.seq_position = v.max(1);
            }
        }
        "lorand" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.lorand = v.clamp(0.0, 1.0);
                }
            }
        }
        "hirand" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.hirand = v.clamp(0.0, 1.0);
                }
            }
        }
        "sw_lokey" => {
            draft.sw_lokey = parse_note_name(val);
        }
        "sw_hikey" => {
            draft.sw_hikey = parse_note_name(val);
        }
        "sw_last" => {
            draft.sw_last = parse_note_name(val);
        }
        "sw_default" => {
            draft.sw_default = parse_note_name(val);
        }
        "bend_up" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.bend_up_cents = v.clamp(-2400.0, 2400.0);
                }
            }
        }
        "bend_down" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.bend_down_cents = v.clamp(-2400.0, 2400.0);
                }
            }
        }
        "note_polyphony" => {
            if let Ok(v) = val.parse::<u8>() {
                draft.note_polyphony = Some(v);
            }
        }
        "cutoff" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() && v > 0.0 {
                    draft.cutoff = Some(v.clamp(20.0, 22_000.0));
                }
            }
        }
        "fil_veltrack" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    draft.fil_veltrack = v.clamp(-9600.0, 9600.0);
                }
            }
        }
        _ => {
            if let Some(cc) = parse_cc_suffix(key, "locc") {
                if let Ok(v) = val.parse::<f32>() {
                    draft.locc.insert(cc, (v / 127.0).clamp(0.0, 1.0));
                }
            } else if let Some(cc) = parse_cc_suffix(key, "hicc") {
                if let Ok(v) = val.parse::<f32>() {
                    draft.hicc.insert(cc, (v / 127.0).clamp(0.0, 1.0));
                }
            } else if let Some((base, cc)) = parse_oncc_opcode(key) {
                if let Ok(v) = val.parse::<f32>() {
                    if base == "cutoff" {
                        draft.cutoff_oncc.push((cc, v));
                    } else if base == "ampeg_release" {
                        draft.ampeg_release_oncc.push((cc, v));
                    } else {
                        draft.cc_mods.push(SfzCcMod {
                            opcode: base.to_string(),
                            cc,
                            value: v,
                            curve_idx: draft.cc_curves.get(&(base.to_string(), cc)).copied(),
                        });
                    }
                }
            } else if let Some((base, cc)) = parse_curvecc_opcode(key) {
                if let Ok(cidx) = val.parse::<u16>() {
                    draft.cc_curves.insert((base.to_string(), cc), cidx);
                    for m in &mut draft.cc_mods {
                        if m.opcode == base && m.cc == cc {
                            m.curve_idx = Some(cidx);
                        }
                    }
                }
            } else {
                *ignored_opcodes += 1;
            }
        }
    }
}

fn finalize_region(
    draft: &RegionDraft,
    sfz_dir: &Path,
    default_path: &str,
    pack_root_canon: &Path,
) -> Result<Option<SfzRegionSpec>, String> {
    let Some(sample_raw) = draft.sample_raw.as_ref() else {
        return Ok(None);
    };
    let clean_sample = normalize_slashes(sample_raw);
    if clean_sample.is_empty() {
        return Ok(None);
    }
    let clean_default = normalize_slashes(default_path);
    let mut joined = sfz_dir.to_path_buf();
    if !clean_default.is_empty() {
        joined = joined.join(Path::new(&clean_default));
    }
    joined = joined.join(Path::new(&clean_sample));
    let sample_path = ensure_within_pack_root(&joined, pack_root_canon)?;

    let mut cc_keys: HashSet<u8> = HashSet::new();
    cc_keys.extend(draft.locc.keys().copied());
    cc_keys.extend(draft.hicc.keys().copied());
    let mut cc_gates: Vec<(u8, f32, f32)> = cc_keys
        .into_iter()
        .map(|cc| {
            let lo = draft.locc.get(&cc).copied().unwrap_or(0.0);
            let hi = draft.hicc.get(&cc).copied().unwrap_or(1.0);
            (cc, lo, hi)
        })
        .collect();
    cc_gates.sort_by_key(|g| g.0);

    let lo = draft.lokey.min(draft.hikey);
    let hi = draft.hikey.max(draft.lokey);
    let pitch_keycenter = draft
        .pitch_keycenter
        .unwrap_or(if lo == hi { lo } else { 60 });
    Ok(Some(SfzRegionSpec {
        sample: sample_path,
        lokey: lo,
        hikey: hi,
        pitch_keycenter,
        lovel: draft.lovel.min(draft.hivel),
        hivel: draft.hivel.max(draft.lovel),
        amp_veltrack: draft.amp_veltrack,
        tune_cents: draft.tune_cents,
        transpose: draft.transpose,
        volume_db: draft.volume_db,
        amplitude_pct: draft.amplitude_pct,
        pan: draft.pan,
        offset: draft.offset,
        end: draft.end,
        loop_mode: draft.loop_mode,
        loop_start: draft.loop_start,
        loop_end: draft.loop_end,
        ampeg_attack: draft.ampeg_attack,
        ampeg_hold: draft.ampeg_hold,
        ampeg_decay: draft.ampeg_decay,
        ampeg_sustain: draft.ampeg_sustain,
        ampeg_release: draft.ampeg_release,
        trigger: draft.trigger,
        group: draft.group,
        off_by: draft.off_by,
        off_mode: draft.off_mode,
        seq_length: draft.seq_length.max(1),
        seq_position: draft.seq_position.max(1),
        lorand: draft.lorand,
        hirand: draft.hirand,
        sw_lokey: draft.sw_lokey,
        sw_hikey: draft.sw_hikey,
        sw_last: draft.sw_last,
        sw_default: draft.sw_default,
        bend_up_cents: draft.bend_up_cents,
        bend_down_cents: draft.bend_down_cents,
        note_polyphony: draft.note_polyphony,
        cutoff: draft.cutoff,
        fil_veltrack: draft.fil_veltrack,
        cutoff_oncc: draft.cutoff_oncc.clone(),
        ampeg_release_oncc: draft.ampeg_release_oncc.clone(),
        cc_gates,
        cc_mods: draft.cc_mods.clone(),
    }))
}

pub fn parse_sfz_file(sfz_path: &Path, pack_root: &Path) -> Result<ParsedSfz, String> {
    let pack_root_canon = pack_root
        .canonicalize()
        .map_err(|e| format!("Invalid pack root '{}': {e}", pack_root.display()))?;
    let mut active_stack = HashSet::new();
    let mut defines = HashMap::new();
    let mut lines = Vec::new();
    preprocess_sfz_recursive(
        sfz_path,
        &pack_root_canon,
        &mut active_stack,
        0,
        &mut defines,
        &mut lines,
    )?;

    let main_dir = sfz_path
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| pack_root_canon.clone());

    let mut default_path = String::new();
    let mut initial_cc = HashMap::new();
    let mut curves: HashMap<u16, Vec<(f32, f32)>> = HashMap::new();
    let mut regions = Vec::new();
    let mut ignored_opcodes = 0usize;

    let mut section = Section::Region;
    let mut global_draft = RegionDraft::default();
    let mut master_draft = global_draft.clone();
    let mut group_draft = master_draft.clone();
    let mut region_draft = group_draft.clone();
    let mut region_dir = main_dir.clone();
    let mut has_open_region = false;
    let mut current_curve_idx: u16 = 0;

    for (line_dir, line) in lines {
        for tok in tokenize_sfz_line(&line) {
            match tok {
                Token::Header(h) => {
                    if has_open_region {
                        if let Some(spec) = finalize_region(
                            &region_draft,
                            &region_dir,
                            &default_path,
                            &pack_root_canon,
                        )? {
                            regions.push(spec);
                        }
                        has_open_region = false;
                    }
                    match h.as_str() {
                        "control" => section = Section::Control,
                        "global" => {
                            section = Section::Global;
                            global_draft = RegionDraft::default();
                            master_draft = global_draft.clone();
                            group_draft = master_draft.clone();
                        }
                        "master" => {
                            section = Section::Master;
                            master_draft = global_draft.clone();
                            group_draft = master_draft.clone();
                        }
                        "group" => {
                            section = Section::Group;
                            group_draft = master_draft.clone();
                        }
                        "region" => {
                            section = Section::Region;
                            region_draft = group_draft.clone();
                            region_dir = line_dir.clone();
                            has_open_region = true;
                        }
                        "curve" => {
                            section = Section::Curve;
                        }
                        _ => {
                            section = Section::Unknown;
                        }
                    }
                }
                Token::Opcode(key, val) => match section {
                    Section::Unknown => {}
                    Section::Control => {
                        if key == "default_path" {
                            default_path = normalize_slashes(&val);
                        } else if let Some(cc) = parse_cc_suffix(&key, "set_cc") {
                            if let Ok(v) = val.parse::<f32>() {
                                initial_cc.insert(cc, (v / 127.0).clamp(0.0, 1.0));
                            }
                        } else if let Some(cc) = parse_cc_suffix(&key, "set_hdcc") {
                            if let Ok(v) = val.parse::<f32>() {
                                initial_cc.insert(cc, v.clamp(0.0, 1.0));
                            }
                        } else {
                            ignored_opcodes += 1;
                        }
                    }
                    Section::Global => {
                        apply_region_opcode(&mut global_draft, &key, &val, &mut ignored_opcodes);
                        master_draft = global_draft.clone();
                        group_draft = master_draft.clone();
                    }
                    Section::Master => {
                        apply_region_opcode(&mut master_draft, &key, &val, &mut ignored_opcodes);
                        group_draft = master_draft.clone();
                    }
                    Section::Group => {
                        apply_region_opcode(&mut group_draft, &key, &val, &mut ignored_opcodes);
                    }
                    Section::Region => {
                        if !has_open_region {
                            region_draft = group_draft.clone();
                            region_dir = line_dir.clone();
                            has_open_region = true;
                        }
                        apply_region_opcode(&mut region_draft, &key, &val, &mut ignored_opcodes);
                    }
                    Section::Curve => {
                        if key == "curve_index" {
                            if let Ok(idx) = val.parse::<u16>() {
                                current_curve_idx = idx;
                                curves.entry(idx).or_default();
                            }
                        } else if let Some(rest) = key.strip_prefix('v') {
                            if let Ok(step) = rest.parse::<u16>() {
                                if let Ok(v) = val.parse::<f32>() {
                                    let x = (step as f32 / 127.0).clamp(0.0, 1.0);
                                    let entry = curves.entry(current_curve_idx).or_default();
                                    entry.push((x, v));
                                    entry.sort_by(|a, b| a.0.total_cmp(&b.0));
                                }
                            }
                        } else {
                            ignored_opcodes += 1;
                        }
                    }
                },
            }
        }
    }

    if has_open_region {
        if let Some(spec) =
            finalize_region(&region_draft, &region_dir, &default_path, &pack_root_canon)?
        {
            regions.push(spec);
        }
    }

    Ok(ParsedSfz {
        default_path,
        initial_cc,
        curves,
        regions,
        ignored_opcodes,
    })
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

    #[test]
    fn parses_defines_includes_backslashes_and_hierarchy() {
        let tmp = tempfile_dir("sfz_hier");
        std::fs::write(
            tmp.join("inc.sfz"),
            "<group> lokey=c3 hikey=c4 ampeg_release=0.45\n<region> sample=A0v1.$EXT pitch_keycenter=c3 seq_length=2 seq_position=1\n",
        )
        .unwrap();
        let main = tmp.join("main.sfz");
        std::fs::write(
            &main,
            "#define $EXT flac\n<control>\ndefault_path=Samples\\\nset_cc7=100\n<global> loop_mode=one_shot\n#include \"inc.sfz\"\n",
        )
        .unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        assert_eq!(parsed.regions.len(), 1);
        let r = &parsed.regions[0];
        assert_eq!(r.lokey, 48);
        assert_eq!(r.hikey, 60);
        assert_eq!(r.pitch_keycenter, 48);
        assert_eq!(r.seq_length, 2);
        assert_eq!(r.seq_position, 1);
        assert_eq!(r.loop_mode, SfzLoopMode::OneShot);
        assert!(r.sample.ends_with(Path::new("Samples").join("A0v1.flac")));
        assert!((parsed.initial_cc[&7] - 100.0 / 127.0).abs() < 1e-4);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_cc_gates_mods_choke_and_keyswitches() {
        let tmp = tempfile_dir("sfz_v2");
        let main = tmp.join("kit.sfz");
        std::fs::write(
            &main,
            "<group> group=1 off_by=1 off_mode=fast sw_lokey=24 sw_hikey=25 sw_default=24\n\
             <region> key=46 sample=oh.wav sw_last=24 locc64=64 hicc64=127 amplitude_oncc11=100 unknown_aria_op=1\n",
        )
        .unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        let r = &parsed.regions[0];
        assert_eq!(r.lokey, 46);
        assert_eq!(r.hikey, 46);
        assert_eq!(r.group, Some(1));
        assert_eq!(r.off_by, Some(1));
        assert_eq!(r.off_mode, SfzOffMode::Fast);
        assert_eq!(r.sw_last, Some(24));
        assert_eq!(r.cc_gates.len(), 1);
        assert_eq!(r.cc_mods.len(), 1);
        assert_eq!(parsed.ignored_opcodes, 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_cyclic_include_and_pack_root_escape() {
        let tmp = tempfile_dir("sfz_sec");
        let a = tmp.join("a.sfz");
        let b = tmp.join("b.sfz");
        std::fs::write(&a, "#include \"b.sfz\"\n").unwrap();
        std::fs::write(&b, "#include \"a.sfz\"\n").unwrap();
        assert!(parse_sfz_file(&a, &tmp).is_err());

        let esc = tmp.join("esc.sfz");
        std::fs::write(&esc, "#include \"../../outside.sfz\"\n").unwrap();
        assert!(parse_sfz_file(&esc, &tmp).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn subdir_include_resolves_relative_sample_and_unknown_header_isolates_opcodes() {
        let tmp = tempfile_dir("sfz_subinc");
        std::fs::create_dir_all(tmp.join("sub")).unwrap();
        std::fs::write(
            tmp.join("sub").join("kit.sfz"),
            "<effect> type=reverb volume=-99\n<region> key=60 sample=hit.wav\n",
        )
        .unwrap();
        let main = tmp.join("main.sfz");
        std::fs::write(&main, "#include \"sub/kit.sfz\"\n").unwrap();

        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        assert_eq!(parsed.regions.len(), 1);
        assert!(parsed.regions[0].sample.ends_with(Path::new("sub").join("hit.wav")));
        assert_eq!(parsed.regions[0].volume_db, 0.0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_filter_cutoff_veltrack_and_release_oncc_opcodes() {
        let tmp = tempfile_dir("sfz_filter");
        let main = tmp.join("strings.sfz");
        std::fs::write(
            &main,
            "<region> key=60 sample=str.wav cutoff=2400 fil_veltrack=3600 cutoff_oncc11=2400 ampeg_release_oncc64=0.45\n",
        )
        .unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        let r = &parsed.regions[0];
        assert_eq!(r.cutoff, Some(2400.0));
        assert_eq!(r.fil_veltrack, 3600.0);
        assert_eq!(r.cutoff_oncc, vec![(11, 2400.0)]);
        assert_eq!(r.ampeg_release_oncc, vec![(64, 0.45)]);
        assert_eq!(parsed.ignored_opcodes, 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn omitted_pitch_keycenter_defaults_to_c4_for_multikey_regions() {
        let tmp = tempfile_dir("sfz_pkc");
        let main = tmp.join("viola.sfz");
        std::fs::write(
            &main,
            "<region> lokey=b3 hikey=c#4 sample=Violas_c4.flac\n\
             <region> lokey=38 hikey=38 sample=snare.flac\n",
        )
        .unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        assert_eq!(parsed.regions.len(), 2);
        // SFZ spec default pitch_keycenter=60 (C4) for multi-key regions (fixes VPO3 Violas_c4)
        assert_eq!(parsed.regions[0].pitch_keycenter, 60);
        // Single-key drum/percussion mapping without key= keeps its single key
        assert_eq!(parsed.regions[1].pitch_keycenter, 38);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
