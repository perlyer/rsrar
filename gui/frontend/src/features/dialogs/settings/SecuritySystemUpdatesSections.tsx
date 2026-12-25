import { Show, createSignal, onMount } from "solid-js";
import {
  type IoPriorityMode,
  type SystemDiagnosticsDto,
  type UpdateStatusDto,
  appCheckUpdate,
  appInstallUpdate,
  appOpenUrl,
  isTauri,
  osInstallContextMenu,
  osRegisterFileAssociations,
  settingsClearCache,
  settingsGetDiagnostics,
} from "../../../ipc/client";
import { formatBytes } from "../../../ipc/formatters";
import { tr } from "../../../stores/i18n";
import { GithubIcon, RefreshIcon } from "../../../ui/icons";
import { Badge, Button, Field, SegmentedControl } from "../../../ui/primitives";
import type { SettingsSectionProps } from "./GeneralAndArchiveSections";

export function SecuritySettingsSection(props: SettingsSectionProps) {
  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("Security", "Безопасность")}</h3>
        <p class="settings-pane-desc">
          {tr(
            "Quarantine propagation, link confinement, and decompression bomb quotas.",
            "Политики карантина, проверки ссылок и защиты от архивных бомб.",
          )}
        </p>
      </div>

      <section class="settings-section">
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.preserveMotw}
            onChange={(e) => props.onPatch({ preserveMotw: e.currentTarget.checked })}
          />
          <span>{tr("Propagate quarantine taint (Mark-of-the-Web / com.apple.quarantine)", "Наследовать метку карантина (Mark-of-the-Web / com.apple.quarantine)")}</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={!props.settings.allowUnsafeLinks}
            onChange={(e) => props.onPatch({ allowUnsafeLinks: !e.currentTarget.checked })}
          />
          <span>{tr("Strict link confinement (reject symlinks & hardlinks escaping target dir)", "Строгая изоляция ссылок (блокировать симлинки и hardlink вне целевой папки)")}</span>
        </label>
      </section>

      <section class="settings-section">
        <div class="grid-2">
          <Field label={tr("Zip-bomb expansion ceiling", "Лимит защиты от Zip-бомб")} forId="set-ratio">
            <select
              id="set-ratio"
              class="ui-select"
              value={String(props.settings.zipBombMaxRatio)}
              onChange={(e) => props.onPatch({ zipBombMaxRatio: Number(e.currentTarget.value) })}
            >
              <option value="200">{tr("200:1 (Strict)", "200:1 (Строгий)")}</option>
              <option value="1000">{tr("1000:1 (Standard)", "1000:1 (Стандартный)")}</option>
              <option value="5000">{tr("5000:1 (Permissive)", "5000:1 (Мягкий)")}</option>
            </select>
          </Field>

          <Field label={tr("Free disk space reserve", "Резерв свободного места")} forId="set-reserve">
            <select
              id="set-reserve"
              class="ui-select"
              value={String(props.settings.freeSpaceReserveMb)}
              onChange={(e) => props.onPatch({ freeSpaceReserveMb: Number(e.currentTarget.value) })}
            >
              <option value="256">{tr("256 MiB", "256 МиБ")}</option>
              <option value="512">{tr("512 MiB", "512 МиБ")}</option>
              <option value="2048">{tr("2 GiB", "2 ГиБ")}</option>
            </select>
          </Field>
        </div>
      </section>
    </>
  );
}

export function SystemSettingsSection(props: SettingsSectionProps & { onClearRecent: () => void }) {
  const [diag, setDiag] = createSignal<SystemDiagnosticsDto | null>(null);
  const [cacheMsg, setCacheMsg] = createSignal<string | null>(null);

  const loadDiag = () => {
    if (!isTauri()) return;
    void settingsGetDiagnostics().then(setDiag).catch(() => {});
  };

  onMount(loadDiag);

  const handleClearCache = async () => {
    if (!isTauri()) return;
    try {
      const removed = await settingsClearCache();
      setCacheMsg(
        removed > 0
          ? tr(`Cleared temporary sessions: ${removed}`, `Очищено временных сессий: ${removed}`)
          : tr("Temporary cache is already empty", "Временный кэш уже пуст"),
      );
      loadDiag();
    } catch (e) {
      setCacheMsg(tr(`Cleanup error: ${String(e)}`, `Ошибка очистки: ${String(e)}`));
    }
  };

  const handleClearRecent = () => {
    props.onClearRecent();
    setCacheMsg(tr("Recent archives list cleared", "Список недавних архивов очищен"));
  };

  const handleRegisterAssoc = async () => {
    if (!isTauri()) return;
    try {
      const n = await osRegisterFileAssociations();
      setCacheMsg(
        tr(
          `rsrar registered as default handler (${n} archive types)`,
          `rsrar назначен обработчиком по умолчанию (${n} форматов архивов)`,
        ),
      );
    } catch (e) {
      setCacheMsg(tr(`Failed to update associations: ${String(e)}`, `Не удалось обновить ассоциации: ${String(e)}`));
    }
  };

  const handleInstallMenus = async () => {
    if (!isTauri()) return;
    try {
      const n = await osInstallContextMenu();
      setCacheMsg(
        tr(
          `Added rsrar actions to OS context menu (${n} items)`,
          `Действия rsrar добавлены в контекстное меню ОС (${n} элементов)`,
        ),
      );
    } catch (e) {
      setCacheMsg(tr(`Failed to install context menu: ${String(e)}`, `Не удалось добавить меню: ${String(e)}`));
    }
  };

  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("System & Cache", "Система и кэш")}</h3>
        <p class="settings-pane-desc">
          {tr(
            "Disk I/O priority, remote HTTP/S3 range cache, sandbox diagnostics, and OS shell integration.",
            "Приоритет дисковых операций, удалённый кэш, диагностика движков и очистка.",
          )}
        </p>
      </div>

      <section class="settings-section">
        <div class="settings-row">
          <span class="settings-label">{tr("I/O thread priority", "Приоритет потоков I/O")}</span>
          <SegmentedControl<IoPriorityMode>
            ariaLabel={tr("I/O thread priority", "Приоритет потоков I/O")}
            value={props.settings.ioPriority}
            onChange={(ioPriority) => props.onPatch({ ioPriority })}
            options={[
              { value: "low", label: tr("Eco (Bg)", "Эко (Фон)") },
              { value: "normal", label: tr("Normal", "Обычный") },
              { value: "high", label: tr("High", "Высокий") },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">{tr("HTTP / S3 Range page cache", "Кэш страниц HTTP / S3 Range")}</span>
          <select
            class="ui-select"
            style={{ width: "196px" }}
            aria-label={tr("Remote archive cache size", "Размер кэша удалённых архивов")}
            value={String(props.settings.remoteCachePages)}
            onChange={(e) => props.onPatch({ remoteCachePages: Number(e.currentTarget.value) })}
          >
            <option value="64">{tr("16 MiB (64 pages)", "16 МиБ (64 стр.)")}</option>
            <option value="256">{tr("64 MiB (256 pages)", "64 МиБ (256 стр.)")}</option>
            <option value="512">{tr("128 MiB (512 pages)", "128 МиБ (512 стр.)")}</option>
            <option value="1024">{tr("256 MiB (1024 pages)", "256 МиБ (1024 стр.)")}</option>
          </select>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("Runtime diagnostics", "Диагностика среды")}</div>
        <div class="settings-diag-box">
          <div class="insp-kv" style={{ "grid-template-columns": "144px 1fr", gap: "6px" }}>
            <span class="insp-k">{tr("Platform", "Платформа")}</span>
            <span class="insp-v tabular">{diag()?.osArch ?? "—"}</span>
            <span class="insp-k">{tr("Worker sandbox", "Изоляция воркера")}</span>
            <span class="insp-v">{diag()?.sandboxMechanism ?? "cap-std"}</span>
            <span class="insp-k">{tr("External unrar", "Внешний unrar")}</span>
            <span class="insp-v" style={{ "word-break": "break-word" }}>
              {diag()?.externalUnrar ?? tr("Not found (Pure-Rust RO)", "Не найден (Pure-Rust RO)")}
            </span>
            <span class="insp-k">{tr("External rar", "Внешний rar")}</span>
            <span class="insp-v" style={{ "word-break": "break-word" }}>
              {diag()?.externalRar ?? tr("Not installed", "Не установлен")}
            </span>
            <span class="insp-k">{tr("Drag-Out cache", "Кэш Drag-Out")}</span>
            <span class="insp-v tabular">{diag() ? formatBytes(diag()!.dragStagingBytes) : "—"}</span>
          </div>
          <Show when={diag()?.settingsPath}>
            {(p) => (
              <div style={{ "margin-top": "8px", "padding-top": "7px", "border-top": "1px solid var(--border-subtle)", "font-size": "10.5px", color: "var(--text-muted)", "font-family": "var(--font-mono)", "word-break": "break-all" }}>
                {p()}
              </div>
            )}
          </Show>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("File associations & context menu", "Ассоциации файлов и контекстное меню")}</div>
        <p style={{ "font-size": "11.5px", color: "var(--text-muted)", "line-height": "1.45" }}>
          {tr(
            "Set rsrar as the default handler for .rar, .7z, .zip, .tar.zst, .rsrar, .iso and install one-click Quick Extract in Finder / Explorer.",
            "Назначьте rsrar приложением по умолчанию для .rar, .7z, .zip, .tar.zst, .rsrar, .iso и добавьте быструю распаковку в контекстное меню проводника / Finder.",
          )}
        </p>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button variant="primary" onClick={() => void handleRegisterAssoc()}>
            {tr("Set rsrar as default archive app", "Открывать все архивы в rsrar")}
          </Button>
          <Button onClick={() => void handleInstallMenus()}>
            {tr("Install OS context menu", "Добавить в контекстное меню")}
          </Button>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("Maintenance", "Обслуживание")}</div>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button onClick={() => void handleClearCache()}>{tr("Clear temporary cache", "Очистить временный кэш")}</Button>
          <Button onClick={handleClearRecent}>{tr("Clear recent archives", "Очистить недавние архивы")}</Button>
        </div>
        <Show when={cacheMsg()}>
          {(m) => <span style={{ "font-size": "11.5px", color: "var(--text-secondary)" }}>{m()}</span>}
        </Show>
      </section>
    </>
  );
}

export function UpdatesSettingsSection(props: SettingsSectionProps) {
  const [checking, setChecking] = createSignal(false);
  const [installing, setInstalling] = createSignal(false);
  const [appVer, setAppVer] = createSignal("0.1.0");
  const [updateInfo, setUpdateInfo] = createSignal<UpdateStatusDto | null>(null);

  onMount(() => {
    if (isTauri()) {
      void settingsGetDiagnostics()
        .then((d) => {
          if (d.version) setAppVer(d.version);
        })
        .catch(() => {});
    }
  });

  const checkUpdates = async () => {
    if (!isTauri()) return;
    setChecking(true);
    try {
      setUpdateInfo(await appCheckUpdate());
    } catch (e) {
      setUpdateInfo({
        status: "error",
        currentVersion: appVer(),
        latestVersion: appVer(),
        autoUpdateEnabled: props.settings.autoUpdate,
        channel: props.settings.updateChannel,
        checkedAtUnix: Math.floor(Date.now() / 1000),
        canInstall: false,
        downloadUrl: null,
        notes: null,
        message: tr(`Check failed: ${String(e)}`, `Ошибка проверки: ${String(e)}`),
      });
    } finally {
      setChecking(false);
    }
  };

  const installUpdate = async () => {
    if (!isTauri()) return;
    setInstalling(true);
    try {
      const ver = await appInstallUpdate();
      setUpdateInfo((prev) =>
        prev
          ? {
              ...prev,
              status: "up_to_date",
              canInstall: false,
              message: tr(
                `Update v${ver} verified (Ed25519) and installed. Restart rsrar.`,
                `Обновление v${ver} проверено по подписи и установлено. Перезапустите rsrar.`,
              ),
            }
          : prev,
      );
    } catch (e) {
      setUpdateInfo((prev) =>
        prev ? { ...prev, status: "error", message: String(e) } : prev,
      );
    } finally {
      setInstalling(false);
    }
  };

  const openUrl = (url: string) => {
    if (isTauri()) void appOpenUrl(url);
    else window.open(url, "_blank", "noopener,noreferrer");
  };

  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">{tr("Updates", "Обновления")}</h3>
        <p class="settings-pane-desc">
          {tr(
            "Release channel and Ed25519-signed automatic updates from GitHub Releases.",
            "Управление версиями, каналом сборок и подписанным автообновлением через GitHub Releases.",
          )}
        </p>
      </div>

      <section class="settings-section">
        <div class="settings-diag-box" style={{ display: "flex", "align-items": "center", "justify-content": "space-between", gap: "12px" }}>
          <div style={{ display: "flex", "flex-direction": "column", gap: "4px" }}>
            <div style={{ display: "flex", "align-items": "center", gap: "7px", "flex-wrap": "wrap" }}>
              <strong class="tabular" style={{ "font-size": "13.5px" }}>rsrar v{appVer()}</strong>
              <Badge>MIT OR Apache-2.0</Badge>
              <Badge>Pure Rust 2024</Badge>
            </div>
            <span style={{ "font-size": "11.5px", color: "var(--text-muted)" }}>
              {tr("Update channel:", "Канал обновлений:")} {props.settings.updateChannel === "beta" ? "Beta" : "Stable"} (Ed25519 · GitHub Releases)
            </span>
          </div>
          <Button disabled={checking() || installing()} onClick={() => void checkUpdates()}>
            <RefreshIcon size={13} class={checking() ? "icon-spin" : undefined} />
            <span>{checking() ? tr("Checking…", "Проверка…") : tr("Check now", "Проверить")}</span>
          </Button>
        </div>

        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.autoUpdate}
            onChange={(e) => props.onPatch({ autoUpdate: e.currentTarget.checked })}
          />
          <span>{tr("Automatically check for updates on startup", "Автоматически проверять обновления при запуске")}</span>
        </label>

        <div class="settings-row">
          <span class="settings-label">{tr("Release channel", "Канал обновлений")}</span>
          <SegmentedControl<"stable" | "beta">
            ariaLabel={tr("Release channel", "Канал обновлений")}
            value={props.settings.updateChannel}
            onChange={(updateChannel) => props.onPatch({ updateChannel })}
            options={[
              { value: "stable", label: "Stable" },
              { value: "beta", label: "Beta" },
            ]}
          />
        </div>

        <Show when={updateInfo()}>
          {(info) => (
            <div style={{ display: "flex", "flex-direction": "column", gap: "8px" }}>
              <div
                class="code-block"
                style={{
                  "font-family": "var(--font-sans)",
                  "font-size": "12px",
                  "border-color":
                    info().status === "error"
                      ? "var(--status-danger-border)"
                      : info().status === "available"
                        ? "var(--status-ok-border)"
                        : undefined,
                }}
              >
                {info().message}
              </div>
              <Show when={info().notes}>
                {(notes) => (
                  <pre class="code-block" style={{ "max-height": "120px" }}>
                    {notes()}
                  </pre>
                )}
              </Show>
              <Show when={info().status === "available"}>
                <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
                  <Show when={info().canInstall}>
                    <Button variant="primary" disabled={installing()} onClick={() => void installUpdate()}>
                      {installing()
                        ? tr("Downloading & verifying signature…", "Загрузка и проверка подписи…")
                        : tr(`Install v${info().latestVersion}`, `Установить v${info().latestVersion}`)}
                    </Button>
                  </Show>
                  <Show when={info().downloadUrl}>
                    {(u) => (
                      <Button onClick={() => openUrl(u())}>{tr("Open release page", "Открыть страницу релиза")}</Button>
                    )}
                  </Show>
                </div>
              </Show>
            </div>
          )}
        </Show>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">{tr("Repository & support", "Репозиторий и поддержка")}</div>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button onClick={() => openUrl(`${props.settings.githubUrl}/releases`)}>
            <GithubIcon size={13} />
            <span>{tr("Release notes", "Список релизов")}</span>
          </Button>
          <Button onClick={() => openUrl(`${props.settings.githubUrl}/issues`)}>
            <span>{tr("Report an issue", "Сообщить о проблеме")}</span>
          </Button>
        </div>
      </section>
    </>
  );
}
