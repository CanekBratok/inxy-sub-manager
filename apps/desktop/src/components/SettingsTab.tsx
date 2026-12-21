import { useEffect, useState } from "react";
import {
  Bell,
  Bot,
  Clock,
  Eye,
  EyeOff,
  FolderOpen,
  GitBranch,
  Loader2,
  RefreshCw,
  Save,
  Send,
  Sliders,
} from "lucide-react";
import { api } from "../lib/api";
import type { AppSettings, RuntimeDiagnostics } from "../types";

interface SettingsTabProps {
  diagnostics: RuntimeDiagnostics | null;
  onRefreshDashboard: () => Promise<void>;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

export function SettingsTab({
  diagnostics,
  onRefreshDashboard,
  onToast,
}: SettingsTabProps) {
  const [form, setForm] = useState<AppSettings | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);

  const [showLlmKey, setShowLlmKey] = useState(false);
  const [showTgToken, setShowTgToken] = useState(false);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsList, setModelsList] = useState<string[]>([]);
  const [testingTg, setTestingTg] = useState(false);

  useEffect(() => {
    void api
      .getSettings()
      .then((s) => {
        setForm(s);
        setDirty(false);
      })
      .catch((e) => onToast("error", String(e)));
  }, []);

  if (!form) {
    return (
      <div className="h-64 flex items-center justify-center text-xs text-zinc-500 gap-2">
        <Loader2 className="w-4 h-4 animate-spin" />
        Загрузка настроек...
      </div>
    );
  }

  const patch = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
    setForm((prev) => (prev ? { ...prev, [key]: value } : prev));
    setDirty(true);
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const saved = await api.saveSettings(form);
      setForm(saved);
      setDirty(false);
      onToast("success", "Настройки сохранены в app_settings.json");
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleFetchModels = async () => {
    setLoadingModels(true);
    try {
      const list = await api.fetchAvailableModels(form.llm_base_url, form.llm_api_key);
      setModelsList(list);
      onToast("success", `Загружено моделей: ${list.length}`);
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setLoadingModels(false);
    }
  };

  const handleTestTelegram = async () => {
    setTestingTg(true);
    try {
      await api.testTelegram(form.tg_bot_token, form.tg_chat_id);
      onToast("success", "Тестовое сообщение отправлено в Telegram");
    } catch (err) {
      onToast("error", String(err));
    } finally {
      setTestingTg(false);
    }
  };

  const cleanRepo = form.github_repo
    .trim()
    .replace(/^https?:\/\/github\.com\//, "")
    .replace(/^\/+|\/+$/g, "");
  const previewRawUrl = cleanRepo.includes("/")
    ? `https://raw.githubusercontent.com/${cleanRepo}/${
        form.github_branch.trim() || "sub"
      }/sub_b64.txt`
    : "https://raw.githubusercontent.com/<user>/<repo>/sub/sub_b64.txt";

  return (
    <div className="space-y-5 pb-16">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-zinc-100">
            Настройки
          </h1>
          <p className="text-xs text-zinc-400 mt-0.5">
            Параметры LLM, Telegram-уведомлений, чекера, системного трея и GitHub-подписки
          </p>
        </div>

        <button
          onClick={handleSave}
          disabled={saving || !dirty}
          className="inline-flex items-center gap-2 px-4 py-2 rounded-xl bg-indigo-500 hover:bg-indigo-400 disabled:bg-white/[0.06] disabled:text-zinc-500 text-white text-xs font-medium shadow-lg shadow-indigo-500/20 disabled:shadow-none transition-all"
        >
          {saving ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Save className="w-3.5 h-3.5" />
          )}
          {dirty ? "Сохранить изменения" : "Сохранено"}
        </button>
      </div>

      {/* 1. LLM & GitHub Search */}
      <SectionCard
        icon={Bot}
        title="ИИ-поиск источников (OpenAI-compatible LLM)"
        subtitle="Используется для режима автопоиска новых подписок на GitHub (например, Ghostly Gateway: https://ai.ghostly.su/v1)"
      >
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <Field label="LLM_BASE_URL">
            <input
              value={form.llm_base_url}
              onChange={(e) => patch("llm_base_url", e.target.value)}
              placeholder="https://ai.ghostly.su/v1"
              className="settings-input font-mono"
            />
          </Field>

          <Field label="LLM_API_KEY">
            <div className="relative">
              <input
                type={showLlmKey ? "text" : "password"}
                value={form.llm_api_key}
                onChange={(e) => patch("llm_api_key", e.target.value)}
                placeholder="sk-..."
                className="settings-input font-mono pr-9"
              />
              <button
                type="button"
                onClick={() => setShowLlmKey((v) => !v)}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-zinc-500 hover:text-zinc-300"
              >
                {showLlmKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
              </button>
            </div>
          </Field>

          <Field label="LLM_MODEL">
            <div className="flex gap-2">
              <input
                list="llm-models-datalist"
                value={form.llm_model}
                onChange={(e) => patch("llm_model", e.target.value)}
                placeholder="gpt-6.1-sol"
                className="settings-input font-mono flex-1"
              />
              <datalist id="llm-models-datalist">
                {modelsList.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
              <button
                type="button"
                onClick={handleFetchModels}
                disabled={loadingModels}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.06] hover:bg-white/[0.11] border border-white/[0.08] text-xs text-zinc-200 shrink-0 transition-colors"
                title="Загрузить доступные модели из /v1/models"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${loadingModels ? "animate-spin" : ""}`} />
                Модели
              </button>
            </div>
          </Field>

          <Field label="GITHUB_TOKEN (опционально, повышает лимит поиска)">
            <input
              type="password"
              value={form.github_token}
              onChange={(e) => patch("github_token", e.target.value)}
              placeholder="ghp_..."
              className="settings-input font-mono"
            />
          </Field>
        </div>

        {modelsList.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-1">
            {modelsList.slice(0, 14).map((m) => (
              <button
                key={m}
                type="button"
                onClick={() => patch("llm_model", m)}
                className={`px-2 py-0.5 rounded-md font-mono text-[11px] border transition-colors ${
                  form.llm_model === m
                    ? "bg-indigo-500/20 text-indigo-200 border-indigo-500/40"
                    : "bg-white/[0.03] text-zinc-400 border-white/[0.07] hover:text-zinc-200"
                }`}
              >
                {m}
              </button>
            ))}
          </div>
        )}
      </SectionCard>

      {/* 2. Checker & Whitelist options */}
      <SectionCard
        icon={Sliders}
        title="Параметры фильтрации и проверки"
        subtitle="Соответствуют флагам CLI: --whitelist, --vless-only, --real-check, --top, --max-fails"
      >
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          <ToggleRow
            label="Фильтр белых списков (--whitelist)"
            description="Оставлять VLESS Reality / подходящие транспорты с доменами из sni_whitelist.txt"
            checked={form.whitelist_enabled}
            onChange={(v) => patch("whitelist_enabled", v)}
          />
          <ToggleRow
            label="Только VLESS (--vless-only)"
            description="Искать и проверять только VLESS-узлы (ускоряет проверку и убирает лишние протоколы)"
            checked={form.vless_only}
            onChange={(v) => patch("vless_only", v)}
          />
          <ToggleRow
            label="Проверка реального трафика (--real-check)"
            description="Поднимать xray / sing-box и замерять чистый warm keep-alive пинг до generate_204"
            checked={form.real_check_enabled}
            onChange={(v) => patch("real_check_enabled", v)}
          />
        </div>

        <div className="grid grid-cols-2 md:grid-cols-4 gap-3.5 pt-1">
          <Field label="Топ узлов (--top)">
            <input
              type="number"
              min={1}
              max={1000}
              value={form.top_limit}
              onChange={(e) => patch("top_limit", Math.max(1, Number(e.target.value) || 50))}
              className="settings-input font-mono tabular-nums"
            />
          </Field>

          <Field label="Макс. провалов (--max-fails)">
            <input
              type="number"
              min={1}
              max={20}
              value={form.max_fails}
              onChange={(e) => patch("max_fails", Math.max(1, Number(e.target.value) || 3))}
              className="settings-input font-mono tabular-nums"
            />
          </Field>

          <Field label="Потоки TCP/TLS (Этап 1)">
            <input
              type="number"
              min={10}
              max={200}
              value={form.stage1_concurrency}
              onChange={(e) =>
                patch("stage1_concurrency", Math.min(200, Math.max(10, Number(e.target.value) || 75)))
              }
              className="settings-input font-mono tabular-nums"
            />
          </Field>

          <Field label="Потоки xray/sing-box (Этап 2)">
            <input
              type="number"
              min={1}
              max={32}
              value={form.stage2_concurrency}
              onChange={(e) =>
                patch("stage2_concurrency", Math.min(32, Math.max(1, Number(e.target.value) || 12)))
              }
              className="settings-input font-mono tabular-nums"
            />
          </Field>
        </div>
      </SectionCard>

      {/* 3. Background & Tray */}
      <SectionCard
        icon={Clock}
        title="Фоновая автопроверка и системный трей"
        subtitle="Поддерживайте подписку актуальной на ПК автоматически"
      >
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          <ToggleRow
            label="Автопроверка в фоне"
            description="Периодически обновлять источники и перепроверять узлы по таймеру"
            checked={form.auto_check_enabled}
            onChange={(v) => patch("auto_check_enabled", v)}
          />
          <ToggleRow
            label="Сворачивать в системный трей"
            description="При нажатии на крестик приложение продолжит работать в трее"
            checked={form.minimize_to_tray}
            onChange={(v) => patch("minimize_to_tray", v)}
          />
        </div>

        <div className="max-w-xs pt-1">
          <Field label="Интервал фоновой проверки (минуты)">
            <input
              type="number"
              min={5}
              max={720}
              value={form.auto_check_interval_mins}
              onChange={(e) =>
                patch("auto_check_interval_mins", Math.max(5, Number(e.target.value) || 30))
              }
              className="settings-input font-mono tabular-nums"
            />
          </Field>
        </div>
      </SectionCard>

      {/* 4. GitHub Subscription */}
      <SectionCard
        icon={GitBranch}
        title="GitHub-репозиторий для INXY (ветка sub)"
        subtitle="Используется для генерации raw-ссылки и QR-кода на вкладке Дашборд"
      >
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
          <div className="md:col-span-2">
            <Field label="Репозиторий (user/repo)">
              <input
                value={form.github_repo}
                onChange={(e) => patch("github_repo", e.target.value)}
                placeholder="username/inxy-sub-manager"
                className="settings-input font-mono"
              />
            </Field>
          </div>
          <Field label="Ветка подписки">
            <input
              value={form.github_branch}
              onChange={(e) => patch("github_branch", e.target.value)}
              placeholder="sub"
              className="settings-input font-mono"
            />
          </Field>
        </div>
        <div className="text-[11px] font-mono text-zinc-400 bg-[#09090d] border border-white/[0.06] rounded-lg px-3 py-2 break-all">
          {previewRawUrl}
        </div>
      </SectionCard>

      {/* 5. Telegram Alerts */}
      <SectionCard
        icon={Bell}
        title="Telegram-уведомления"
        subtitle="Отправлять алерт, если число живых узлов опустилось ниже порога"
      >
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
          <Field label="TG_BOT_TOKEN">
            <div className="relative">
              <input
                type={showTgToken ? "text" : "password"}
                value={form.tg_bot_token}
                onChange={(e) => patch("tg_bot_token", e.target.value)}
                placeholder="123456:ABC-DEF..."
                className="settings-input font-mono pr-9"
              />
              <button
                type="button"
                onClick={() => setShowTgToken((v) => !v)}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-zinc-500 hover:text-zinc-300"
              >
                {showTgToken ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
              </button>
            </div>
          </Field>

          <Field label="TG_CHAT_ID">
            <input
              value={form.tg_chat_id}
              onChange={(e) => patch("tg_chat_id", e.target.value)}
              placeholder="-1001234567890"
              className="settings-input font-mono"
            />
          </Field>

          <Field label="Порог алерта (живых узлов <)">
            <div className="flex gap-2">
              <input
                type="number"
                min={1}
                max={100}
                value={form.alert_threshold}
                onChange={(e) =>
                  patch("alert_threshold", Math.max(1, Number(e.target.value) || 5))
                }
                className="settings-input font-mono tabular-nums flex-1"
              />
              <button
                type="button"
                onClick={handleTestTelegram}
                disabled={testingTg}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/[0.06] hover:bg-white/[0.11] border border-white/[0.08] text-xs text-zinc-200 shrink-0 transition-colors"
              >
                {testingTg ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Send className="w-3.5 h-3.5" />
                )}
                Тест
              </button>
            </div>
          </Field>
        </div>
      </SectionCard>

      {/* 6. Paths & Binaries */}
      <SectionCard
        icon={FolderOpen}
        title="Пути к файлам и бинарникам"
        subtitle="Оставьте пути xray / sing-box пустыми для автопоиска в PATH и папке ./bin"
      >
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <Field label="Рабочая директория (sources.txt, state.json, sub*.txt)">
            <input
              value={form.work_dir}
              onChange={(e) => patch("work_dir", e.target.value)}
              className="settings-input font-mono"
            />
          </Field>

          <Field
            label={`GeoLite2-Country.mmdb (${
              diagnostics?.geoip_loaded ? "найден ✓" : "не найден"
            })`}
          >
            <input
              value={form.geoip_path}
              onChange={(e) => patch("geoip_path", e.target.value)}
              placeholder="GeoLite2-Country.mmdb"
              className="settings-input font-mono"
            />
          </Field>

          <Field
            label={`Путь к xray (${diagnostics?.xray_path ? "найден ✓" : "не найден в PATH"})`}
          >
            <input
              value={form.xray_bin}
              onChange={(e) => patch("xray_bin", e.target.value)}
              placeholder={diagnostics?.xray_path ?? "Автопоиск (xray)"}
              className="settings-input font-mono"
            />
          </Field>

          <Field
            label={`Путь к sing-box (${
              diagnostics?.singbox_path ? "найден ✓" : "не найден в PATH"
            })`}
          >
            <input
              value={form.singbox_bin}
              onChange={(e) => patch("singbox_bin", e.target.value)}
              placeholder={diagnostics?.singbox_path ?? "Автопоиск (sing-box)"}
              className="settings-input font-mono"
            />
          </Field>
        </div>
      </SectionCard>

      <style>{`
        .settings-input {
          width: 100%;
          padding: 0.5rem 0.75rem;
          border-radius: 0.625rem;
          background-color: #09090d;
          border: 1px solid rgba(255, 255, 255, 0.08);
          color: #f4f4f5;
          font-size: 0.75rem;
          line-height: 1.25rem;
          outline: none;
          transition: border-color 150ms;
        }
        .settings-input:focus {
          border-color: rgba(99, 102, 241, 0.65);
        }
        .settings-input::placeholder {
          color: #52525b;
        }
      `}</style>
    </div>
  );
}

function SectionCard({
  icon: Icon,
  title,
  subtitle,
  children,
}: {
  icon: typeof Bot;
  title: string;
  subtitle: string;
  children: React.ReactNode;
}) {
  return (
    <section className="glass-card rounded-2xl p-5 space-y-4">
      <div className="flex items-start gap-3">
        <div className="w-8 h-8 rounded-lg bg-indigo-500/10 border border-indigo-500/20 flex items-center justify-center shrink-0 mt-0.5">
          <Icon className="w-4 h-4 text-indigo-400" />
        </div>
        <div>
          <h2 className="text-sm font-semibold text-zinc-100">{title}</h2>
          <p className="text-xs text-zinc-400 mt-0.5">{subtitle}</p>
        </div>
      </div>
      {children}
    </section>
  );
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="block space-y-1.5">
      <span className="block text-[11px] font-medium text-zinc-400">{label}</span>
      {children}
    </label>
  );
}

function ToggleRow({
  label,
  description,
  checked,
  onChange,
}: {
  label: string;
  description: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <div
      onClick={() => onChange(!checked)}
      className="cursor-pointer rounded-xl bg-[#0a0b10] border border-white/[0.06] hover:border-white/[0.12] px-3.5 py-3 flex items-center justify-between gap-3 transition-colors"
    >
      <div className="min-w-0">
        <div className="text-xs font-medium text-zinc-100">{label}</div>
        <div className="text-[11px] text-zinc-500 mt-0.5">{description}</div>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        className={`relative w-10 h-[22px] rounded-full transition-colors shrink-0 ${
          checked ? "bg-indigo-500" : "bg-zinc-700"
        }`}
      >
        <span
          className={`block w-4 h-4 rounded-full bg-white shadow transform transition-transform ${
            checked ? "translate-x-5" : "translate-x-1"
          }`}
        />
      </button>
    </div>
  );
}
