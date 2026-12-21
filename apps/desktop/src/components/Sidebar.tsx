import {
  Activity,
  Globe,
  LayoutDashboard,
  Radio,
  Server,
  Settings,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import type { DashboardSnapshot, TabId } from "../types";

interface SidebarProps {
  activeTab: TabId;
  onSelectTab: (tab: TabId) => void;
  snapshot: DashboardSnapshot | null;
  logCount: number;
  errorLogCount: number;
}

export function Sidebar({
  activeTab,
  onSelectTab,
  snapshot,
  logCount,
  errorLogCount,
}: SidebarProps) {
  const navItems: {
    id: TabId;
    label: string;
    icon: typeof LayoutDashboard;
    badge?: string | number;
    badgeTone?: "default" | "accent" | "danger";
  }[] = [
    {
      id: "overview",
      label: "Дашборд",
      icon: LayoutDashboard,
    },
    {
      id: "nodes",
      label: "Серверы",
      icon: Server,
      badge: snapshot?.alive_count ?? 0,
      badgeTone: (snapshot?.alive_count ?? 0) > 0 ? "accent" : "default",
    },
    {
      id: "sources",
      label: "Источники и ИИ",
      icon: Radio,
      badge: snapshot?.sources_count ?? 0,
    },
    {
      id: "whitelist",
      label: "Белые списки",
      icon: ShieldCheck,
      badge: snapshot?.whitelist_count ?? 0,
    },
    {
      id: "settings",
      label: "Настройки",
      icon: Settings,
    },
    {
      id: "logs",
      label: "Логи",
      icon: Terminal,
      badge: errorLogCount > 0 ? errorLogCount : logCount > 0 ? logCount : undefined,
      badgeTone: errorLogCount > 0 ? "danger" : "default",
    },
  ];

  const diag = snapshot?.diagnostics;

  return (
    <aside className="w-60 shrink-0 h-full bg-[#0c0d11] border-r border-white/[0.06] flex flex-col select-none">
      {/* Brand header */}
      <div className="px-4 pt-5 pb-4 flex items-center gap-3">
        <div className="w-9 h-9 rounded-xl bg-gradient-to-br from-indigo-500/30 to-violet-600/20 border border-indigo-400/30 flex items-center justify-center shadow-lg shadow-indigo-950/50">
          <Activity className="w-[18px] h-[18px] text-indigo-400" />
        </div>
        <div className="min-w-0">
          <div className="text-[13.5px] font-semibold tracking-tight text-zinc-100 truncate">
            INXY Sub Manager
          </div>
          <div className="text-[11px] text-zinc-500 flex items-center gap-1.5">
            <span
              className={`w-1.5 h-1.5 rounded-full ${
                snapshot?.is_running
                  ? "bg-indigo-400 animate-pulse"
                  : (snapshot?.alive_count ?? 0) > 0
                    ? "bg-emerald-400"
                    : "bg-zinc-600"
              }`}
            />
            {snapshot?.is_running ? "Идёт проверка..." : "Whitelist Reality"}
          </div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex-1 px-2.5 py-2 space-y-0.5 overflow-y-auto">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.id;
          return (
            <button
              key={item.id}
              onClick={() => onSelectTab(item.id)}
              className={`w-full flex items-center justify-between px-3 py-2 rounded-lg text-[13px] font-medium transition-all duration-150 ${
                active
                  ? "bg-white/[0.08] text-zinc-100 shadow-sm border border-white/[0.06]"
                  : "text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.04] border border-transparent"
              }`}
            >
              <span className="flex items-center gap-2.5 truncate">
                <Icon
                  className={`w-4 h-4 shrink-0 ${
                    active ? "text-indigo-400" : "text-zinc-500"
                  }`}
                />
                <span className="truncate">{item.label}</span>
              </span>
              {item.badge !== undefined && (
                <span
                  className={`text-[11px] tabular-nums px-1.5 py-0.5 rounded-md font-medium ${
                    item.badgeTone === "accent"
                      ? "bg-indigo-500/15 text-indigo-300 border border-indigo-500/20"
                      : item.badgeTone === "danger"
                        ? "bg-rose-500/15 text-rose-300 border border-rose-500/20"
                        : "bg-white/[0.05] text-zinc-400"
                  }`}
                >
                  {item.badge}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      {/* Engine diagnostics footer */}
      <div className="p-3 m-2.5 rounded-xl bg-white/[0.025] border border-white/[0.06] space-y-2">
        <div className="text-[10.5px] uppercase tracking-wider text-zinc-500 font-semibold flex items-center gap-1.5">
          <Globe className="w-3 h-3" />
          Модули ядра
        </div>
        <div className="grid grid-cols-3 gap-1.5 text-[11px]">
          <StatusPill label="xray" active={Boolean(diag?.xray_path)} />
          <StatusPill label="sing" active={Boolean(diag?.singbox_path)} />
          <StatusPill label="GeoIP" active={Boolean(diag?.geoip_loaded)} />
        </div>
      </div>
    </aside>
  );
}

function StatusPill({ label, active }: { label: string; active: boolean }) {
  return (
    <div
      className={`px-2 py-1 rounded-md text-center font-mono text-[10.5px] border ${
        active
          ? "bg-emerald-500/10 text-emerald-300 border-emerald-500/20"
          : "bg-zinc-900/70 text-zinc-500 border-white/[0.05]"
      }`}
      title={active ? `${label} обнаружен` : `${label} не найден`}
    >
      {label}
    </div>
  );
}
