# INXY Sub Manager — Агрегатор и GUI-менеджер подписок (Rust + Tauri 2)

Полноценный Cargo workspace для автоматического сбора, фильтрации под обход белых списков (VLESS Reality, Xray, VMess, Trojan, Shadowsocks, Hysteria2), двухэтапной проверки (TCP/TLS + реальный трафик через `xray` / `sing-box`), учёта истории аптайма (`state.json`), GeoIP-тегирования и публикации единой подписки для клиента **INXY**.

---

## Архитектура проекта

```text
inxy-sub-manager/
├── Cargo.toml                        # Cargo workspace
├── sources.txt                       # Raw-ссылки на источники подписок
├── sni_whitelist.txt                 # Разрешённые SNI/Host домены для обхода белых списков
├── .env.example                      # Шаблон переменных окружения
├── .github/workflows/update.yml      # GitHub Actions (каждые 30 мин, ветка sub с 1 коммитом)
├── crates/
│   ├── core/                         # Общая библиотека (сбор, парсинг, фильтр, TCP/TLS, xray/sing-box, GeoIP, LLM, Telegram)
│   └── cli/                          # Консольная утилита `inxy-sub` для CI и локального запуска
└── apps/
    └── desktop/                      # Десктопный менеджер на Tauri 2 + React + TypeScript + Tailwind CSS
```

---

## Ссылка подписки для клиента INXY

После первого успешного прогона GitHub Actions подписка публикуется в отдельную ветку `sub`:

- **Основная Base64-подписка для INXY:**
  ```text
  https://raw.githubusercontent.com/<user>/<repo>/sub/sub_b64.txt
  ```
- **Plaintext-версия с мета-заголовками (`#profile-title`, `#profile-update-interval`):**
  ```text
  https://raw.githubusercontent.com/<user>/<repo>/sub/sub.txt
  ```
- **Только VLESS Reality:**
  ```text
  https://raw.githubusercontent.com/<user>/<repo>/sub/sub_reality.txt
  ```
- **Все проверенные узлы (без ограничения `--top`):**
  ```text
  https://raw.githubusercontent.com/<user>/<repo>/sub/sub_all.txt
  ```

Каждый узел автоматически подписывается в формате:
```text
[DE] 48ms | 95% up | sni:vk.com
```

---

## Настройка GitHub Actions и Secrets

1. Сделайте форк или загрузите репозиторий на GitHub.
2. Перейдите в **Settings → Secrets and variables → Actions → New repository secret** и добавьте нужные секреты:

| Секрет | Обязателен | Описание / пример значения |
| --- | --- | --- |
| `LLM_API_KEY` | Нет (если пуст, шаг ИИ безопасно пропускается) | API-ключ от OpenAI-совместимого провайдера (например, Ghostly Gateway) |
| `LLM_BASE_URL` | Нет (по умолчанию `https://ai.ghostly.su/v1`) | Базовый URL OpenAI-compatible API, например `https://ai.ghostly.su/v1` |
| `LLM_MODEL` | Нет (по умолчанию `gpt-6.1-sol`) | Идентификатор модели из `/v1/models`, например `gpt-6.1-sol` |
| `TG_BOT_TOKEN` | Нет | Токен Telegram-бота (от `@BotFather`) для алертов при `< 5` живых узлах |
| `TG_CHAT_ID` | Нет | ID чата / канала Telegram (например, `-1001234567890`) |
| `GEOIP_URL` | Нет | Своя прямая ссылка на `GeoLite2-Country.mmdb` (по умолчанию качается из зеркала P3TERX) |

3. В **Settings → Actions → General → Workflow permissions** убедитесь, что разрешены права **Read and write permissions** (в workflow также явно задано `permissions: contents: write`).
4. Перейдите во вкладку **Actions → Update INXY Whitelist Subscription → Run workflow** для первого запуска.

### Защита Git-истории ветки `sub`
Workflow публикует `sub.txt`, `sub_b64.txt`, `sub_reality.txt`, `sub_all.txt`, `state.json` и `sources.txt` через чистый `--orphan`-коммит и `git push --force origin sub` **только если содержимое файлов изменилось**. Благодаря этому ветка `sub` всегда содержит ровно **1 свежий коммит**, а репозиторий не раздувается. Перед каждым запуском `state.json` и `sources.txt` восстанавливаются из `origin/sub`, чтобы сохранять статистику аптайма и найденные ИИ источники.

---

## Загрузка базы GeoIP (`GeoLite2-Country.mmdb`)

Для определения флага/страны сервера по IP положите файл `GeoLite2-Country.mmdb` в корень проекта (или укажите путь через `--geoip` / `GEOIP_DB_PATH` / вкладку «Настройки» в GUI):

- **Официально (MaxMind):** зарегистрируйтесь на [maxmind.com](https://www.maxmind.com/en/geolite2/signup), скачайте *GeoLite2 Country* (формат `.mmdb`).
- **Готовое зеркало (Linux/macOS/PowerShell):**
  ```bash
  curl -L https://github.com/P3TERX/GeoLite.mmdb/raw/download/GeoLite2-Country.mmdb -o GeoLite2-Country.mmdb
  ```
Если файл отсутствует, программа корректно продолжает работу и помечает страну как `[XX]`.

---

## Локальный запуск CLI (`crates/cli`)

1. Установите [Rust (rustup)](https://rustup.rs/).
2. Для Этапа 2 (`--real-check`) положите бинарник `xray` (или `sing-box`) в `PATH` или в папку `./bin/` в корне репозитория:
   - [XTLS/Xray-core Releases](https://github.com/XTLS/Xray-core/releases)
   - [SagerNet/sing-box Releases](https://github.com/SagerNet/sing-box/releases)
3. Скопируйте `.env.example` в `.env` и заполните ключи.
4. Запустите сбор и двухэтапную проверку:

```bash
# Полный прогон с фильтром белых списков и реальной проверкой трафика (gstatic generate_204)
cargo run --release -p inxy-sub-cli -- --whitelist --real-check --top 100 --max-fails 3

# Только ИИ-поиск новых источников через GitHub Search API + LLM (с очисткой мёртвых ссылок)
cargo run --release -p inxy-sub-cli -- --discover-sources

# Автопоиск источников + немедленный прогон проверки
cargo run --release -p inxy-sub-cli -- --discover-and-run --whitelist --real-check --top 50
```

Основные флаги CLI:
- `--whitelist` — оставлять VLESS Reality и подходящие транспорты с доменами из `sni_whitelist.txt`.
- `--real-check` — Этап 2 через локальный `xray` / `sing-box` с HTTP-проверкой `https://www.gstatic.com/generate_204`.
- `--discover-sources` — поиск свежих репозиториев в GitHub Search API, фильтрация через LLM, валидация HTTP 200 + ключей и обновление `sources.txt`.
- `--top <N>` — ограничить подписку лучшими `N` узлами (по аптайму, затем по пингу).
- `--max-fails <N>` — сколько неудач подряд выдерживает ранее рабочий узел в карантине до удаления из `state.json`.
- `--stage1-concurrency <N>` — число параллельных потоков TCP/TLS (по умолчанию `75`).
- `--stage2-concurrency <N>` — число параллельных локальных процессов `xray`/`sing-box` (по умолчанию `12`).

---

## Сборка и запуск десктопного менеджера (`apps/desktop`)

### Требования
- **Rust** (`rustup`, 1.77+)
- **Node.js** (18+ / 20+) и `npm`
- **Tauri CLI v2**: `cargo install tauri-cli --version "^2.0"` (или использовать локальный `npm run tauri`)
- **Windows:** WebView2 (встроен в Windows 10/11) и MSVC Build Tools
- **Linux:** `libwebkit2gtk-4.1-dev`, `libappindicator3-dev`, `librsvg2-dev`, `patchelf`

### Режим разработки (горячая перезагрузка)

```bash
cd apps/desktop
npm install
npm run tauri dev
```

### Сборка релизного установщика (`cargo tauri build`)

```bash
cd apps/desktop
npm install
cargo tauri build
# или через npm:
npm run tauri build
```

Готовые пакеты появятся в `target/release/bundle/` (`.msi` / `.exe` на Windows, `.dmg` на macOS, `.AppImage` / `.deb` на Linux).

### Возможности десктопного GUI
1. **Дашборд (Overview):** статистика, кнопка «Обновить и проверить сейчас» с живым многоэтапным прогресс-баром, воронка прогона, копирование ссылки и QR-код для INXY.
2. **Серверы (Nodes):** таблица всех узлов с поиском, фильтрами (страна, протокол, SNI, только Reality, скрыть карантин), цветовой индикацией пинга и аптайма, проверкой отдельного узла, карантином и удалением.
3. **Источники и ИИ-поиск (Sources):** редактор `sources.txt`, проверка живости ссылок и поиск новых репозиториев через GitHub + LLM с одобрением в 1 клик.
4. **Белые списки (SNI Whitelist):** редактор доменов `sni_whitelist.txt` в виде интерактивных тегов + быстрые пресеты.
5. **Настройки (Settings):** ключи LLM (с автозагрузкой списка моделей из `/v1/models`), Telegram-алерты с тестовой кнопкой, флаги `--top`, `--max-fails`, `--whitelist`, `--real-check`, фоновая автопроверка, системный трей и настройки GitHub-ветки `sub`.
6. **Логи (Live Logs):** встроенная консоль с цветовой подсветкой (`INFO`, `OK`, `WARN`, `ERR`, `DROP`), фильтрацией и потоком событий в реальном времени через Tauri Events.
