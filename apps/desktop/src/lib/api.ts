import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppSettings,
  DashboardSnapshot,
  DiscoveredSource,
  LogEvent,
  PipelineReport,
  ProgressEvent,
  SingleCheckResult,
  SourceCheckResult,
} from "../types";

export const api = {
  getDashboardState: () => invoke<DashboardSnapshot>("get_dashboard_state"),
  runFullPipeline: () => invoke<PipelineReport>("run_full_pipeline"),
  cancelPipeline: () => invoke<void>("cancel_pipeline"),

  checkSingleNode: (nodeId: string) =>
    invoke<SingleCheckResult>("check_single_node", { nodeId }),
  toggleNodeQuarantine: (nodeId: string) =>
    invoke<boolean>("toggle_node_quarantine", { nodeId }),
  deleteNode: (nodeId: string) => invoke<void>("delete_node", { nodeId }),

  getSources: () => invoke<string[]>("get_sources"),
  saveSources: (urls: string[]) => invoke<string[]>("save_sources", { urls }),
  checkSingleSource: (url: string) =>
    invoke<SourceCheckResult>("check_single_source", { url }),
  checkAllSources: () => invoke<SourceCheckResult[]>("check_all_sources"),
  discoverSourcesAi: () => invoke<DiscoveredSource[]>("discover_sources_ai"),
  approveDiscoveredSource: (url: string) =>
    invoke<string[]>("approve_discovered_source", { url }),

  getWhitelist: () => invoke<string[]>("get_whitelist"),
  saveWhitelist: (domains: string[]) =>
    invoke<string[]>("save_whitelist", { domains }),

  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (newSettings: AppSettings) =>
    invoke<AppSettings>("save_settings", { newSettings }),
  fetchAvailableModels: (baseUrl: string, apiKey: string) =>
    invoke<string[]>("fetch_available_models", { baseUrl, apiKey }),
  testTelegram: (botToken: string, chatId: string) =>
    invoke<void>("test_telegram", { botToken, chatId }),

  getRecentLogs: () => invoke<LogEvent[]>("get_recent_logs"),
  clearLogs: () => invoke<void>("clear_logs"),
  getSubscriptionContent: (kind: "sub" | "sub_b64" | "sub_reality" | "sub_all") =>
    invoke<string>("get_subscription_content", { kind }),

  onLog: (cb: (event: LogEvent) => void): Promise<UnlistenFn> =>
    listen<LogEvent>("pipeline-log", (e) => cb(e.payload)),
  onProgress: (cb: (event: ProgressEvent) => void): Promise<UnlistenFn> =>
    listen<ProgressEvent>("pipeline-progress", (e) => cb(e.payload)),
  onStateUpdated: (cb: () => void): Promise<UnlistenFn> =>
    listen("state-updated", () => cb()),
};

export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const el = document.createElement("textarea");
      el.value = text;
      el.style.position = "fixed";
      el.style.opacity = "0";
      document.body.appendChild(el);
      el.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(el);
      return ok;
    } catch {
      return false;
    }
  }
}
