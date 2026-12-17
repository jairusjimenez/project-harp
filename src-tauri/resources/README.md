# Project Harp — SoundFont Resources

Drop any General MIDI `.sf2` SoundFont file into this folder to unlock full realistic instruments via `rustysynth` (for example `GeneralUser_GS.sf2` or `MuseScore_General.sf2`).

On startup, Project Harp automatically scans this directory (and the bundled Tauri resources directory in production builds) and loads the first `.sf2` file it finds.

If no `.sf2` file is placed here yet, Project Harp seamlessly uses its built-in 32-voice polyphonic ADSR fallback synthesizer so every instrument category (Drums, Piano, Acoustic Guitar, Electric Guitar, Bass, Synth, and Strings) works out of the box.
