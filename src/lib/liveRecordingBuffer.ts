/**
 * Mutable, non-reactive ring/append buffer for live microphone recording peaks.
 * Keeps 30Hz+ mic waveform updates completely off Zustand and React's reconciler;
 * `LiveRecordingClipBlock` reads this buffer inside its own rAF loop.
 */
class LiveRecordingBuffer {
  clipId: string | null = null;
  durationSecs = 0;
  peaks: number[] = [];
  version = 0;

  reset(clipId: string): void {
    this.clipId = clipId;
    this.durationSecs = 0;
    this.peaks.length = 0;
    this.version += 1;
  }

  append(clipId: string, durationSecs: number, newPeaks: number[]): void {
    if (this.clipId !== clipId) return;
    this.durationSecs = durationSecs;
    for (let i = 0; i < newPeaks.length; i++) {
      this.peaks.push(newPeaks[i]);
    }
    this.version += 1;
  }

  clear(): void {
    this.clipId = null;
    this.durationSecs = 0;
    this.peaks.length = 0;
    this.version += 1;
  }
}

export const liveRecordingBuffer = new LiveRecordingBuffer();
