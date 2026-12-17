import { audioApi } from "./audioApi";
import type { TransportSnapshot } from "../types/daw";

type BeatListener = (beat: number) => void;

/**
 * High-frequency playback clock completely outside React state.
 * Drives the 60fps playhead transform and Bar:Beat readout directly via DOM refs
 * while staying phase-locked to the Rust cpal audio engine.
 */
class PlaybackClock {
  private anchorBeat = 0;
  private anchorTimeMs = performance.now();
  private bpm = 120;
  private isPlaying = false;
  private loopEnabled = false;
  private loopStartBeat = 0;
  private loopEndBeat = 16;
  private rafId: number | null = null;
  private syncTimerId: number | null = null;
  private syncInFlight = false;
  private listeners = new Set<BeatListener>();

  subscribe(listener: BeatListener): () => void {
    this.listeners.add(listener);
    listener(this.getBeat());
    return () => {
      this.listeners.delete(listener);
    };
  }

  getBeat(): number {
    if (!this.isPlaying) {
      return this.anchorBeat;
    }
    const elapsedMs = performance.now() - this.anchorTimeMs;
    let beat = Math.max(0, this.anchorBeat + (elapsedMs * this.bpm) / 60_000);
    if (
      this.loopEnabled &&
      this.loopEndBeat > this.loopStartBeat &&
      beat >= this.loopEndBeat
    ) {
      const len = this.loopEndBeat - this.loopStartBeat;
      beat = this.loopStartBeat + ((beat - this.loopStartBeat) % len);
    }
    return beat;
  }

  applySnapshot(snapshot: TransportSnapshot): void {
    this.anchorBeat = snapshot.beatPosition;
    this.anchorTimeMs = performance.now();
    this.bpm = snapshot.bpm;
    this.isPlaying = snapshot.isPlaying;
    this.loopEnabled = snapshot.loopEnabled ?? this.loopEnabled;
    this.loopStartBeat = snapshot.loopStartBeat ?? this.loopStartBeat;
    this.loopEndBeat = snapshot.loopEndBeat ?? this.loopEndBeat;

    this.notify(this.anchorBeat);

    if (this.isPlaying) {
      this.startLoop();
    } else {
      this.stopLoop();
    }
  }

  setLocalBeat(beat: number): void {
    this.anchorBeat = Math.max(0, beat);
    this.anchorTimeMs = performance.now();
    this.notify(this.anchorBeat);
  }

  private notify(beat: number): void {
    for (const fn of this.listeners) {
      fn(beat);
    }
  }

  private startLoop(): void {
    if (this.rafId === null) {
      const tick = () => {
        if (!this.isPlaying) {
          this.rafId = null;
          return;
        }
        this.notify(this.getBeat());
        this.rafId = window.requestAnimationFrame(tick);
      };
      this.rafId = window.requestAnimationFrame(tick);
    }

    if (this.syncTimerId === null) {
      this.syncTimerId = window.setInterval(() => {
        if (!this.isPlaying || this.syncInFlight) return;
        this.syncInFlight = true;
        audioApi
          .getSnapshot()
          .then((snap) => {
            if (!snap.isPlaying) {
              this.applySnapshot(snap);
              return;
            }
            // Gently phase-lock to Rust's authoritative audio-thread beat cursor
            this.anchorBeat = snap.beatPosition;
            this.anchorTimeMs = performance.now();
            this.bpm = snap.bpm;
            this.loopEnabled = snap.loopEnabled ?? this.loopEnabled;
            this.loopStartBeat = snap.loopStartBeat ?? this.loopStartBeat;
            this.loopEndBeat = snap.loopEndBeat ?? this.loopEndBeat;
          })
          .catch(() => {
            // Ignore transient poll failure
          })
          .finally(() => {
            this.syncInFlight = false;
          });
      }, 125);
    }
  }

  private stopLoop(): void {
    if (this.rafId !== null) {
      window.cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    if (this.syncTimerId !== null) {
      window.clearInterval(this.syncTimerId);
      this.syncTimerId = null;
    }
  }
}

export const playbackClock = new PlaybackClock();

/** Formats a 0-based beat float into beginner-friendly `Bar : Beat . Step` (4/4 time). */
export function formatBarBeat(beat: number): string {
  const safe = Math.max(0, beat);
  const totalWholeBeats = Math.floor(safe);
  const bar = Math.floor(totalWholeBeats / 4) + 1;
  const beatInBar = (totalWholeBeats % 4) + 1;
  const sixteenth = Math.floor((safe - totalWholeBeats) * 4) + 1;
  return `${bar}:${beatInBar}.${sixteenth}`;
}
