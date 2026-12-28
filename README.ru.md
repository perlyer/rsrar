<div align="center">
  <img src="gui/src-tauri/icons/128x128@2x.png" width="96" height="96" alt="Логотип rsrar" />

  <h1>rsrar</h1>

  <p>
    <strong>Кроссплатформенный архиватор на чистом Rust с архитектурой Zero-Trust и шифрованием STREAM AEAD.</strong><br />
    Виртуальная таблица на 2 000 000+ записей · Изолированный RAR-воркер · HTTP/S3 Byte-Range · CLI <code>rsrar</code> / <code>rr</code>
  </p>

  <p>
    <a href="https://github.com/perlyer/rsrar/actions/workflows/ci.yml"><img src="https://github.com/perlyer/rsrar/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/perlyer/rsrar/releases"><img src="https://img.shields.io/github/v/release/perlyer/rsrar?color=D8642E&label=release" alt="Release" /></a>
    <img src="https://img.shields.io/badge/rust-2024_edition-BC442A?logo=rust" alt="Rust 2024" />
    <img src="https://img.shields.io/badge/codecs-100%25_Pure_Rust-2E8B57" alt="100% Pure Rust" />
    <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-4A5568" alt="License: MIT OR Apache-2.0" /></a>
  </p>

  <p>
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64-setup.exe"><img src="docs/assets/os-windows.svg" width="16" height="16" align="absmiddle" alt="Windows" /> <strong>Windows x64</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_aarch64.dmg"><img src="docs/assets/os-macos.svg" width="16" height="16" align="absmiddle" alt="macOS Apple Silicon" /> <strong>macOS (Apple Silicon)</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64.dmg"><img src="docs/assets/os-macos-intel.svg" width="16" height="16" align="absmiddle" alt="macOS Intel" /> <strong>macOS (Intel)</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_amd64.AppImage"><img src="docs/assets/os-linux.svg" width="16" height="16" align="absmiddle" alt="Linux" /> <strong>Linux x64</strong></a>
  </p>

  <p>
    <a href="README.md">English</a> · <strong>Русский</strong>
    &nbsp;&nbsp;|&nbsp;&nbsp;
    <a href="https://perlyer.github.io/rsrar/"><strong>Сайт</strong></a> ·
    <a href="#highlights">Обзор</a> ·
    <a href="#formats">Форматы</a> ·
    <a href="#installation">Установка</a> ·
    <a href="#cli-quickstart">CLI</a> ·
    <a href="#architecture">Архитектура</a> ·
    <a href="https://github.com/perlyer/rsrar/releases">Релизы</a>
  </p>
</div>

<p align="center">
  <img src="docs/assets/hero-explorer.png" width="100%" alt="Трёхпанельный проводник rsrar с архивом на 1.24 млн файлов и подсветкой кода Rust" />
</p>

---

## Почему `rsrar`?

Классические архиваторы декодируют недоверенные архивы прямо в основном процессе приложения через C/C++-библиотеки, пишут файлы напрямую по путям ОС и теряют отзывчивость на архивах из сотен тысяч файлов.

`rsrar` спроектирован с нуля на **100% чистом Rust** (`0` C/C++ `-sys` зависимостей для кодеков, архивов, D-Bus и TLS — строго проверяется в CI через `cargo-deny`):

| Возможность | Инженерное решение в `rsrar` |
| --- | --- |
| **Безопасная распаковка (Zero-Trust)** | Все записи на диск идут исключительно через дескрипторы `cap-std` (`CapStdExtractionSink`) во временные файлы `.rsrar-part`. Симлинки и hardlink откладываются на фазу 2 (`finalize_links()`) и не могут выйти за пределы целевой папки. |
| **Защита от Zip-бомб и карантин MOTW** | Детектор перекрывающихся экстентов (`zbsm.zip`), динамический лимит коэффициента сжатия (`1000:1` после `64 МиБ`), резерв свободного места и атомарная запись `Zone.Identifier` / `com.apple.quarantine` / `user.xdg.origin.url` **до** `chmod` и `rename`. |
| **Изолированная песочница RAR** | Архивы RAR4/RAR5/RAR7 читаются в отдельном процессе `rsrar-worker` через чистый Rust `rar-rs` (только чтение) с самоизоляцией ОС (**macOS Seatbelt**, **Linux Landlock + seccomp-bpf**; на **Windows — ограничения JobObject** 1 ГиБ / UI без изоляции ФС и сети) *до* чтения первого байта архива. |
| **VFS на 2 000 000+ файлов** | Плоская арена Structure-of-Arrays (`48 байт` на узел), параллельная сортировка `rayon`, 11 поддерживаемых кодировок (`UTF-8`, `CP866`, `Windows-1251`, `Shift-JIS`, `GBK`, `Big5`, `EUC-KR`, `Windows-1252`, `CP437`, `CP850`, `CP852`) и бинарный протокол `"RSRV"` (`24-байтный` заголовок + `52-байтный` дескриптор строки) без сериализации JSON-массивов. |
| **Зашифрованный сейф `.rsrar` AEAD** | Потоковое аутентифицированное шифрование (`ChaCha20-Poly1305` / `AES-256-GCM`), `Argon2id` (`256 МиБ`, `t=3`, `p=4`), ключевой KDF `blake3::Hasher::new_keyed` с опциональным 2FA ключ-файлом, шифрование имён и структуры, `Zeroizing` + ref-counted `mlock`/`VirtualLock` и связка ключей ОС. |
| **Удалённые архивы HTTP / S3 Range** | Просмотр, поиск, превью и извлечение отдельных файлов из многогигабайтных `.zip` по `HTTP/HTTPS` Byte-Range и `S3 SigV4` со страничным кэшем без скачивания всего архива. |
| **Нативный UI `< 75 КиБ gzip`** | Приложение Tauri v2 + SolidJS 1.9 (`~74.7 КиБ` JS+CSS в gzip; `< 15 КиБ` `quick-progress.html`), тёплая палитра obsidian и терракотовый акцент Rust, нативные системные иконки файлов и папок (`SHGetFileInfoW` / `NSWorkspace`), масштабирование интерфейса `90%–140%` (`Ctrl/⌘ + =`), адаптивные 3D-кейкапы горячих клавиш под Windows/Linux/macOS, Quick Look с подсветкой `syntect`, правка на лету (`F4`), нативный Drag-Out, локализация `Авто / English / Русский` и автообновление с проверкой Ed25519 minisign. |

---

<a id="highlights"></a>
## Обзор интерфейса

### Очередь задач `"RSRQ"` и телеметрия скорости в реальном времени

Фоновые операции передают бинарные кадры `"RSRQ"` напрямую в `<canvas>`-графики 60 fps с управлением приоритетом I/O задач, паузой и компактным мини-окном быстрой распаковки (`~11.7 КиБ gzip`, бюджет `< 15 КиБ`).

<p align="center">
  <img src="docs/assets/queue-telemetry.png" width="100%" alt="Очередь задач rsrar с графиками скорости и прогрессом" />
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <h4>Создание архивов и сейфов <code>.rsrar</code> AEAD</h4>
      <p>Пресеты в один клик, оценка потребления ОЗУ, Smart Compression (авто-<code>Store</code> для медиа), учёт <code>.gitignore</code> и генерация точной CLI-команды.</p>
      <img src="docs/assets/create-vault.png" width="100%" alt="Диалог создания архива и зашифрованного сейфа .rsrar" />
    </td>
    <td width="50%" valign="top">
      <h4>Интеграция с ОС и диагностика песочницы</h4>
      <p>Диагностика механизмов изоляции, настройка кэша HTTP/S3 Range, назначение <code>rsrar</code> архиватором по умолчанию для 25+ форматов и установка контекстного меню.</p>
      <img src="docs/assets/settings-system.png" width="100%" alt="Настройки системы, ассоциаций файлов и контекстного меню" />
    </td>
  </tr>
</table>

---

<a id="formats"></a>
## Поддерживаемые форматы

| Режим | Контейнеры и расширения | Кодеки и криптография |
| --- | --- | --- |
| **Чтение и запись** | `.tar.zst`, `.7z`, `.zip`, `.tar`, `.tar.gz` / `.tgz`, `.tar.xz` / `.txz`, `.tar.bz2` / `.tbz2`, `.tar.lz4`, `.tar.br`, `.zst`, `.gz`, `.xz`, `.bz2`, `.lz4`, `.br`, `.rsrar`, `.tar.zst.rsrar`, `.tar.gz.rsrar`, многотомные (`.001`) | Zstd, LZMA / LZMA2 (`7z` AES-256 + шифрование заголовков), Deflate (`zlib-rs`), BZip2, LZ4, Brotli, ZIP WinZip `AE-2`, `.rsrar` v1 STREAM AEAD (`ChaCha20-Poly1305` / `AES-256-GCM` + `Argon2id`) |
| **Только чтение** | `.rar` (RAR4 / RAR5 / RAR7), `.iso` / `.udf`, `.dmg`, `.wim`, `.cab`, `.msi` (CFB), `.deb`, `.rpm`, `.squashfs` / `.AppImage` | Чистый Rust `rar-rs` строго только для чтения внутри изолированного `rsrar-worker` (обнаружение внешнего `unrar`/`rar` носит диагностический характер) |

---

<a id="installation"></a>
## Установка

### Готовые сборки и установщики

<table align="center">
  <tr>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64-setup.exe">
        <img src="docs/assets/os-windows.svg" width="44" height="44" alt="Windows" /><br />
        <strong>Windows</strong>
      </a><br />
      <sub>x64 · Windows 10 / 11</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64-setup.exe"><strong>Setup (.exe)</strong></a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64_en-US.msi">.msi</a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-x86_64-pc-windows-msvc.zip">CLI x64</a> · <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-aarch64-pc-windows-msvc.zip">CLI ARM64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_aarch64.dmg">
        <img src="docs/assets/os-macos.svg" width="44" height="44" alt="macOS Apple Silicon" /><br />
        <strong>macOS (Apple Silicon)</strong>
      </a><br />
      <sub>M1 / M2 / M3 / M4</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_aarch64.dmg"><strong>.dmg (aarch64)</strong></a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-aarch64-apple-darwin.tar.gz">CLI aarch64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64.dmg">
        <img src="docs/assets/os-macos-intel.svg" width="44" height="44" alt="macOS Intel" /><br />
        <strong>macOS (Intel)</strong>
      </a><br />
      <sub>x86_64 Mac</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_x64.dmg"><strong>.dmg (x64)</strong></a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-x86_64-apple-darwin.tar.gz">CLI x86_64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_amd64.AppImage">
        <img src="docs/assets/os-linux.svg" width="44" height="44" alt="Linux" /><br />
        <strong>Linux</strong>
      </a><br />
      <sub>x64 / ARM64 CLI</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_amd64.AppImage"><strong>.AppImage</strong></a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar_0.1.2_amd64.deb">.deb</a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-0.1.2-1.x86_64.rpm">.rpm</a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-x86_64-unknown-linux-gnu.tar.gz">CLI x64</a> · <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.2/rsrar-cli-aarch64-unknown-linux-gnu.tar.gz">CLI ARM64</a></sub>
    </td>
  </tr>
</table>

Все релизы, контрольные суммы SHA-256 / BLAKE3 и подписи автообновления `.sig` доступны на [**GitHub Releases**](https://github.com/perlyer/rsrar/releases/latest).

> [!NOTE]
> **macOS Gatekeeper (open-source сборка с ad-hoc подписью):** после переноса `rsrar.app` в `/Applications`, если macOS пишет, что приложение «повреждено» или не может быть открыто, снимите атрибут карантина одной командой:
> ```bash
> xattr -cr /Applications/rsrar.app
> ```

### Пакетные менеджеры

```bash
# macOS (Homebrew Tap)
brew install --cask perlyer/tap/rsrar

# Windows (Winget / Scoop)
winget install perlyer.rsrar
scoop install rsrar

# Arch Linux (AUR)
paru -S rsrar-bin
```

*(Манифесты для Homebrew, Winget, Scoop, AUR и Flatpak находятся в каталоге [`packaging/`](packaging/).)*

### Ассоциации файлов и контекстное меню ОС

Прямо в мастере установки Windows Setup (экран с галочками для ассоциаций архивов, контекстного меню Проводника, добавления CLI `rsrar` в `PATH` и автозапуска) — либо в любой ОС через **Настройки -> Система и кэш** или CLI — `rsrar` можно назначить программой по умолчанию для `.rar`, `.7z`, `.zip`, `.tar.zst`, `.rsrar`, `.iso` и ещё 20+ расширений, а также добавить быструю распаковку в контекстное меню Finder (macOS Quick Actions), Проводника Windows, KDE Dolphin, GNOME Nautilus и Nemo:

```bash
rsrar config register-associations
rsrar config install-desktop-actions
```

---

<a id="cli-quickstart"></a>
## Быстрый старт CLI (`rsrar` / `rr`)

Пакет включает короткий алиас `rr`, поддерживает `--json` (итоговый JSON) и `--ndjson` (потоковый вывод событий NDJSON), а также `--password-stdin`, `--password-fd`, `--password-file`, `RSRAR_PASSWORD` и `--keyfile` / `RSRAR_KEYFILE` во всех командах архивации и инспекции (`extract`, `compress`, `list`, `test`, `info`, `cat`).

```bash
# Умная распаковка (защита от tarbomb и лишней вложенной папки)
rsrar extract release.tar.zst

# Быстрое сжатие в Zstd с учётом правил .gitignore
rr compress -f tar.zst -l 3 --gitignore workspace.tar.zst ./project

# Создание зашифрованного сейфа .rsrar STREAM AEAD (небезопасный флаг --password запрещён намеренно!)
printf '%s\n' "$VAULT_SECRET" \
  | rsrar compress -f tar.zst.rsrar --encrypt --encrypt-headers --password-stdin vault.tar.zst.rsrar ./secrets

# Просмотр и чтение одного файла из удалённого архива по HTTP Range / S3 SigV4
rsrar remote ls https://example.com/sdk-bundle.zip
rsrar remote cat https://example.com/sdk-bundle.zip docs/API.md

# Побайтовое сравнение двух архивов по хэшам BLAKE3
rsrar diff --deep v0.1.0.tar.zst v0.2.0.tar.zst

# Автодополнение для оболочки и проверка подписанных обновлений
rsrar completions zsh > ~/.zfunc/_rsrar
rsrar update
```

<details>
<summary><strong>Коды возврата CLI</strong></summary>

| Код | Имя | Значение |
| --- | --- | --- |
| `0` | `Ok` | Успешное завершение |
| `1` | `PartialWarn` | Завершено с некритичными предупреждениями |
| `2` | `UsageErr` | Ошибка аргументов CLI или попытка передать `--password <TEXT>` в открытом виде |
| `3` | `CorruptData` | Повреждён архив, ошибка тега AEAD или несовпадение CRC32/BLAKE3 |
| `4` | `AuthFailed` | Требуется или не подошёл пароль / 2FA ключ-файл |
| `5` | `SecurityBlock` | Операция заблокирована политикой безопасности (path traversal, симлинк, zip-бомба, квота) |
| `6` | `IoError` | Ошибка файлового или сетевого ввода-вывода |
| `7` | `Unsupported` | Неподдерживаемый формат или отсутствует внешний инструмент |
| `130` | `Cancelled` | Операция отменена пользователем (`SIGINT` / токен отмены) |

</details>

---

<a id="architecture"></a>
## Архитектура

```mermaid
flowchart LR
  CLI["CLI rsrar / rr<br/>(NDJSON + TTY)"]
  GUI["SolidJS 1.9 UI<br/>(< 75 КиБ gzip)"]
  Host["Хост Tauri v2<br/>(rsrar-gui)"]
  VFS["rsrar-vfs<br/>(48Б SoA · 2M+ строк<br/>HTTP/S3 Range · FUSE)"]
  Sched["rsrar-scheduler<br/>(TaskQueue · Smart Extract)"]
  Core["rsrar-formats & rsrar-crypto<br/>(Pure-Rust кодеки · STREAM AEAD)"]
  Sink["rsrar-security<br/>(CapStdExtractionSink · MOTW · Квоты)"]
  Worker["rsrar-worker<br/>(Seatbelt / Landlock+seccomp / Win JobObject)"]

  CLI --> Sched
  GUI <-->|"Бинарный RSRV & RSRQ + rsrar-preview"| Host
  Host --> VFS
  Host --> Sched
  Sched --> Core
  Core --> Sink
  Core <-->|"postcard RPC через stdio"| Worker
```

### Карта крейтов монорепозитория

| Путь | Крейт / Пакет | Политика `unsafe` | Назначение |
| --- | --- | --- | --- |
| [`crates/core`](crates/core) | `rsrar-core` | `#![forbid(unsafe_code)]` | Трейты, `OperationPlan`, `CancelToken`, ошибки, `ExitCode` |
| [`crates/security`](crates/security) | `rsrar-security` | `#![deny(unsafe_code)]` | `CapStdExtractionSink`, санитайзер путей, квоты, MOTW/xattr |
| [`crates/crypto`](crates/crypto) | `rsrar-crypto` | `#![deny(unsafe_code)]` | Контейнер `.rsrar` STREAM AEAD, Argon2id + 2FA, AE-2, 7z AES, Keychain |
| [`crates/worker-sandbox`](crates/worker-sandbox) | `rsrar-worker-sandbox` | `#![deny(unsafe_code)]` | Самоизоляция ОС (`Seatbelt` / `Landlock`+`seccomp` / ограничения Windows `JobObject`), RAR RPC (только чтение) |
| [`crates/formats`](crates/formats) | `rsrar-formats` | `#![forbid(unsafe_code)]` | Реестр сигнатур и драйверы чтения/записи форматов на чистом Rust |
| [`crates/vfs`](crates/vfs) | `rsrar-vfs` | `#![deny(unsafe_code)]` | Индекс SoA `48 Б`, бинарный IPC `"RSRV"` (строки `52 Б`), HTTP/S3 Range, Linux FUSE |
| [`crates/scheduler`](crates/scheduler) | `rsrar-scheduler` | `#![forbid(unsafe_code)]` | `TaskQueue`, телеметрия `"RSRQ"`, Smart Extract/Compress, общие `ops`, транзакции |
| [`crates/os-integration`](crates/os-integration) | `rsrar-os-integration` | `#![deny(unsafe_code)]` | Нативная Корзина, Drag-Out, Live Edit (`F4`), ассоциации и меню ОС |
| [`crates/cli`](crates/cli) | `rsrar-cli` | `#![forbid(unsafe_code)]` | Бинарники `rsrar` и `rr`, NDJSON, `serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`), проверка обновлений |
| [`gui/src-tauri`](gui/src-tauri) | `rsrar-gui` | `#![deny(unsafe_code)]` | Хост Tauri v2, Range-протокол `rsrar-preview://`, трей и диалоги ОС |
| [`gui/frontend`](gui/frontend) | `@rsrar/frontend` | Strict TypeScript | Интерфейс SolidJS 1.9 + Vite 6 (`explorer.html`, `quick-progress.html`) |

Архитектурные решения (ADR) задокументированы в [`docs/adr/`](docs/adr/):
- [ADR 0001 — Гибридная песочница RAR](docs/adr/0001-hybrid-rar-sandbox.md)
- [ADR 0002 — Индекс SoA 48 байт и бинарный IPC `"RSRV"`](docs/adr/0002-soa-vfs-binary-ipc.md)
- [ADR 0003 — `cap-std` и транзакционные метки карантина MOTW](docs/adr/0003-cap-std-and-motw-security.md)
- [ADR 0004 — Нативный Drag-Out для каждой ОС](docs/adr/0004-native-drag-out-per-os.md)
- [ADR 0005 — Зашифрованный формат `.rsrar` STREAM AEAD](docs/adr/0005-rsrar-aead-format.md)
- [ADR 0006 — Изоляция подписи релизов и политика пакетных менеджеров](docs/adr/0006-build-sign-isolation.md)

---

## Сборка из исходного кода

### Требования

- **Rust `1.98+`** (Edition 2024, `resolver = "3"`)
- **Node.js `22+`** и **`pnpm 10+`** (для `@rsrar/frontend`)
- **Системные пакеты Linux** *(Ubuntu/Debian)*:
  `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libfuse3-dev pkg-config`

```bash
# 1. Сборка CLI (rsrar + rr) и изолированного RAR-воркера
cargo build --release -p rsrar-cli -p rsrar-worker-sandbox

# 2. Сборка фронтенда и десктопного приложения
pnpm --dir gui/frontend install --frozen-lockfile
pnpm --dir gui/frontend run build
cargo build --release -p rsrar-gui

# 3. Полный набор проверок
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir gui/frontend run typecheck && pnpm --dir gui/frontend run test
```

Правила разработки описаны в [CONTRIBUTING.md](CONTRIBUTING.md), политика раскрытия уязвимостей — в [SECURITY.md](SECURITY.md).

---

<a id="license"></a>
## Лицензия

Проект распространяется под двойной лицензией на ваш выбор:

- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE))
- **MIT License** ([LICENSE-MIT](LICENSE-MIT))
