import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertCircle, CheckCircle2, Info } from "lucide-react";
import { Sidebar } from "./components/Sidebar";
import { OverviewTab } from "./components/OverviewTab";
import { NodesTab } from "./components/NodesTab";
import { SourcesTab } from "./components/SourcesTab";
import { WhitelistTab } from "./components/WhitelistTab";
import { SettingsTab } from "./components/SettingsTab";
import { LogsTab } from "./components/LogsTab";
import { api } from "./lib/api";
import type {
  DashboardSnapshot,
  LogEvent,
  ProgressEvent,
  TabId,
  ToastMessage,
} from "./types";

const MAX_UI_LOGS = 800;

export function App() {
  const [activeTab, setActiveTab] = useState<TabId>("overview");
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [logs, setLogs] = useState<LogEvent[]>([]);
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [isRunning, setIsRunning] = useState(false);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const toastSeq = useRef(1);

  const pushToast = useCallback((kind: ToastMessage["kind"], text: string) => {
    const id = toastSeq.current++;
    setToasts((prev) => [...prev.slice(-3), { id, kind, text }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 3600);
  }, []);

  const refreshDashboard = useCallback(async () => {
    try {
      const data = await api.getDashboardState();
      setSnapshot(data);
      setIsRunning(data.is_running);
    } catch (err) {
      pushToast("error", `Ошибка загрузки состояния: ${String(err)}`);
    }
  }, [pushToast]);

  useEffect(() => {
    void refreshDashboard();
    void api
      .getRecentLogs()
      .then(setLogs)
      .catch(() => {});

    let unlistenLog: (() => void) | undefined;
    let unlistenProgress: (() => void) | undefined;
    let unlistenState: (() => void) | undefined;

    const subscribe = async () => {
      unlistenLog = await api.onLog((evt) => {
        setLogs((prev) => {
          const next = [...prev, evt];
          return next.length > MAX_UI_LOGS ? next.slice(next.length - MAX_UI_LOGS) : next;
        });
      });
      unlistenProgress = await api.onProgress((evt) => {
        setProgress(evt);
        if (evt.done) {
          setIsRunning(false);
        } else {
          setIsRunning(true);
        }
      });
      unlistenState = await api.onStateUpdated(() => {
        void refreshDashboard();
      });
    };

    void subscribe();

    return () => {
      unlistenLog?.();
      unlistenProgress?.();
      unlistenState?.();
    };
  }, [refreshDashboard]);

  const handleRunPipeline = async () => {
    setIsRunning(true);
    setProgress({
      phase: "fetch",
      current: 0,
      total: 0,
      message: "Инициализация проверки...",
      done: false,
    });
    try {
      const report = await api.runFullPipeline();
      await refreshDashboard();
      if (report.cancelled) {
        pushToast("info", "Проверка остановлена");
      } else {
        pushToast(
          "success",
          `Обновлено! Живых узлов: ${report.stats.active_alive} (в sub_b64.txt: ${report.stats.exported_top})`
        );
      }
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setIsRunning(false);
    }
  };

  const handleCancelPipeline = async () => {
    try {
      await api.cancelPipeline();
      pushToast("info", "Запрошена остановка проверки...");
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleClearLogs = async () => {
    try {
      await api.clearLogs();
      setLogs([]);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const errorLogCount = useMemo(
    () => logs.filter((l) => l.level === "error").length,
    [logs]
  );

  return (
    <div className="h-screen w-screen flex bg-[#09090d] text-zinc-100 overflow-hidden">
      <Sidebar
        activeTab={activeTab}
        onSelectTab={setActiveTab}
        snapshot={snapshot}
        logCount={logs.length}
        errorLogCount={errorLogCount}
      />

      <main className="flex-1 min-w-0 h-full overflow-y-auto ambient-bg">
        <div
          className={`max-w-[1440px] mx-auto p-6 ${
            activeTab === "nodes" || activeTab === "logs" ? "h-full" : ""
          }`}
        >
          {activeTab === "overview" && (
            <OverviewTab
              snapshot={snapshot}
              progress={progress}
              isRunning={isRunning}
              onRunPipeline={handleRunPipeline}
              onCancelPipeline={handleCancelPipeline}
              onNavigate={setActiveTab}
              onToast={pushToast}
            />
          )}

          {activeTab === "nodes" && (
            <NodesTab
              nodes={snapshot?.nodes ?? []}
              onRefresh={refreshDashboard}
              onToast={pushToast}
            />
          )}

          {activeTab === "sources" && (
            <SourcesTab
              onRefreshDashboard={refreshDashboard}
              onToast={pushToast}
            />
          )}

          {activeTab === "whitelist" && (
            <WhitelistTab
              onRefreshDashboard={refreshDashboard}
              onToast={pushToast}
            />
          )}

          {activeTab === "settings" && (
            <SettingsTab
              diagnostics={snapshot?.diagnostics ?? null}
              onRefreshDashboard={refreshDashboard}
              onToast={pushToast}
            />
          )}

          {activeTab === "logs" && (
            <LogsTab
              logs={logs}
              onClear={handleClearLogs}
              onToast={pushToast}
            />
          )}
        </div>
      </main>

      {/* Toast stack */}
      <div className="fixed bottom-4 right-4 z-50 flex flex-col gap-2 max-w-sm pointer-events-none">
        {toasts.map((t) => (
          <div
            key={t.id}
            className={`pointer-events-auto flex items-center gap-2.5 px-3.5 py-2.5 rounded-xl border text-xs shadow-2xl backdrop-blur-md ${
              t.kind === "success"
                ? "bg-emerald-950/90 border-emerald-500/35 text-emerald-100"
                : t.kind === "error"
                  ? "bg-rose-950/90 border-rose-500/35 text-rose-100"
                  : "bg-zinc-900/95 border-white/15 text-zinc-100"
            }`}
          >
            {t.kind === "success" ? (
              <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
            ) : t.kind === "error" ? (
              <AlertCircle className="w-4 h-4 text-rose-400 shrink-0" />
            ) : (
              <Info className="w-4 h-4 text-indigo-400 shrink-0" />
            )}
            <span className="leading-snug">{t.text}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

export default App;
