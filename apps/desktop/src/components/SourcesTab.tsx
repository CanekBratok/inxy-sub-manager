import { useEffect, useState } from "react";
import {
  CheckCircle2,
  ExternalLink,
  Loader2,
  Plus,
  RefreshCw,
  Sparkles,
  Trash2,
  XCircle,
} from "lucide-react";
import { api } from "../lib/api";
import type { DiscoveredSource, SourceCheckResult } from "../types";

interface SourcesTabProps {
  onRefreshDashboard: () => Promise<void>;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

export function SourcesTab({ onRefreshDashboard, onToast }: SourcesTabProps) {
  const [sources, setSources] = useState<string[]>([]);
  const [newUrl, setNewUrl] = useState("");
  const [checks, setChecks] = useState<Record<string, SourceCheckResult>>({});
  const [checkingAll, setCheckingAll] = useState(false);
  const [checkingUrl, setCheckingUrl] = useState<string | null>(null);

  const [discovering, setDiscovering] = useState(false);
  const [discovered, setDiscovered] = useState<DiscoveredSource[]>([]);

  const loadSources = async () => {
    try {
      const list = await api.getSources();
      setSources(list);
    } catch (err) {
      onToast("error", String(err));
    }
  };

  useEffect(() => {
    void loadSources();
  }, []);

  const handleAddSource = async () => {
    const trimmed = newUrl.trim();
    if (!trimmed) return;
    if (!trimmed.startsWith("http://") && !trimmed.startsWith("https://")) {
      onToast("error", "Ссылка должна начинаться с https:// или http://");
      return;
    }
    if (sources.includes(trimmed)) {
      onToast("info", "Этот источник уже есть в списке");
      return;
    }
    try {
      const updated = await api.saveSources([...sources, trimmed]);
      setSources(updated);
      setNewUrl("");
      onToast("success", "Источник добавлен в sources.txt");
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleDeleteSource = async (url: string) => {
    try {
      const updated = await api.saveSources(sources.filter((s) => s !== url));
      setSources(updated);
      onToast("info", "Источник удалён");
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleCheckOne = async (url: string) => {
    setCheckingUrl(url);
    try {
      const res = await api.checkSingleSource(url);
      setChecks((prev) => ({ ...prev, [url]: res }));
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCheckingUrl(null);
    }
  };

  const handleCheckAll = async () => {
    setCheckingAll(true);
    try {
      const results = await api.checkAllSources();
      const map: Record<string, SourceCheckResult> = {};
      let okCount = 0;
      for (const r of results) {
        map[r.url] = r;
        if (r.ok) okCount++;
      }
      setChecks(map);
      onToast("success", `Проверка завершена: живых ${okCount} из ${results.length}`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCheckingAll(false);
    }
  };

  const handleDiscoverAi = async () => {
    setDiscovering(true);
    try {
      const results = await api.discoverSourcesAi();
      setDiscovered(results);
      const valid = results.filter((r) => r.verified && !r.already_exists).length;
      onToast(
        "success",
        `ИИ предложил ${results.length} источников (новых валидных: ${valid})`
      );
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setDiscovering(false);
    }
  };

  const handleApproveCandidate = async (url: string) => {
    try {
      const updated = await api.approveDiscoveredSource(url);
      setSources(updated);
      setDiscovered((prev) =>
        prev.map((item) =>
          item.raw_url === url ? { ...item, already_exists: true } : item
        )
      );
      onToast("success", "Источник одобрен и добавлен в sources.txt");
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleApproveAllValid = async () => {
    const validNew = discovered.filter((d) => d.verified && !d.already_exists);
    if (validNew.length === 0) return;
    try {
      const merged = Array.from(
        new Set([...sources, ...validNew.map((v) => v.raw_url)])
      );
      const updated = await api.saveSources(merged);
      setSources(updated);
      setDiscovered((prev) =>
        prev.map((item) =>
          item.verified ? { ...item, already_exists: true } : item
        )
      );
      onToast("success", `Добавлено ${validNew.length} проверенных источников`);
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const validNewCount = discovered.filter((d) => d.verified && !d.already_exists).length;

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-zinc-100">
            Источники и ИИ-поиск
          </h1>
          <p className="text-xs text-zinc-400 mt-0.5">
            Редактор <code className="text-zinc-300">sources.txt</code> и мульти-поиск VLESS через{" "}
            <strong className="text-zinc-300">GitHub, GitVerse, GitLab, Codeberg и Telegram</strong>{" "}
            с фильтрацией через LLM
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            onClick={handleCheckAll}
            disabled={checkingAll || sources.length === 0}
            className="inline-flex items-center gap-2 px-3.5 py-2 rounded-xl bg-white/[0.06] hover:bg-white/[0.1] border border-white/[0.08] text-xs font-medium text-zinc-200 transition-colors disabled:opacity-50"
          >
            {checkingAll ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
            Проверить все
          </button>

          <button
            onClick={handleDiscoverAi}
            disabled={discovering}
            className="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-gradient-to-r from-indigo-500 to-violet-500 hover:from-indigo-400 hover:to-violet-400 text-white text-xs font-medium shadow-lg shadow-indigo-500/20 transition-all disabled:opacity-60"
          >
            {discovering ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Sparkles className="w-3.5 h-3.5" />
            )}
            {discovering ? "Ищем (GitHub + GitVerse + GitLab + TG)..." : "Найти новые источники через ИИ"}
          </button>
        </div>
      </div>

      {/* AI Discovered candidates section */}
      {discovered.length > 0 && (
        <div className="glass-card rounded-2xl p-4 border-indigo-500/25 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Sparkles className="w-4 h-4 text-indigo-400" />
              <h2 className="text-sm font-semibold text-zinc-100">
                Рекомендации нейросети ({discovered.length})
              </h2>
            </div>
            {validNewCount > 0 && (
              <button
                onClick={handleApproveAllValid}
                className="px-3 py-1.5 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-300 border border-emerald-500/25 text-xs font-medium transition-colors"
              >
                Добавить все валидные ({validNewCount})
              </button>
            )}
          </div>

          <div className="grid grid-cols-1 gap-2.5">
            {discovered.map((item) => (
              <div
                key={item.raw_url}
                className="rounded-xl bg-[#0b0c12] border border-white/[0.06] p-3.5 flex flex-wrap items-center justify-between gap-3"
              >
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <PlatformBadge platform={item.platform} />
                    <span className="text-xs font-semibold text-zinc-100">
                      {item.repo}
                    </span>
                    <span className="px-1.5 py-0.5 rounded text-[10px] font-mono bg-indigo-500/15 text-indigo-300">
                      {Math.round(item.confidence * 100)}% match
                    </span>
                    {item.verified ? (
                      <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] bg-emerald-500/15 text-emerald-300">
                        <CheckCircle2 className="w-3 h-3" />
                        HTTP {item.status_code} · {item.valid_nodes} ключей (VLESS: {item.vless_nodes})
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[10.5px] bg-rose-500/15 text-rose-300">
                        <XCircle className="w-3 h-3" />
                        {item.error ?? "Не прошёл проверку"}
                      </span>
                    )}
                  </div>
                  <div className="text-[11px] font-mono text-zinc-400 truncate">
                    {item.raw_url}
                  </div>
                  {item.reason && (
                    <div className="text-xs text-zinc-400">{item.reason}</div>
                  )}
                </div>

                <div className="shrink-0">
                  {item.already_exists ? (
                    <span className="px-3 py-1.5 rounded-lg bg-white/[0.05] text-zinc-400 text-xs">
                      Уже добавлен
                    </span>
                  ) : (
                    <button
                      onClick={() => handleApproveCandidate(item.raw_url)}
                      disabled={!item.verified}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-500 hover:bg-indigo-400 text-white text-xs font-medium transition-colors disabled:opacity-40"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      Одобрить и добавить
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Manual add bar */}
      <div className="glass-card rounded-2xl p-4 space-y-3">
        <div className="flex gap-2">
          <input
            value={newUrl}
            onChange={(e) => setNewUrl(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleAddSource();
            }}
            placeholder="https://raw.githubusercontent.com/user/repo/main/sub.txt"
            className="flex-1 px-3.5 py-2 rounded-xl bg-[#09090d] border border-white/[0.08] text-xs font-mono text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
          />
          <button
            onClick={handleAddSource}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-white/[0.08] hover:bg-white/[0.14] text-zinc-100 text-xs font-medium transition-colors"
          >
            <Plus className="w-4 h-4" />
            Добавить
          </button>
        </div>

        {/* Sources list */}
        <div className="divide-y divide-white/[0.05] border border-white/[0.06] rounded-xl overflow-hidden bg-[#0a0b10]">
          {sources.length === 0 ? (
            <div className="py-10 text-center text-xs text-zinc-500">
              Список sources.txt пуст. Добавьте raw-ссылку вручную или запустите ИИ-поиск.
            </div>
          ) : (
            sources.map((url) => {
              const check = checks[url];
              return (
                <div
                  key={url}
                  className="px-3.5 py-2.5 flex items-center justify-between gap-3 hover:bg-white/[0.025] transition-colors"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex items-center gap-2">
                      <PlatformBadge platform={inferPlatform(url)} />
                      <span className="font-mono text-xs text-zinc-200 truncate">
                        {url}
                      </span>
                      <a
                        href={url}
                        target="_blank"
                        rel="noreferrer"
                        className="text-zinc-500 hover:text-zinc-300 shrink-0"
                        title="Открыть ссылку"
                      >
                        <ExternalLink className="w-3 h-3" />
                      </a>
                    </div>
                    {check && (
                      <div className="flex items-center gap-2 text-[11px]">
                        {check.ok ? (
                          <span className="text-emerald-400 flex items-center gap-1">
                            <CheckCircle2 className="w-3 h-3" />
                            HTTP {check.status_code} · {check.valid_nodes} ключей (VLESS: {check.vless_nodes}) ·{" "}
                            {check.latency_ms} мс
                          </span>
                        ) : (
                          <span className="text-rose-400 flex items-center gap-1">
                            <XCircle className="w-3 h-3" />
                            {check.error ?? "Недоступен"} ({check.latency_ms} мс)
                          </span>
                        )}
                      </div>
                    )}
                  </div>

                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      onClick={() => handleCheckOne(url)}
                      disabled={checkingUrl === url}
                      title="Проверить доступность"
                      className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.1] text-zinc-300 transition-colors"
                    >
                      <RefreshCw
                        className={`w-3.5 h-3.5 ${
                          checkingUrl === url ? "animate-spin text-indigo-400" : ""
                        }`}
                      />
                    </button>
                    <button
                      onClick={() => handleDeleteSource(url)}
                      title="Удалить источник"
                      className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-rose-500/20 text-zinc-400 hover:text-rose-300 transition-colors"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}

function inferPlatform(url: string): string {
  const lower = url.toLowerCase();
  if (lower.includes("githubusercontent.com") || lower.includes("github.com")) return "github";
  if (lower.includes("gitverse.ru")) return "gitverse";
  if (lower.includes("gitlab.com") || lower.includes("gitlab.")) return "gitlab";
  if (lower.includes("codeberg.org")) return "codeberg";
  if (lower.includes("t.me/") || lower.includes("telegram.me/")) return "telegram";
  return "web";
}

function PlatformBadge({ platform }: { platform: string }) {
  const p = (platform || "web").toLowerCase();
  const styles: Record<string, { label: string; cls: string }> = {
    github: { label: "GitHub", cls: "bg-zinc-800 text-zinc-200 border-white/10" },
    gitverse: { label: "GitVerse", cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30" },
    gitlab: { label: "GitLab", cls: "bg-orange-500/15 text-orange-300 border-orange-500/30" },
    codeberg: { label: "Codeberg", cls: "bg-sky-500/15 text-sky-300 border-sky-500/30" },
    telegram: { label: "Telegram", cls: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30" },
    web: { label: "Web", cls: "bg-violet-500/15 text-violet-300 border-violet-500/30" },
  };
  const cfg = styles[p] ?? styles.web;
  return (
    <span
      className={`px-1.5 py-0.5 rounded text-[10px] font-semibold border shrink-0 ${cfg.cls}`}
    >
      {cfg.label}
    </span>
  );
}
