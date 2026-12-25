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
import { GithubIcon, RefreshIcon } from "../../../ui/icons";
import { Badge, Button, Field, SegmentedControl } from "../../../ui/primitives";
import type { SettingsSectionProps } from "./GeneralAndArchiveSections";

export function SecuritySettingsSection(props: SettingsSectionProps) {
  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">Безопасность</h3>
        <p class="settings-pane-desc">Политики карантина, проверки ссылок и защиты от архивных бомб.</p>
      </div>

      <section class="settings-section">
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.preserveMotw}
            onChange={(e) => props.onPatch({ preserveMotw: e.currentTarget.checked })}
          />
          <span>Наследовать метку карантина (Mark-of-the-Web / com.apple.quarantine)</span>
        </label>
        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={!props.settings.allowUnsafeLinks}
            onChange={(e) => props.onPatch({ allowUnsafeLinks: !e.currentTarget.checked })}
          />
          <span>Строгая изоляция ссылок (блокировать симлинки и hardlink вне целевой папки)</span>
        </label>
      </section>

      <section class="settings-section">
        <div class="grid-2">
          <Field label="Лимит защиты от Zip-бомб" forId="set-ratio">
            <select
              id="set-ratio"
              class="ui-select"
              value={String(props.settings.zipBombMaxRatio)}
              onChange={(e) => props.onPatch({ zipBombMaxRatio: Number(e.currentTarget.value) })}
            >
              <option value="200">200:1 (Строгий)</option>
              <option value="1000">1000:1 (Стандартный)</option>
              <option value="5000">5000:1 (Мягкий)</option>
            </select>
          </Field>

          <Field label="Резерв свободного места" forId="set-reserve">
            <select
              id="set-reserve"
              class="ui-select"
              value={String(props.settings.freeSpaceReserveMb)}
              onChange={(e) => props.onPatch({ freeSpaceReserveMb: Number(e.currentTarget.value) })}
            >
              <option value="256">256 МиБ</option>
              <option value="512">512 МиБ</option>
              <option value="2048">2 ГиБ</option>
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
      setCacheMsg(removed > 0 ? `Очищено временных сессий: ${removed}` : "Временный кэш уже пуст");
      loadDiag();
    } catch (e) {
      setCacheMsg(`Ошибка очистки: ${String(e)}`);
    }
  };

  const handleClearRecent = () => {
    props.onClearRecent();
    setCacheMsg("Список недавних архивов очищен");
  };

  const handleRegisterAssoc = async () => {
    if (!isTauri()) return;
    try {
      const n = await osRegisterFileAssociations();
      setCacheMsg(`rsrar назначен обработчиком по умолчанию (${n} форматов архивов)`);
    } catch (e) {
      setCacheMsg(`Не удалось обновить ассоциации: ${String(e)}`);
    }
  };

  const handleInstallMenus = async () => {
    if (!isTauri()) return;
    try {
      const n = await osInstallContextMenu();
      setCacheMsg(`Действия rsrar добавлены в контекстное меню ОС (${n} элементов)`);
    } catch (e) {
      setCacheMsg(`Не удалось добавить меню: ${String(e)}`);
    }
  };

  return (
    <>
      <div class="settings-pane-header">
        <h3 class="settings-pane-title">Система и кэш</h3>
        <p class="settings-pane-desc">Приоритет дисковых операций, удалённый кэш, диагностика движков и очистка.</p>
      </div>

      <section class="settings-section">
        <div class="settings-row">
          <span class="settings-label">Приоритет потоков I/O</span>
          <SegmentedControl<IoPriorityMode>
            ariaLabel="Приоритет потоков I/O"
            value={props.settings.ioPriority}
            onChange={(ioPriority) => props.onPatch({ ioPriority })}
            options={[
              { value: "low", label: "Эко (Фон)" },
              { value: "normal", label: "Обычный" },
              { value: "high", label: "Высокий" },
            ]}
          />
        </div>

        <div class="settings-row">
          <span class="settings-label">Кэш страниц HTTP / S3 Range</span>
          <select
            class="ui-select"
            style={{ width: "196px" }}
            aria-label="Размер кэша удалённых архивов"
            value={String(props.settings.remoteCachePages)}
            onChange={(e) => props.onPatch({ remoteCachePages: Number(e.currentTarget.value) })}
          >
            <option value="64">16 МиБ (64 стр.)</option>
            <option value="256">64 МиБ (256 стр.)</option>
            <option value="512">128 МиБ (512 стр.)</option>
            <option value="1024">256 МиБ (1024 стр.)</option>
          </select>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Диагностика среды</div>
        <div class="settings-diag-box">
          <div class="insp-kv" style={{ "grid-template-columns": "144px 1fr", gap: "6px" }}>
            <span class="insp-k">Платформа</span>
            <span class="insp-v tabular">{diag()?.osArch ?? "—"}</span>
            <span class="insp-k">Изоляция воркера</span>
            <span class="insp-v">{diag()?.sandboxMechanism ?? "cap-std"}</span>
            <span class="insp-k">Внешний unrar</span>
            <span class="insp-v" style={{ "word-break": "break-word" }}>
              {diag()?.externalUnrar ?? "Не найден (Pure-Rust RO)"}
            </span>
            <span class="insp-k">Внешний rar</span>
            <span class="insp-v" style={{ "word-break": "break-word" }}>
              {diag()?.externalRar ?? "Не установлен"}
            </span>
            <span class="insp-k">Кэш Drag-Out</span>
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
        <div class="insp-section-title">Ассоциации файлов и контекстное меню</div>
        <p style={{ "font-size": "11.5px", color: "var(--text-muted)", "line-height": "1.45" }}>
          Назначьте rsrar приложением по умолчанию для .rar, .7z, .zip, .tar.zst, .rsrar, .iso и добавьте быструю распаковку в контекстное меню проводника / Finder.
        </p>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button variant="primary" onClick={() => void handleRegisterAssoc()}>
            Открывать все архивы в rsrar
          </Button>
          <Button onClick={() => void handleInstallMenus()}>
            Добавить в контекстное меню
          </Button>
        </div>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Обслуживание</div>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button onClick={() => void handleClearCache()}>Очистить временный кэш</Button>
          <Button onClick={handleClearRecent}>Очистить недавние архивы</Button>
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
        message: `Ошибка проверки: ${String(e)}`,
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
              message: `Обновление v${ver} проверено по подписи и установлено. Перезапустите rsrar.`,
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
        <h3 class="settings-pane-title">Обновления</h3>
        <p class="settings-pane-desc">Управление версиями, каналом сборок и подписанным автообновлением через GitHub Releases.</p>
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
              Канал обновлений: {props.settings.updateChannel === "beta" ? "Beta" : "Stable"} (Ed25519 · GitHub Releases)
            </span>
          </div>
          <Button disabled={checking() || installing()} onClick={() => void checkUpdates()}>
            <RefreshIcon size={13} class={checking() ? "icon-spin" : undefined} />
            <span>{checking() ? "Проверка…" : "Проверить"}</span>
          </Button>
        </div>

        <label class="ui-checkbox">
          <input
            type="checkbox"
            checked={props.settings.autoUpdate}
            onChange={(e) => props.onPatch({ autoUpdate: e.currentTarget.checked })}
          />
          <span>Автоматически проверять обновления при запуске</span>
        </label>

        <div class="settings-row">
          <span class="settings-label">Канал обновлений</span>
          <SegmentedControl<"stable" | "beta">
            ariaLabel="Канал обновлений"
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
                      {installing() ? "Загрузка и проверка подписи…" : `Установить v${info().latestVersion}`}
                    </Button>
                  </Show>
                  <Show when={info().downloadUrl}>
                    {(u) => (
                      <Button onClick={() => openUrl(u())}>Открыть страницу релиза</Button>
                    )}
                  </Show>
                </div>
              </Show>
            </div>
          )}
        </Show>
      </section>

      <section class="settings-section">
        <div class="insp-section-title">Репозиторий и поддержка</div>
        <div style={{ display: "flex", gap: "8px", "flex-wrap": "wrap" }}>
          <Button onClick={() => openUrl(`${props.settings.githubUrl}/releases`)}>
            <GithubIcon size={13} />
            <span>Список релизов</span>
          </Button>
          <Button onClick={() => openUrl(`${props.settings.githubUrl}/issues`)}>
            <span>Сообщить о проблеме</span>
          </Button>
        </div>
      </section>
    </>
  );
}
