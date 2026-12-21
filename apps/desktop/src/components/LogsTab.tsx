import { useEffect, useMemo, useRef, useState } from "react";
import { Copy, Search, Terminal, Trash2 } from "lucide-react";
import { copyToClipboard } from "../lib/api";
import type { LogEvent, LogLevel } from "../types";

interface LogsTabProps {
  logs: LogEvent[];
  onClear: () => void;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

const LEVEL_STYLES: Record<LogLevel, { badge: string; text: string; label: string }> = {
  info: {
    badge: "bg-sky-500/15 text-sky-300 border-sky-500/25",
    text: "text-zinc-300",
    label: "INFO",
  },
  success: {
    badge: "bg-emerald-500/15 text-emerald-300 border-emerald-500/25",
    text: "text-emerald-200",
    label: "OK",
  },
  warn: {
    badge: "bg-amber-500/15 text-amber-300 border-amber-500/25",
    text: "text-amber-200",
    label: "WARN",
  },
  error: {
    badge: "bg-rose-500/15 text-rose-300 border-rose-500/25",
    text: "text-rose-300",
    label: "ERR",
  },
  dropped: {
    badge: "bg-purple-500/15 text-purple-300 border-purple-500/25",
    text: "text-zinc-500",
    label: "DROP",
  },
};

export function LogsTab({ logs, onClear, onToast }: LogsTabProps) {
  const [levelFilter, setLevelFilter] = useState<"all" | LogLevel>("all");
  const [search, setSearch] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);
  const bottomRef = useRef<HTMLDivElement | null>(null);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return logs.filter((l) => {
      if (levelFilter !== "all" && l.level !== levelFilter) return false;
      if (q) {
        const hay = `${l.category} ${l.message}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [logs, levelFilter, search]);

  useEffect(() => {
    if (autoScroll && bottomRef.current) {
      bottomRef.current.scrollIntoView({ behavior: "smooth" });
    }
  }, [filtered.length, autoScroll]);

  const handleCopyAll = async () => {
    const text = filtered
      .map(
        (l) =>
          `[${new Date(l.timestamp).toLocaleTimeString("ru-RU")}] [${l.level.toUpperCase()}] [${
            l.category
          }] ${l.message}`
      )
      .join("\n");
    const ok = await copyToClipboard(text);
    if (ok) onToast("success", "Логи скопированы в буфер");
  };

  return (
    <div className="space-y-4 h-full flex flex-col">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-zinc-100 flex items-center gap-2">
            <Terminal className="w-5 h-5 text-indigo-400" />
            Живые логи ({filtered.length})
          </h1>
          <p className="text-xs text-zinc-400 mt-0.5">
            Поток событий из ядра Rust в реальном времени через Tauri Events
          </p>
        </div>

        <div className="flex items-center gap-2">
          <label className="inline-flex items-center gap-2 text-xs text-zinc-400 cursor-pointer mr-2">
            <input
              type="checkbox"
              checked={autoScroll}
              onChange={(e) => setAutoScroll(e.target.checked)}
              className="rounded border-white/20 bg-zinc-900 text-indigo-500 focus:ring-0"
            />
            Автопрокрутка
          </label>
          <button
            onClick={handleCopyAll}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-xs text-zinc-200 transition-colors"
          >
            <Copy className="w-3.5 h-3.5" />
            Копировать
          </button>
          <button
            onClick={onClear}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/20 text-xs text-rose-300 transition-colors"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Очистить
          </button>
        </div>
      </div>

      {/* Filter bar */}
      <div className="glass-card rounded-2xl p-3 flex flex-wrap items-center justify-between gap-2.5">
        <div className="flex flex-wrap items-center gap-1.5">
          {(["all", "info", "success", "warn", "error", "dropped"] as const).map((lvl) => (
            <button
              key={lvl}
              onClick={() => setLevelFilter(lvl)}
              className={`px-2.5 py-1 rounded-lg text-[11px] font-medium border transition-colors ${
                levelFilter === lvl
                  ? "bg-indigo-500/20 text-indigo-200 border-indigo-500/40"
                  : "bg-white/[0.03] text-zinc-400 border-white/[0.06] hover:text-zinc-200"
              }`}
            >
              {lvl === "all"
                ? "Все"
                : lvl === "dropped"
                  ? "Отсеянные"
                  : LEVEL_STYLES[lvl].label}
            </button>
          ))}
        </div>

        <div className="relative w-64">
          <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Поиск по логам..."
            className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
          />
        </div>
      </div>

      {/* Terminal viewport */}
      <div className="flex-1 min-h-0 rounded-2xl bg-[#07070b] border border-white/[0.07] p-3.5 font-mono text-[11.5px] overflow-y-auto space-y-1">
        {filtered.length === 0 ? (
          <div className="h-full flex items-center justify-center text-zinc-600">
            Логи появятся здесь после запуска проверки или ИИ-поиска источников.
          </div>
        ) : (
          filtered.map((entry, idx) => {
            const style = LEVEL_STYLES[entry.level];
            const time = new Date(entry.timestamp).toLocaleTimeString("ru-RU", {
              hour12: false,
            });
            return (
              <div
                key={`${entry.timestamp}-${idx}`}
                className="flex items-start gap-2 leading-relaxed py-0.5 hover:bg-white/[0.025] px-1.5 rounded"
              >
                <span className="text-zinc-600 shrink-0 tabular-nums">{time}</span>
                <span
                  className={`px-1.5 py-0 rounded text-[10px] font-semibold border shrink-0 ${style.badge}`}
                >
                  {style.label}
                </span>
                <span className="text-zinc-500 shrink-0">[{entry.category}]</span>
                <span className={`${style.text} break-all`}>{entry.message}</span>
              </div>
            );
          })
        )}
        <div ref={bottomRef} />
      </div>
    </div>
  );
}
