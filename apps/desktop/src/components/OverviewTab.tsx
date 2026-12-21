import { useState } from "react";
import { QRCodeSVG } from "qrcode.react";
import {
  Activity,
  Check,
  Clock,
  Copy,
  FileCode2,
  Maximize2,
  Play,
  QrCode,
  Radio,
  Server,
  Shield,
  Square,
  X,
  Zap,
} from "lucide-react";
import { api, copyToClipboard } from "../lib/api";
import {
  formatRelativeTime,
  type DashboardSnapshot,
  type ProgressEvent,
  type TabId,
} from "../types";

interface OverviewTabProps {
  snapshot: DashboardSnapshot | null;
  progress: ProgressEvent | null;
  isRunning: boolean;
  onRunPipeline: () => void;
  onCancelPipeline: () => void;
  onNavigate: (tab: TabId) => void;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

const PHASE_LABELS: Record<string, string> = {
  fetch: "Этап 0 • Загрузка источников",
  stage1: "Этап 1 • TCP + TLS Handshake",
  stage2: "Этап 2 • Реальный HTTPS-трафик",
  geoip: "Этап 3 • GeoIP и сохранение state.json",
  done: "Завершено",
  cancelled: "Остановлено",
};

export function OverviewTab({
  snapshot,
  progress,
  isRunning,
  onRunPipeline,
  onCancelPipeline,
  onNavigate,
  onToast,
}: OverviewTabProps) {
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [qrModalOpen, setQrModalOpen] = useState(false);

  const inxyUrl = snapshot?.inxy_url ?? null;
  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.current / progress.total) * 100))
      : isRunning
        ? 12
        : 0;

  const handleCopyInxyLink = async () => {
    if (inxyUrl) {
      const ok = await copyToClipboard(inxyUrl);
      if (ok) {
        setCopiedUrl(true);
        setTimeout(() => setCopiedUrl(false), 1800);
        onToast("success", "Ссылка подписки для INXY скопирована");
      }
      return;
    }
    try {
      const b64 = await api.getSubscriptionContent("sub_b64");
      const ok = await copyToClipboard(b64.trim());
      if (ok) {
        setCopiedUrl(true);
        setTimeout(() => setCopiedUrl(false), 1800);
        onToast("success", "Локальный Base64 (sub_b64.txt) скопирован в буфер");
      }
    } catch (err) {
      onToast(
        "error",
        String(err) || "Укажите GitHub-репозиторий в Настройках или запустите проверку"
      );
    }
  };

  const handleCopyFile = async (kind: "sub" | "sub_b64" | "sub_reality" | "sub_all") => {
    try {
      const content = await api.getSubscriptionContent(kind);
      const ok = await copyToClipboard(content.trim());
      if (ok) {
        onToast("success", `Содержимое ${kind}.txt скопировано`);
      }
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const stats = snapshot?.last_run_stats;

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-zinc-100">
            Обзор подписки
          </h1>
          <p className="text-xs text-zinc-400 mt-1">
            Автосбор VLESS Reality, Xray, Trojan, Shadowsocks и Hysteria2 под обход белых списков
          </p>
        </div>

        <div className="flex items-center gap-2.5">
          {isRunning ? (
            <button
              onClick={onCancelPipeline}
              className="inline-flex items-center gap-2 px-4 py-2.5 rounded-xl bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 border border-rose-500/30 text-sm font-medium transition-all"
            >
              <Square className="w-4 h-4 fill-current" />
              Остановить
            </button>
          ) : (
            <button
              onClick={onRunPipeline}
              className="inline-flex items-center gap-2 px-5 py-2.5 rounded-xl bg-indigo-500 hover:bg-indigo-400 text-white text-sm font-medium shadow-lg shadow-indigo-500/20 transition-all active:scale-[0.98]"
            >
              <Play className="w-4 h-4 fill-current" />
              Обновить и проверить сейчас
            </button>
          )}
        </div>
      </div>

      {/* Live progress banner */}
      {(isRunning || (progress && !progress.done)) && (
        <div className="glass-card rounded-2xl p-4 border-indigo-500/25 space-y-2.5">
          <div className="flex items-center justify-between text-xs">
            <span className="font-medium text-indigo-300 flex items-center gap-2">
              <span className="w-2 h-2 rounded-full bg-indigo-400 animate-ping" />
              {PHASE_LABELS[progress?.phase ?? ""] ?? "Выполняется проверка..."}
            </span>
            <span className="font-mono text-zinc-400 tabular-nums">
              {progress && progress.total > 0
                ? `${progress.current} / ${progress.total} (${pct}%)`
                : "..."}
            </span>
          </div>
          <div className="h-2 rounded-full bg-white/[0.06] overflow-hidden">
            <div
              className="h-full rounded-full bg-gradient-to-r from-indigo-500 via-violet-500 to-emerald-400 transition-all duration-300"
              style={{ width: `${Math.max(4, pct)}%` }}
            />
          </div>
          <div className="flex items-center justify-between text-[11.5px] text-zinc-400">
            <span className="truncate">{progress?.message ?? "Подготовка..."}</span>
            <button
              onClick={() => onNavigate("logs")}
              className="text-indigo-400 hover:text-indigo-300 shrink-0 ml-3"
            >
              Открыть логи →
            </button>
          </div>
        </div>
      )}

      {/* Stat cards */}
      <div className="grid grid-cols-2 lg:grid-cols-5 gap-3.5">
        <StatCard
          icon={Server}
          label="Живые узлы"
          value={String(snapshot?.alive_count ?? 0)}
          sub={`Reality: ${snapshot?.reality_count ?? 0} · Карантин: ${snapshot?.quarantined_count ?? 0}`}
          tone="emerald"
        />
        <StatCard
          icon={Zap}
          label="Средний пинг"
          value={
            snapshot?.avg_latency_ms !== null && snapshot?.avg_latency_ms !== undefined
              ? `${snapshot.avg_latency_ms} мс`
              : "—"
          }
          sub={
            stats?.real_check_used
              ? `Реальный (${stats.real_check_engine ?? "core"})`
              : "TCP / TLS проверка"
          }
          tone="indigo"
        />
        <StatCard
          icon={Activity}
          label="Средний аптайм"
          value={
            snapshot && snapshot.alive_count > 0
              ? `${snapshot.avg_uptime_pct.toFixed(1)}%`
              : "—"
          }
          sub="По истории state.json"
          tone="violet"
        />
        <StatCard
          icon={Radio}
          label="Источники"
          value={String(snapshot?.sources_count ?? 0)}
          sub={`SNI whitelist: ${snapshot?.whitelist_count ?? 0} доменов`}
          tone="sky"
        />
        <StatCard
          icon={Clock}
          label="Обновлено"
          value={formatRelativeTime(snapshot?.last_updated ?? null)}
          sub={
            stats && stats.duration_secs > 0
              ? `Прогон за ${stats.duration_secs}с`
              : "Ожидает запуска"
          }
          tone="zinc"
        />
      </div>

      {/* Main 2-column content: INXY Subscription + Pipeline Funnel */}
      <div className="grid grid-cols-1 xl:grid-cols-12 gap-4">
        {/* INXY subscription & QR card */}
        <div className="xl:col-span-7 glass-card rounded-2xl p-5 flex flex-col justify-between gap-4">
          <div className="flex items-start justify-between gap-4">
            <div className="space-y-1.5 min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <span className="px-2 py-0.5 rounded-md text-[10.5px] font-semibold uppercase tracking-wider bg-indigo-500/15 text-indigo-300 border border-indigo-500/20">
                  INXY Subscription
                </span>
                {snapshot?.sub_b64_available && (
                  <span className="px-2 py-0.5 rounded-md text-[10.5px] font-medium bg-emerald-500/10 text-emerald-300 border border-emerald-500/20">
                    sub_b64.txt готов
                  </span>
                )}
              </div>
              <h2 className="text-base font-semibold text-zinc-100">
                Единая подписка для клиента INXY
              </h2>
              <p className="text-xs text-zinc-400">
                Импортируйте raw-ссылку из ветки <code className="text-zinc-300">sub</code> на
                телефон через QR-код или скопируйте одним нажатием.
              </p>
            </div>

            {inxyUrl ? (
              <button
                onClick={() => setQrModalOpen(true)}
                className="group relative p-2.5 bg-white rounded-xl shrink-0 shadow-lg hover:scale-[1.03] transition-transform"
                title="Увеличить QR-код для INXY"
              >
                <QRCodeSVG value={inxyUrl} size={96} level="M" />
                <span className="absolute inset-0 bg-black/45 opacity-0 group-hover:opacity-100 rounded-xl flex items-center justify-center transition-opacity">
                  <Maximize2 className="w-5 h-5 text-white" />
                </span>
              </button>
            ) : (
              <button
                onClick={() => onNavigate("settings")}
                className="w-[116px] h-[116px] rounded-xl border border-dashed border-white/15 bg-white/[0.02] hover:bg-white/[0.04] flex flex-col items-center justify-center gap-1.5 text-center p-2 shrink-0 transition-colors"
              >
                <QrCode className="w-6 h-6 text-zinc-500" />
                <span className="text-[10.5px] text-zinc-400 leading-tight">
                  Укажите GitHub repo для QR
                </span>
              </button>
            )}
          </div>

          {/* URL box */}
          <div className="space-y-2.5">
            <div className="flex items-center gap-2 bg-[#09090d] border border-white/[0.07] rounded-xl px-3 py-2">
              <code className="text-xs font-mono text-zinc-300 truncate flex-1">
                {inxyUrl ??
                  "https://raw.githubusercontent.com/<user>/<repo>/sub/sub_b64.txt"}
              </code>
              <button
                onClick={handleCopyInxyLink}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-500/20 hover:bg-indigo-500/30 text-indigo-200 border border-indigo-500/25 text-xs font-medium shrink-0 transition-colors"
              >
                {copiedUrl ? (
                  <>
                    <Check className="w-3.5 h-3.5 text-emerald-400" />
                    Скопировано
                  </>
                ) : (
                  <>
                    <Copy className="w-3.5 h-3.5" />
                    Копировать для INXY
                  </>
                )}
              </button>
            </div>

            {/* Exported files quick copy */}
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[11px] text-zinc-500 mr-1">Локальные файлы:</span>
              {(
                [
                  ["sub_b64", "sub_b64.txt (Base64)", stats?.exported_top],
                  ["sub", "sub.txt", stats?.exported_top],
                  ["sub_reality", "sub_reality.txt", stats?.exported_reality],
                  ["sub_all", "sub_all.txt", stats?.exported_all],
                ] as const
              ).map(([kind, label, count]) => (
                <button
                  key={kind}
                  onClick={() => handleCopyFile(kind)}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/[0.06] text-[11.5px] text-zinc-300 transition-colors"
                >
                  <FileCode2 className="w-3 h-3 text-zinc-400" />
                  <span>{label}</span>
                  {count !== undefined && count > 0 && (
                    <span className="text-zinc-500 font-mono tabular-nums">({count})</span>
                  )}
                </button>
              ))}
            </div>
          </div>
        </div>

        {/* Last run pipeline funnel */}
        <div className="xl:col-span-5 glass-card rounded-2xl p-5 flex flex-col justify-between gap-4">
          <div className="flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-100 flex items-center gap-2">
              <Shield className="w-4 h-4 text-indigo-400" />
              Воронка последнего прогона
            </h2>
            <span className="text-[11px] text-zinc-500 font-mono">
              {stats?.sources_ok ?? 0}/{stats?.sources_total ?? 0} источн.
            </span>
          </div>

          <div className="space-y-2.5">
            <FunnelRow
              label="Извлечено всего ключей"
              value={stats?.raw_extracted ?? 0}
              max={Math.max(stats?.raw_extracted ?? 1, 1)}
              barClass="bg-zinc-500"
            />
            <FunnelRow
              label="Уникальных (HashSet)"
              value={stats?.unique_candidates ?? 0}
              max={Math.max(stats?.raw_extracted ?? 1, stats?.unique_candidates ?? 1, 1)}
              barClass="bg-sky-500"
            />
            <FunnelRow
              label="Прошли фильтр --whitelist"
              value={stats?.after_whitelist ?? 0}
              max={Math.max(stats?.unique_candidates ?? 1, 1)}
              barClass="bg-violet-500"
            />
            <FunnelRow
              label="Этап 1: TCP + TLS"
              value={stats?.stage1_passed ?? 0}
              max={Math.max(stats?.after_whitelist ?? 1, 1)}
              barClass="bg-indigo-500"
            />
            <FunnelRow
              label={
                stats?.real_check_used
                  ? "Этап 2: Реальный HTTPS (204)"
                  : "Этап 2: Реальный трафик (выкл.)"
              }
              value={stats?.real_check_used ? stats.stage2_passed : stats?.stage1_passed ?? 0}
              max={Math.max(stats?.stage1_passed ?? 1, 1)}
              barClass="bg-emerald-500"
            />
          </div>

          <div className="pt-2 border-t border-white/[0.06] flex items-center justify-between text-xs text-zinc-400">
            <span>
              В итоговом <code className="text-zinc-300">sub_b64.txt</code>:{" "}
              <strong className="text-zinc-100">{stats?.exported_top ?? 0}</strong> узлов
            </span>
            <button
              onClick={() => onNavigate("nodes")}
              className="text-indigo-400 hover:text-indigo-300 font-medium"
            >
              Все серверы →
            </button>
          </div>
        </div>
      </div>

      {/* QR Enlarge Modal */}
      {qrModalOpen && inxyUrl && (
        <div
          className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
          onClick={() => setQrModalOpen(false)}
        >
          <div
            className="glass-card rounded-2xl p-6 max-w-sm w-full space-y-4 shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold text-zinc-100">
                QR-код подписки для INXY
              </h3>
              <button
                onClick={() => setQrModalOpen(false)}
                className="p-1 rounded-lg hover:bg-white/10 text-zinc-400"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="bg-white p-4 rounded-xl flex items-center justify-center">
              <QRCodeSVG value={inxyUrl} size={240} level="M" />
            </div>
            <div className="text-[11px] font-mono text-zinc-400 break-all bg-[#09090d] p-2.5 rounded-lg border border-white/[0.06]">
              {inxyUrl}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function StatCard({
  icon: Icon,
  label,
  value,
  sub,
  tone,
}: {
  icon: typeof Server;
  label: string;
  value: string;
  sub: string;
  tone: "emerald" | "indigo" | "violet" | "sky" | "zinc";
}) {
  const iconTone: Record<typeof tone, string> = {
    emerald: "text-emerald-400 bg-emerald-500/10 border-emerald-500/20",
    indigo: "text-indigo-400 bg-indigo-500/10 border-indigo-500/20",
    violet: "text-violet-400 bg-violet-500/10 border-violet-500/20",
    sky: "text-sky-400 bg-sky-500/10 border-sky-500/20",
    zinc: "text-zinc-300 bg-white/[0.06] border-white/[0.08]",
  };

  return (
    <div className="glass-card glass-card-hover rounded-2xl p-4 space-y-3 transition-colors">
      <div className="flex items-center justify-between">
        <span className="text-xs font-medium text-zinc-400">{label}</span>
        <span
          className={`w-7 h-7 rounded-lg border flex items-center justify-center ${iconTone[tone]}`}
        >
          <Icon className="w-3.5 h-3.5" />
        </span>
      </div>
      <div>
        <div className="text-2xl font-semibold tracking-tight text-zinc-100 tabular-nums">
          {value}
        </div>
        <div className="text-[11px] text-zinc-500 mt-1 truncate">{sub}</div>
      </div>
    </div>
  );
}

function FunnelRow({
  label,
  value,
  max,
  barClass,
}: {
  label: string;
  value: number;
  max: number;
  barClass: string;
}) {
  const widthPct = max > 0 ? Math.min(100, Math.round((value / max) * 100)) : 0;
  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between text-xs">
        <span className="text-zinc-400">{label}</span>
        <span className="font-mono text-zinc-200 tabular-nums">{value}</span>
      </div>
      <div className="h-1.5 rounded-full bg-white/[0.05] overflow-hidden">
        <div
          className={`h-full rounded-full ${barClass} transition-all duration-300`}
          style={{ width: `${value > 0 ? Math.max(3, widthPct) : 0}%` }}
        />
      </div>
    </div>
  );
}
