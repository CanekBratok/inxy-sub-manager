export type Protocol = "vless" | "vmess" | "shadowsocks" | "trojan" | "hysteria2";

export type LogLevel = "info" | "success" | "warn" | "error" | "dropped";

export type TabId =
  | "overview"
  | "nodes"
  | "sources"
  | "whitelist"
  | "settings"
  | "logs";

export interface LogEvent {
  timestamp: string;
  level: LogLevel;
  category: string;
  message: string;
}

export interface ProgressEvent {
  phase: string;
  current: number;
  total: number;
  message: string;
  done: boolean;
}

export interface RunStats {
  sources_total: number;
  sources_ok: number;
  raw_extracted: number;
  unique_candidates: number;
  after_whitelist: number;
  stage1_passed: number;
  stage2_passed: number;
  active_alive: number;
  quarantined_count: number;
  exported_top: number;
  exported_reality: number;
  exported_all: number;
  avg_latency_ms: number | null;
  avg_uptime_pct: number;
  duration_secs: number;
  real_check_used: boolean;
  real_check_engine: string | null;
}

export interface NodeView {
  id: string;
  raw_uri: string;
  tagged_uri: string;
  display_tag: string;
  protocol: Protocol;
  host: string;
  port: number;
  sni: string | null;
  security: string | null;
  transport: string | null;
  is_reality: boolean;
  success_count: number;
  total_checks: number;
  uptime_pct: number;
  consecutive_failures: number;
  last_latency_ms: number | null;
  avg_latency_ms: number | null;
  country: string;
  quarantined: boolean;
  manual_quarantine: boolean;
  last_checked: string;
  last_check_real: boolean;
}

export interface RuntimeDiagnostics {
  xray_path: string | null;
  singbox_path: string | null;
  geoip_loaded: boolean;
  work_dir: string;
}

export interface DashboardSnapshot {
  is_running: boolean;
  last_updated: string | null;
  last_discovery: string | null;
  alive_count: number;
  quarantined_count: number;
  reality_count: number;
  sources_count: number;
  whitelist_count: number;
  avg_latency_ms: number | null;
  avg_uptime_pct: number;
  last_run_stats: RunStats;
  inxy_url: string | null;
  sub_b64_available: boolean;
  diagnostics: RuntimeDiagnostics;
  nodes: NodeView[];
}

export interface AppSettings {
  work_dir: string;
  llm_api_key: string;
  llm_base_url: string;
  llm_model: string;
  github_token: string;
  tg_bot_token: string;
  tg_chat_id: string;
  alert_threshold: number;
  top_limit: number;
  max_fails: number;
  whitelist_enabled: boolean;
  vless_only: boolean;
  real_check_enabled: boolean;
  stage1_concurrency: number;
  stage2_concurrency: number;
  geoip_path: string;
  xray_bin: string;
  singbox_bin: string;
  auto_check_enabled: boolean;
  auto_check_interval_mins: number;
  minimize_to_tray: boolean;
  github_repo: string;
  github_branch: string;
}

export interface SourceCheckResult {
  url: string;
  ok: boolean;
  status_code: number | null;
  latency_ms: number;
  valid_nodes: number;
  vless_nodes: number;
  error: string | null;
}

export interface DiscoveredSource {
  platform: string;
  repo: string;
  raw_url: string;
  reason: string;
  confidence: number;
  verified: boolean;
  status_code: number | null;
  valid_nodes: number;
  vless_nodes: number;
  already_exists: boolean;
  error: string | null;
}

export interface SingleCheckResult {
  node_id: string;
  stage1_ok: boolean;
  stage2_ok: boolean | null;
  latency_ms: number | null;
  engine: string | null;
  error: string | null;
}

export interface PipelineReport {
  stats: RunStats;
  cancelled: boolean;
  telegram_alert_sent: boolean;
  sub_path: string;
  sub_b64_path: string;
  sub_reality_path: string;
  sub_all_path: string;
}

export interface ToastMessage {
  id: number;
  kind: "success" | "error" | "info";
  text: string;
}

export function protocolLabel(p: Protocol): string {
  switch (p) {
    case "vless":
      return "VLESS";
    case "vmess":
      return "VMess";
    case "shadowsocks":
      return "SS";
    case "trojan":
      return "Trojan";
    case "hysteria2":
      return "HY2";
  }
}

export function formatRelativeTime(iso: string | null): string {
  if (!iso) return "Никогда";
  const date = new Date(iso);
  const diffSec = Math.max(0, Math.floor((Date.now() - date.getTime()) / 1000));
  if (diffSec < 60) return "только что";
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins} мин назад`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours} ч назад`;
  return date.toLocaleDateString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}
