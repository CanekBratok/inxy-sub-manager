import { useMemo, useState } from "react";
import {
  Check,
  Copy,
  RefreshCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  ShieldOff,
  Trash2,
} from "lucide-react";
import { api, copyToClipboard } from "../lib/api";
import { protocolLabel, type NodeView, type Protocol } from "../types";

interface NodesTabProps {
  nodes: NodeView[];
  onRefresh: () => Promise<void>;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

export function NodesTab({ nodes, onRefresh, onToast }: NodesTabProps) {
  const [search, setSearch] = useState("");
  const [countryFilter, setCountryFilter] = useState("ALL");
  const [protocolFilter, setProtocolFilter] = useState<"ALL" | Protocol>("ALL");
  const [sniFilter, setSniFilter] = useState("");
  const [onlyReality, setOnlyReality] = useState(false);
  const [hideQuarantine, setHideQuarantine] = useState(false);
  const [checkingId, setCheckingId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const countries = useMemo(() => {
    const set = new Set<string>();
    for (const n of nodes) {
      if (n.country) set.add(n.country);
    }
    return Array.from(set).sort();
  }, [nodes]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const sniQ = sniFilter.trim().toLowerCase();
    return nodes.filter((n) => {
      if (onlyReality && !n.is_reality) return false;
      if (hideQuarantine && (n.quarantined || n.manual_quarantine)) return false;
      if (countryFilter !== "ALL" && n.country !== countryFilter) return false;
      if (protocolFilter !== "ALL" && n.protocol !== protocolFilter) return false;
      if (sniQ && !(n.sni ?? "").toLowerCase().includes(sniQ)) return false;
      if (q) {
        const hay = `${n.host}:${n.port} ${n.sni ?? ""} ${n.country} ${n.protocol} ${n.display_tag}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [nodes, search, countryFilter, protocolFilter, sniFilter, onlyReality, hideQuarantine]);

  const handleCopy = async (node: NodeView) => {
    const ok = await copyToClipboard(node.tagged_uri);
    if (ok) {
      setCopiedId(node.id);
      setTimeout(() => setCopiedId(null), 1500);
      onToast("success", `Скопирован ключ ${node.display_tag}`);
    }
  };

  const handleCheckNode = async (node: NodeView) => {
    setCheckingId(node.id);
    try {
      const res = await api.checkSingleNode(node.id);
      if (res.stage1_ok && res.stage2_ok !== false) {
        onToast(
          "success",
          `Узел ${node.host}:${node.port} работает (${res.latency_ms ?? "?"} мс${
            res.engine ? ` • ${res.engine}` : ""
          })`
        );
      } else {
        onToast(
          "error",
          `Узел ${node.host}:${node.port} не ответил: ${res.error ?? "ошибка"}`
        );
      }
      await onRefresh();
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setCheckingId(null);
    }
  };

  const handleToggleQuarantine = async (node: NodeView) => {
    try {
      const quarantined = await api.toggleNodeQuarantine(node.id);
      onToast(
        "info",
        quarantined
          ? `Узел ${node.host} отправлен в карантин`
          : `Узел ${node.host} возвращён из карантина`
      );
      await onRefresh();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleDelete = async (node: NodeView) => {
    try {
      await api.deleteNode(node.id);
      onToast("info", `Узел ${node.host}:${node.port} удалён`);
      await onRefresh();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  return (
    <div className="space-y-4 h-full flex flex-col">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-zinc-100">
            Серверы ({filtered.length}
            {filtered.length !== nodes.length ? ` из ${nodes.length}` : ""})
          </h1>
          <p className="text-xs text-zinc-400 mt-0.5">
            Сортировка по стабильности: сначала здоровые по аптайму, затем по минимальному пингу
          </p>
        </div>
      </div>

      {/* Filters toolbar */}
      <div className="glass-card rounded-2xl p-3 flex flex-wrap items-center gap-2.5">
        <div className="relative flex-1 min-w-[200px]">
          <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-3 top-1/2 -translate-y-1/2" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Поиск по IP, хосту, тегу..."
            className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
          />
        </div>

        <input
          value={sniFilter}
          onChange={(e) => setSniFilter(e.target.value)}
          placeholder="Фильтр SNI (vk.com...)"
          className="w-40 px-3 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
        />

        <select
          value={countryFilter}
          onChange={(e) => setCountryFilter(e.target.value)}
          className="px-2.5 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-200 focus:outline-none focus:border-indigo-500/60"
        >
          <option value="ALL">Все страны</option>
          {countries.map((c) => (
            <option key={c} value={c}>
              [{c}]
            </option>
          ))}
        </select>

        <select
          value={protocolFilter}
          onChange={(e) => setProtocolFilter(e.target.value as "ALL" | Protocol)}
          className="px-2.5 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-200 focus:outline-none focus:border-indigo-500/60"
        >
          <option value="ALL">Все протоколы</option>
          <option value="vless">VLESS</option>
          <option value="vmess">VMess</option>
          <option value="trojan">Trojan</option>
          <option value="shadowsocks">Shadowsocks</option>
          <option value="hysteria2">Hysteria2</option>
        </select>

        <button
          onClick={() => setOnlyReality((v) => !v)}
          className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border transition-colors ${
            onlyReality
              ? "bg-indigo-500/20 text-indigo-200 border-indigo-500/40"
              : "bg-white/[0.03] text-zinc-400 border-white/[0.07] hover:text-zinc-200"
          }`}
        >
          <ShieldCheck className="w-3.5 h-3.5" />
          Только Reality
        </button>

        <button
          onClick={() => setHideQuarantine((v) => !v)}
          className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border transition-colors ${
            hideQuarantine
              ? "bg-amber-500/15 text-amber-200 border-amber-500/35"
              : "bg-white/[0.03] text-zinc-400 border-white/[0.07] hover:text-zinc-200"
          }`}
        >
          <ShieldOff className="w-3.5 h-3.5" />
          Скрыть карантин
        </button>
      </div>

      {/* Table */}
      <div className="glass-card rounded-2xl overflow-hidden flex-1 min-h-0 flex flex-col">
        <div className="overflow-auto flex-1">
          <table className="w-full text-left border-collapse">
            <thead className="sticky top-0 z-10 bg-[#11121a] border-b border-white/[0.07] text-[11px] uppercase tracking-wider text-zinc-500">
              <tr>
                <th className="py-2.5 px-3 font-semibold">Страна</th>
                <th className="py-2.5 px-3 font-semibold">Сервер</th>
                <th className="py-2.5 px-3 font-semibold">Протокол</th>
                <th className="py-2.5 px-3 font-semibold">SNI / Host</th>
                <th className="py-2.5 px-3 font-semibold">Пинг</th>
                <th className="py-2.5 px-3 font-semibold">Аптайм</th>
                <th className="py-2.5 px-3 font-semibold text-right">Действия</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-white/[0.04] text-xs">
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={7} className="py-12 text-center text-zinc-500">
                    {nodes.length === 0
                      ? "Узлы ещё не собраны. Нажмите «Обновить и проверить сейчас» на вкладке Дашборд."
                      : "По выбранным фильтрам узлы не найдены."}
                  </td>
                </tr>
              ) : (
                filtered.map((node) => {
                  const isQuarantined = node.quarantined || node.manual_quarantine;
                  const latency = node.last_latency_ms ?? node.avg_latency_ms;
                  return (
                    <tr
                      key={node.id}
                      className={`hover:bg-white/[0.03] transition-colors ${
                        isQuarantined ? "opacity-65" : ""
                      }`}
                    >
                      <td className="py-2.5 px-3 whitespace-nowrap">
                        <span className="inline-flex items-center px-2 py-0.5 rounded-md font-mono text-[11px] font-semibold bg-white/[0.06] text-zinc-200 border border-white/[0.07]">
                          {node.country || "XX"}
                        </span>
                      </td>

                      <td className="py-2.5 px-3">
                        <div className="font-mono text-zinc-200 truncate max-w-[210px]">
                          {node.host}:{node.port}
                        </div>
                        <div className="text-[10.5px] text-zinc-500 flex items-center gap-1.5 mt-0.5">
                          <span>{node.transport ?? "tcp"}</span>
                          {node.last_check_real && (
                            <span className="text-emerald-400/90">• 204 OK</span>
                          )}
                          {isQuarantined && (
                            <span className="text-amber-400 flex items-center gap-0.5">
                              <ShieldAlert className="w-3 h-3" />
                              карантин ({node.consecutive_failures})
                            </span>
                          )}
                        </div>
                      </td>

                      <td className="py-2.5 px-3 whitespace-nowrap">
                        <div className="flex items-center gap-1.5">
                          <span className="px-2 py-0.5 rounded-md text-[11px] font-medium bg-zinc-800 text-zinc-200 border border-white/[0.07]">
                            {protocolLabel(node.protocol)}
                          </span>
                          {node.is_reality && (
                            <span className="px-1.5 py-0.5 rounded-md text-[10px] font-semibold bg-indigo-500/20 text-indigo-300 border border-indigo-500/30">
                              REALITY
                            </span>
                          )}
                        </div>
                      </td>

                      <td className="py-2.5 px-3">
                        <span className="font-mono text-[11.5px] text-zinc-300 truncate block max-w-[170px]">
                          {node.sni ?? "—"}
                        </span>
                      </td>

                      <td className="py-2.5 px-3 whitespace-nowrap">
                        <PingBadge latency={latency} />
                      </td>

                      <td className="py-2.5 px-3 whitespace-nowrap">
                        <UptimeBadge
                          pct={node.uptime_pct}
                          success={node.success_count}
                          total={node.total_checks}
                        />
                      </td>

                      <td className="py-2.5 px-3 whitespace-nowrap">
                        <div className="flex items-center justify-end gap-1">
                          <button
                            onClick={() => handleCopy(node)}
                            title="Копировать ключ"
                            className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.1] text-zinc-300 transition-colors"
                          >
                            {copiedId === node.id ? (
                              <Check className="w-3.5 h-3.5 text-emerald-400" />
                            ) : (
                              <Copy className="w-3.5 h-3.5" />
                            )}
                          </button>
                          <button
                            onClick={() => handleCheckNode(node)}
                            disabled={checkingId === node.id}
                            title="Проверить узел сейчас"
                            className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-indigo-500/20 text-zinc-300 hover:text-indigo-300 transition-colors disabled:opacity-50"
                          >
                            <RefreshCw
                              className={`w-3.5 h-3.5 ${
                                checkingId === node.id ? "animate-spin text-indigo-400" : ""
                              }`}
                            />
                          </button>
                          <button
                            onClick={() => handleToggleQuarantine(node)}
                            title={isQuarantined ? "Вернуть из карантина" : "В карантин"}
                            className={`p-1.5 rounded-lg transition-colors ${
                              isQuarantined
                                ? "bg-amber-500/20 text-amber-300 hover:bg-amber-500/30"
                                : "bg-white/[0.04] hover:bg-amber-500/15 text-zinc-400 hover:text-amber-300"
                            }`}
                          >
                            <ShieldAlert className="w-3.5 h-3.5" />
                          </button>
                          <button
                            onClick={() => handleDelete(node)}
                            title="Удалить узел"
                            className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-rose-500/20 text-zinc-400 hover:text-rose-300 transition-colors"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

function PingBadge({ latency }: { latency: number | null }) {
  if (latency === null) {
    return <span className="text-zinc-500 font-mono">—</span>;
  }
  const tone =
    latency < 90
      ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/25"
      : latency < 200
        ? "bg-amber-500/15 text-amber-300 border-amber-500/25"
        : "bg-rose-500/15 text-rose-300 border-rose-500/25";
  return (
    <span
      className={`inline-flex items-center px-2 py-0.5 rounded-md font-mono text-[11px] tabular-nums border ${tone}`}
    >
      {latency} ms
    </span>
  );
}

function UptimeBadge({
  pct,
  success,
  total,
}: {
  pct: number;
  success: number;
  total: number;
}) {
  const tone =
    pct >= 80
      ? "text-emerald-300"
      : pct >= 50
        ? "text-amber-300"
        : "text-rose-300";
  return (
    <div className="flex items-center gap-2" title={`${success} из ${total} проверок`}>
      <span className={`font-mono text-[11.5px] font-medium tabular-nums ${tone}`}>
        {Math.round(pct)}%
      </span>
      <span className="text-[10.5px] text-zinc-500 font-mono tabular-nums">
        ({success}/{total})
      </span>
    </div>
  );
}
