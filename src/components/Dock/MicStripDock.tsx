import { useEffect, useRef, useState } from "react";
import { Headphones, Mic, RefreshCw, RotateCcw } from "lucide-react";
import { audioApi, isTauriRuntime } from "../../lib/audioApi";
import { useDawStore } from "../../store/useDawStore";
import type { MicMeterSnapshot, Track } from "../../types/daw";

interface MicStripDockProps {
  track: Track;
}

const METER_SEGMENTS = 24;

export function MicStripDock({ track }: MicStripDockProps) {
  const updateTrackMic = useDawStore((s) => s.updateTrackMic);
  const micDevices = useDawStore((s) => s.micDevices);
  const refreshMicDevices = useDawStore((s) => s.refreshMicDevices);
  const selectMicDevice = useDawStore((s) => s.selectMicDevice);
  const isRecording = useDawStore((s) => s.isRecording);
  const isPlaying = useDawStore((s) => s.isPlaying);
  const inputLatencyOffsetMs = useDawStore((s) => s.inputLatencyOffsetMs);

  const { armed, monitor, gain, inputDevice, latencyOffsetMs } = track.mic;

  const [activeDeviceName, setActiveDeviceName] = useState<string | null>(null);
  const [micError, setMicError] = useState<string | null>(null);
  const [clipping, setClipping] = useState(false);

  const segRefs = useRef<Array<HTMLDivElement | null>>([]);
  const clipRef = useRef(false);
  const clipHoldUntilRef = useRef(0);

  // Sync current track mic gain & FX-bus monitor setting to Rust when opening the Mic dock.
  useEffect(() => {
    audioApi.setMicSettings(gain, monitor, monitor ? track.midiChannel : null);
  }, [gain, monitor, track.midiChannel]);

  // Subscribe to ~30fps live mic-meter events (zero React re-renders on level bars),
  // with an initial getMicMeter fetch and browser-preview polling fallback.
  useEffect(() => {
    let cancelled = false;
    let timer: number | null = null;
    let unlisten: (() => void) | null = null;

    const applySnapshot = (snap: MicMeterSnapshot) => {
      if (cancelled) return;
      const litCount = Math.round(
        Math.max(0, Math.min(1, snap.level)) * METER_SEGMENTS
      );
      for (let i = 0; i < METER_SEGMENTS; i++) {
        const el = segRefs.current[i];
        if (!el) continue;
        const isLit = i < litCount;
        if (i >= 20) {
          el.style.backgroundColor = isLit ? "#EF4444" : "#2A1F24";
        } else if (i >= 15) {
          el.style.backgroundColor = isLit ? "#F59E0B" : "#29261E";
        } else {
          el.style.backgroundColor = isLit ? "#22C55E" : "#1C2922";
        }
      }

      const now = performance.now();
      if (snap.clipping) {
        clipHoldUntilRef.current = now + 1500;
      }
      const heldClip = snap.clipping || now < clipHoldUntilRef.current;
      if (heldClip !== clipRef.current) {
        clipRef.current = heldClip;
        setClipping(heldClip);
      }
      setActiveDeviceName((prev) =>
        prev !== snap.activeDevice ? snap.activeDevice : prev
      );
      setMicError((prev) => (prev !== snap.error ? snap.error : prev));
    };

    void audioApi.getMicMeter().then(applySnapshot).catch(() => {});

    if (isTauriRuntime()) {
      void audioApi.onMicMeter(applySnapshot).then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      });
    } else {
      const poll = async () => {
        try {
          const snap = await audioApi.getMicMeter();
          applySnapshot(snap);
        } catch {
          // ignore
        }
        if (!cancelled) {
          timer = window.setTimeout(() => void poll(), 60);
        }
      };
      void poll();
    }

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
      if (timer !== null) window.clearTimeout(timer);
    };
  }, []);

  const isLiveMicRecording = isRecording && isPlaying && armed;

  return (
    <div className="h-full w-full max-w-5xl mx-auto flex flex-col justify-between gap-2.5 bg-[#232732]/65 border border-[#2E3442] rounded-xl px-4 py-3">
      {/* Top row: Arm button + Live Input Meter + Input Device Quick Switch */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-3 min-w-0">
          <button
            type="button"
            onClick={() => updateTrackMic(track.id, { armed: !armed })}
            aria-pressed={armed}
            className={`h-11 px-4 rounded-xl border font-semibold text-xs flex items-center gap-2 transition-colors cursor-pointer shrink-0 ${
              isLiveMicRecording
                ? "bg-[#FF5A4E] text-[#1A0D10] border-[#FCA5A5] shadow-[0_0_20px_rgba(255,90,78,0.45)] animate-pulse"
                : armed
                  ? "bg-[#FB7185] text-[#1A0D10] border-[#FDA4AF] shadow-[0_0_16px_rgba(251,113,133,0.3)]"
                  : "bg-[#1A1D24] text-[#F1F4F9] border-[#3D4557] hover:bg-[#2A303D]"
            }`}
          >
            <Mic className="w-4 h-4" />
            <span>
              {isLiveMicRecording
                ? "Recording Mic..."
                : armed
                  ? "Armed for Mic"
                  : "Arm Track"}
            </span>
          </button>

          {/* Live Green / Yellow / Red Input Level Meter */}
          <div className="flex flex-col gap-1 min-w-[210px]">
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-[#C9D1DF] font-medium">Input Level</span>
              <span
                className={`text-[10px] font-bold px-1.5 py-0.5 rounded ${
                  clipping
                    ? "bg-[#EF4444]/25 text-[#FCA5A5]"
                    : "text-[#8F99AB]"
                }`}
              >
                {clipping ? "CLIPPING — Lower Gain" : "Safe"}
              </span>
            </div>
            <div
              role="meter"
              aria-label="Live microphone input level"
              className="flex items-center gap-[3px] h-3.5 bg-[#121418] border border-[#2E3442] rounded-md px-1.5"
            >
              {Array.from({ length: METER_SEGMENTS }, (_, idx) => (
                <div
                  key={idx}
                  ref={(el) => {
                    segRefs.current[idx] = el;
                  }}
                  className="flex-1 h-2 rounded-[2px] bg-[#1C2922] transition-colors duration-75"
                />
              ))}
            </div>
          </div>
        </div>

        {/* Mic Selector + Refresh */}
        <div className="flex items-center gap-1.5">
          <select
            value={inputDevice ?? ""}
            aria-label="Select microphone input device"
            onChange={(e) => {
              void selectMicDevice(
                track.id,
                e.target.value === "" ? null : e.target.value
              );
              e.currentTarget.blur();
            }}
            className="h-9 max-w-[230px] rounded-lg bg-[#1A1D24] border border-[#2E3442] hover:border-[#3D4557] px-2.5 text-xs text-[#F1F4F9] truncate focus:outline-none focus:border-[#FB7185] cursor-pointer"
          >
            <option value="">
              System Default
              {activeDeviceName && !inputDevice ? ` (${activeDeviceName})` : ""}
            </option>
            {micDevices.map((dev) => (
              <option key={dev.id} value={dev.name}>
                {dev.isDefault ? `★ ${dev.name}` : dev.name}
              </option>
            ))}
          </select>

          <button
            type="button"
            onClick={() => void refreshMicDevices()}
            title="Refresh microphone list"
            aria-label="Refresh microphone list"
            className="h-9 w-9 rounded-lg bg-[#1A1D24] border border-[#2E3442] hover:border-[#3D4557] text-[#8F99AB] hover:text-white flex items-center justify-center cursor-pointer"
          >
            <RefreshCw className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Bottom row: Safe Live Monitor (OFF default) + Gain + Latency Offset (ms) */}
      <div className="flex flex-wrap items-center justify-between gap-3 pt-1 border-t border-[#2E3442]/70">
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            onClick={() => updateTrackMic(track.id, { monitor: !monitor })}
            aria-pressed={monitor}
            title="Hear your mic or direct guitar through this track's FX Rack (GuitarAmp, Reverb). Use headphones to avoid feedback."
            className={`h-9 px-3 rounded-lg border text-xs font-medium flex items-center gap-1.5 cursor-pointer transition-colors ${
              monitor
                ? "bg-[#F59E0B]/20 border-[#F59E0B]/60 text-[#FDE68A]"
                : "bg-[#1A1D24] border-[#2E3442] text-[#8F99AB] hover:text-white"
            }`}
          >
            <Headphones className="w-3.5 h-3.5" />
            <span>Live Monitor: {monitor ? "ON" : "OFF"}</span>
          </button>

          {micError ? (
            <span
              role="alert"
              className="text-[11px] font-medium text-[#FCA5A5] bg-[#EF4444]/15 border border-[#EF4444]/35 px-2 py-0.5 rounded-md"
            >
              {micError}
            </span>
          ) : (
            <span className="text-[11px] text-[#8F99AB] hidden md:inline">
              {monitor
                ? "Routing live through track FX Rack — use headphones to avoid feedback"
                : "Use headphones to avoid feedback when Live Monitor is ON"}
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-3">
          {/* Input Gain */}
          <div className="flex items-center gap-2 bg-[#1A1D24] border border-[#2E3442] rounded-lg px-2.5 h-9">
            <span className="text-[11px] text-[#8F99AB]">Gain</span>
            <input
              type="range"
              min={0}
              max={150}
              value={gain}
              aria-label="Microphone input gain"
              onChange={(e) =>
                updateTrackMic(track.id, { gain: Number(e.target.value) })
              }
              className="studio-slider w-20"
            />
            <span className="text-[11px] tabular-nums text-[#F1F4F9] w-9 text-right">
              {gain}%
            </span>
          </div>

          {/* Per-Track Fine Latency Trim (adds to global Settings Input Latency Offset) */}
          <div
            title={`Global Input Latency Offset is ${inputLatencyOffsetMs} ms (adjustable in Settings). Fine-tune this track earlier or later here.`}
            className="flex items-center gap-2 bg-[#1A1D24] border border-[#2E3442] rounded-lg px-2.5 h-9"
          >
            <span className="text-[11px] text-[#8F99AB]">
              Latency Trim ({inputLatencyOffsetMs}ms base)
            </span>
            <input
              type="range"
              min={-200}
              max={200}
              step={5}
              value={latencyOffsetMs}
              aria-label="Microphone latency offset in milliseconds"
              onChange={(e) =>
                updateTrackMic(track.id, {
                  latencyOffsetMs: Number(e.target.value),
                })
              }
              className="studio-slider w-24"
            />
            <span className="text-[11px] tabular-nums text-[#F1F4F9] w-12 text-right">
              {latencyOffsetMs > 0 ? `+${latencyOffsetMs}` : latencyOffsetMs} ms
            </span>
            {latencyOffsetMs !== 0 && (
              <button
                type="button"
                onClick={() => updateTrackMic(track.id, { latencyOffsetMs: 0 })}
                title="Reset latency offset to 0 ms"
                aria-label="Reset latency offset to 0 ms"
                className="text-[#8F99AB] hover:text-white cursor-pointer"
              >
                <RotateCcw className="w-3 h-3" />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
