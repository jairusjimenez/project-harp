import { useEffect } from "react";
import { Disc3, FilePlus2, Music2, Sparkles, X } from "lucide-react";
import {
  STARTER_TEMPLATES,
  type StarterTemplateId,
  type StarterTemplateMeta,
} from "../templates";

interface TemplatesModalProps {
  open: boolean;
  isQuickStart: boolean;
  onClose: () => void;
  onSelectTemplate: (templateId: StarterTemplateId) => void;
}

function TemplateCard({
  tpl,
  onSelect,
}: {
  tpl: StarterTemplateMeta;
  onSelect: () => void;
}) {
  const isBlank = tpl.id === "blank";

  return (
    <button
      type="button"
      onClick={onSelect}
      className="group relative text-left rounded-xl bg-[#161920] hover:bg-[#1E222C] border border-[#2E3442] hover:border-[#4B556B] p-4 flex flex-col gap-3 transition-all cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-[#38BDF8]"
    >
      {/* Genre Accent Bar */}
      <span
        aria-hidden="true"
        style={{ backgroundColor: tpl.accent }}
        className="absolute inset-x-4 top-0 h-[3px] rounded-b-full opacity-80 group-hover:opacity-100 transition-opacity"
      />

      {/* Header Row: Title + BPM / Bars Badges */}
      <div className="flex items-start justify-between gap-2 pt-0.5">
        <div className="flex items-center gap-2 min-w-0">
          <div
            style={{
              backgroundColor: `${tpl.accent}1A`,
              borderColor: `${tpl.accent}55`,
              color: tpl.accent,
            }}
            className="w-8 h-8 rounded-lg border flex items-center justify-center shrink-0"
          >
            {isBlank ? (
              <FilePlus2 className="w-4 h-4" />
            ) : (
              <Disc3 className="w-4 h-4" />
            )}
          </div>
          <div className="min-w-0">
            <h3 className="text-sm font-semibold text-[#F1F4F9] group-hover:text-white truncate">
              {tpl.name}
            </h3>
            {tpl.fxHighlight ? (
              <span className="text-[10px] font-medium text-[#8F99AB] truncate block">
                FX: {tpl.fxHighlight}
              </span>
            ) : (
              <span className="text-[10px] font-medium text-[#8F99AB] block">
                Empty studio workspace
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <span className="px-2 py-0.5 rounded-md bg-[#121418] border border-[#2E3442] text-[11px] font-semibold tabular-nums text-[#F1F4F9]">
            {tpl.bpm} BPM
          </span>
          {tpl.bars !== null && (
            <span className="px-2 py-0.5 rounded-md bg-[#121418] border border-[#2E3442] text-[10px] font-medium text-[#9BA5B8]">
              {tpl.bars} Bars
            </span>
          )}
        </div>
      </div>

      {/* 1-Sentence Description */}
      <p className="text-xs leading-relaxed text-[#B4BECE]">
        {tpl.description}
      </p>

      {/* Included Instrument Pills */}
      <div className="mt-auto pt-1 flex flex-wrap items-center gap-1.5">
        {tpl.instruments.map((inst) => (
          <span
            key={inst.label}
            className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-[#121418] border border-[#2E3442] text-[10px] font-medium text-[#D7DFEC]"
          >
            <span
              style={{ backgroundColor: inst.color }}
              className="w-1.5 h-1.5 rounded-full shrink-0"
              aria-hidden="true"
            />
            {inst.label}
          </span>
        ))}
      </div>
    </button>
  );
}

export function TemplatesModal({
  open,
  isQuickStart,
  onClose,
  onSelectTemplate,
}: TemplatesModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="templates-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/70 backdrop-blur-sm"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-2xl rounded-2xl bg-[#1A1D24] border border-[#343B4B] shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
        {/* Modal Header */}
        <div className="px-5 py-4 border-b border-[#2E3442] flex items-center justify-between gap-3 bg-[#171A21]">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-lg bg-[#38BDF8]/15 border border-[#38BDF8]/40 flex items-center justify-center shrink-0">
              {isQuickStart ? (
                <Sparkles className="w-4 h-4 text-[#38BDF8]" />
              ) : (
                <Music2 className="w-4 h-4 text-[#38BDF8]" />
              )}
            </div>
            <div className="min-w-0">
              <h2
                id="templates-modal-title"
                className="text-sm sm:text-base font-semibold text-[#F1F4F9] truncate"
              >
                {isQuickStart
                  ? "Quick Start — Pick a Starter Beat"
                  : "Starter Beat Templates"}
              </h2>
              <p className="text-xs text-[#8F99AB] truncate">
                Load an editable 4-bar loop with pre-tuned FX, or start from a
                blank project.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={onClose}
            aria-label="Close templates dialog"
            className="h-8 w-8 rounded-lg flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* 2x2 Template Cards Grid */}
        <div className="p-5 overflow-y-auto grid grid-cols-1 sm:grid-cols-2 gap-3.5">
          {STARTER_TEMPLATES.map((tpl) => (
            <TemplateCard
              key={tpl.id}
              tpl={tpl}
              onSelect={() => onSelectTemplate(tpl.id)}
            />
          ))}
        </div>

        {/* Footer Tip */}
        <div className="px-5 py-3 border-t border-[#2E3442] bg-[#15181F] flex items-center justify-between gap-2 text-[11px] text-[#8F99AB]">
          <span>
            Tip: After loading a template, press{" "}
            <kbd className="px-1.5 py-0.5 rounded bg-[#232732] border border-[#3D4557] text-[#F1F4F9] font-mono text-[10px]">
              Space
            </kbd>{" "}
            to loop it and jam over the lead track with your keyboard.
          </span>
          <button
            type="button"
            onClick={onClose}
            className="text-xs font-medium text-[#9BA5B8] hover:text-white cursor-pointer shrink-0"
          >
            Dismiss
          </button>
        </div>
      </div>
    </div>
  );
}
