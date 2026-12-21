import { useEffect, useMemo, useState } from "react";
import { Plus, Search, ShieldCheck, Trash2, X } from "lucide-react";
import { api } from "../lib/api";

interface WhitelistTabProps {
  onRefreshDashboard: () => Promise<void>;
  onToast: (kind: "success" | "error" | "info", text: string) => void;
}

const PRESET_GROUPS: { label: string; domains: string[] }[] = [
  {
    label: "Экосистема VK / Яндекс",
    domains: [
      "vk.com",
      "vk.ru",
      "userapi.com",
      "mail.ru",
      "ok.ru",
      "dzen.ru",
      "max.ru",
      "yandex.ru",
      "ya.ru",
      "yastatic.net",
      "kinopoisk.ru",
    ],
  },
  {
    label: "Банки и госсервисы",
    domains: [
      "gosuslugi.ru",
      "sberbank.ru",
      "sber.ru",
      "tbank.ru",
      "alfabank.ru",
      "vtb.ru",
      "nalog.gov.ru",
      "mos.ru",
      "pochta.ru",
    ],
  },
  {
    label: "Маркетплейсы и операторы",
    domains: [
      "ozon.ru",
      "wildberries.ru",
      "wb.ru",
      "avito.ru",
      "rutube.ru",
      "2gis.ru",
      "mts.ru",
      "megafon.ru",
      "beeline.ru",
      "t2.ru",
    ],
  },
];

export function WhitelistTab({ onRefreshDashboard, onToast }: WhitelistTabProps) {
  const [domains, setDomains] = useState<string[]>([]);
  const [input, setInput] = useState("");
  const [search, setSearch] = useState("");

  useEffect(() => {
    void api
      .getWhitelist()
      .then(setDomains)
      .catch((e) => onToast("error", String(e)));
  }, []);

  const persist = async (next: string[], msg: string) => {
    try {
      const saved = await api.saveWhitelist(next);
      setDomains(saved);
      onToast("success", msg);
      await onRefreshDashboard();
    } catch (err) {
      onToast("error", String(err));
    }
  };

  const handleAdd = async () => {
    const tokens = input
      .split(/[\s,;]+/)
      .map((s) =>
        s
          .trim()
          .toLowerCase()
          .replace(/^https?:\/\//, "")
          .replace(/\/.*$/, "")
          .replace(/^\*\./, "")
      )
      .filter((s) => s.includes(".") && s.length >= 3);

    if (tokens.length === 0) {
      onToast("error", "Введите корректный домен, например vk.com или yandex.ru");
      return;
    }

    const merged = Array.from(new Set([...domains, ...tokens]));
    setInput("");
    await persist(merged, `Добавлено доменов: ${merged.length - domains.length || tokens.length}`);
  };

  const handleRemove = async (domain: string) => {
    const next = domains.filter((d) => d !== domain);
    await persist(next, `Домен ${domain} удалён`);
  };

  const handleApplyPreset = async (presetDomains: string[], label: string) => {
    const merged = Array.from(new Set([...domains, ...presetDomains]));
    await persist(merged, `Пресет «${label}» применён (${merged.length} доменов)`);
  };

  const handleClearAll = async () => {
    await persist([], "Белый список SNI очищен (фильтр по доменам выключен)");
  };

  const visible = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return domains;
    return domains.filter((d) => d.includes(q));
  }, [domains, search]);

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold tracking-tight text-zinc-100">
          Белые списки SNI ({domains.length})
        </h1>
        <p className="text-xs text-zinc-400 mt-0.5">
          Редактор <code className="text-zinc-300">sni_whitelist.txt</code>. Совпадение работает
          для домена и всех его поддоменов (<code className="text-zinc-300">vk.com</code> →{" "}
          <code className="text-zinc-300">api.vk.com</code>).
        </p>
      </div>

      {/* Add + presets */}
      <div className="glass-card rounded-2xl p-4 space-y-3.5">
        <div className="flex gap-2">
          <input
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleAdd();
            }}
            placeholder="Добавьте один или несколько доменов через пробел/запятую (например: vk.com, ya.ru, ozon.ru)"
            className="flex-1 px-3.5 py-2 rounded-xl bg-[#09090d] border border-white/[0.08] text-xs font-mono text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
          />
          <button
            onClick={handleAdd}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-indigo-500 hover:bg-indigo-400 text-white text-xs font-medium transition-colors"
          >
            <Plus className="w-4 h-4" />
            Добавить
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11px] text-zinc-500 mr-1">Быстрые пресеты:</span>
            {PRESET_GROUPS.map((g) => (
              <button
                key={g.label}
                onClick={() => handleApplyPreset(g.domains, g.label)}
                className="px-2.5 py-1 rounded-lg bg-white/[0.04] hover:bg-indigo-500/15 border border-white/[0.07] hover:border-indigo-500/30 text-[11.5px] text-zinc-300 transition-colors"
              >
                + {g.label}
              </button>
            ))}
          </div>

          {domains.length > 0 && (
            <button
              onClick={handleClearAll}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/20 text-[11.5px] text-rose-300 transition-colors"
            >
              <Trash2 className="w-3 h-3" />
              Очистить всё
            </button>
          )}
        </div>
      </div>

      {/* Tag cloud */}
      <div className="glass-card rounded-2xl p-4 space-y-3.5">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-xs text-zinc-400">
            <ShieldCheck className="w-4 h-4 text-emerald-400" />
            <span>
              {domains.length > 0
                ? "При активном --whitelist пропускаются только узлы с SNI/Host из этого списка"
                : "Список пуст: проверка по доменам SNI отключена"}
            </span>
          </div>

          <div className="relative w-52">
            <Search className="w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Фильтр тегов..."
              className="w-full pl-8 pr-2.5 py-1.5 rounded-lg bg-[#09090d] border border-white/[0.08] text-xs text-zinc-200 placeholder:text-zinc-500 focus:outline-none focus:border-indigo-500/60"
            />
          </div>
        </div>

        {visible.length === 0 ? (
          <div className="py-10 text-center text-xs text-zinc-500">
            {domains.length === 0
              ? "Добавьте домены выше или выберите пресет."
              : "Совпадений не найдено."}
          </div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {visible.map((domain) => (
              <span
                key={domain}
                className="group inline-flex items-center gap-1.5 pl-3 pr-2 py-1.5 rounded-xl bg-white/[0.045] hover:bg-white/[0.08] border border-white/[0.08] text-xs font-mono text-zinc-200 transition-colors"
              >
                <span>{domain}</span>
                <button
                  onClick={() => handleRemove(domain)}
                  title={`Удалить ${domain}`}
                  className="p-0.5 rounded-md text-zinc-500 hover:text-rose-300 hover:bg-rose-500/20 transition-colors"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
