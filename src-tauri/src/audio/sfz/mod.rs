//! Pure-Rust SFZ v1 + practical SFZ v2 multi-sample engine.

pub mod loader;
pub mod parser;
pub mod voice;

pub use loader::{SfzInstrument, SfzRegion, SfzRegistry, SfzSample, SfzVoiceProfile};
pub use voice::{SfzEngine, MAX_SFZ_VOICES};

use std::sync::Arc;

pub const HARP_SFZ_BANK: u16 = 130;
pub type SfzBusUpdate = (usize, Option<Arc<SfzInstrument>>);
