import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import {
  type AppSettingsDto,
  DEFAULT_APP_SETTINGS,
  type SystemDiagnosticsDto,
  appOpenUrl,
  isTauri,
  previewProtocolUrl,
  settingsGetDiagnostics,
  settingsSave,
} from "../../ipc/client";
import {
  CheckShieldIcon,
  ExtractIcon,
  GithubIcon,
  LayersIcon,
  RefreshIcon,
  RsrarBrandMark,
  SlidersIcon,
  TerminalIcon,
} from "../../ui/icons";
import { applyLanguageMode, tr } from "../../stores/i18n";
import { Badge, Button, Dialog } from "../../ui/primitives";
import {
  CompressionSettingsSection,
  ExtractionSettingsSection,
  GeneralSettingsSection,
} from "./settings/GeneralAndArchiveSections";
import {
  SecuritySettingsSection,
  SystemSettingsSection,
  UpdatesSettingsSection,
} from "./settings/SecuritySystemUpdatesSections";

export interface SettingsDialogProps {
  settings: AppSettingsDto;
  onUpdateSettings: (next: AppSettingsDto) => void;
  onClearRecent: () => void;
  onClose: () => void;
}

type SettingsTabId = "interface" | "extract" | "compress" | "security" | "system" | "updates";

const NAV_ITEMS: ReadonlyArray<{
  id: SettingsTabId;
  label: () => string;
  icon: () => ReturnType<typeof SlidersIcon>;
}> = [
  { id: "interface", label: () => tr("Interface", "Интерфейс"), icon: () => <SlidersIcon size={14} /> },
  { id: "extract", label: () => tr("Extraction", "Извлечение"), icon: () => <ExtractIcon size={14} /> },
  { id: "compress", label: () => tr("Compression", "Сжатие"), icon: () => <LayersIcon size={14} /> },
  { id: "security", label: () => tr("Security", "Безопасность"), icon: () => <CheckShieldIcon size={14} /> },
  { id: "system", label: () => tr("System & Cache", "Система и кэш"), icon: () => <TerminalIcon size={14} /> },
  { id: "updates", label: () => tr("Updates", "Обновления"), icon: () => <RefreshIcon size={14} /> },
];

export function SettingsDialog(props: SettingsDialogProps) {
  const [activeTab, setActiveTab] = createSignal<SettingsTabId>("interface");
  const [diag, setDiag] = createSignal<SystemDiagnosticsDto | null>(null);
  const [iconErr, setIconErr] = createSignal(false);

  const appVer = () => diag()?.version || "0.1.3";

  const refreshDiag = () => {
    if (!isTauri()) return;
    void settingsGetDiagnostics()
      .then((d) => setDiag(d))
      .catch(() => {});
  };

  onMount(refreshDiag);

  const repoSlug = () =>
    props.settings.githubUrl.replace(/^https?:\/\/github\.com\//i, "").replace(/\/+$/, "") ||
    "perlyer/rsrar";

  let saveTimer: number | undefined;
  let pendingSave: AppSettingsDto | null = null;

  const flushSave = () => {
    if (saveTimer !== undefined) {
      window.clearTimeout(saveTimer);
      saveTimer = undefined;
    }
    const payload = pendingSave;
    pendingSave = null;
    if (payload && isTauri()) {
      void settingsSave(payload).catch(() => {});
    }
  };

  onCleanup(flushSave);

  const persist = (next: AppSettingsDto, explicitLang = false) => {
    props.onUpdateSettings(next);
    if (explicitLang) applyLanguageMode(next.language, true);
    if (isTauri()) {
      pendingSave = next;
      if (saveTimer !== undefined) window.clearTimeout(saveTimer);
      saveTimer = window.setTimeout(flushSave, 150);
    }
  };

  const patch = (delta: Partial<AppSettingsDto>) => {
    persist({ ...props.settings, ...delta }, delta.language !== undefined);
  };

  const resetDefaults = () => {
    persist({ ...DEFAULT_APP_SETTINGS, githubUrl: props.settings.githubUrl }, true);
  };

  const openGithub = () => {
    if (isTauri()) void appOpenUrl(props.settings.githubUrl);
    else window.open(props.settings.githubUrl, "_blank", "noopener,noreferrer");
  };

  return (
    <Dialog
      title={tr("Settings", "Настройки")}
      width="min(820px, 95vw)"
      bodyClass="ui-dialog-body--flush"
      onClose={() => props.onClose()}
      footer={
        <div style={{ display: "flex", "align-items": "center", "justify-content": "space-between", width: "100%" }}>
          <Button variant="ghost" onClick={resetDefaults}>{tr("Reset defaults", "По умолчанию")}</Button>
          <Button variant="primary" onClick={() => props.onClose()}>{tr("Done", "Готово")}</Button>
        </div>
      }
    >
      <div class="settings-layout">
        <aside class="settings-sidebar" aria-label={tr("Settings sections", "Разделы настроек")}>
          <nav class="settings-nav">
            <For each={NAV_ITEMS}>
              {(item) => (
                <button
                  type="button"
                  class={`settings-nav-btn ${activeTab() === item.id ? "active" : ""}`}
                  aria-current={activeTab() === item.id ? "page" : undefined}
                  onClick={() => setActiveTab(item.id)}
                >
                  {item.icon()}
                  <span>{item.label()}</span>
                </button>
              )}
            </For>
          </nav>

          <div class="settings-sidebar-footer">
            <div class="settings-version-row">
              <Show when={isTauri() && !iconErr()} fallback={<RsrarBrandMark size={28} />}>
                <img
                  src={previewProtocolUrl("/icon/app")}
                  width={28}
                  height={28}
                  alt="rsrar"
                  draggable={false}
                  style={{ width: "28px", height: "28px", "object-fit": "contain", "flex-shrink": 0 }}
                  onError={() => setIconErr(true)}
                />
              </Show>
              <div style={{ "min-width": 0 }}>
                <div style={{ display: "flex", "align-items": "center", gap: "5px" }}>
                  <span style={{ "font-weight": 600, "font-size": "12px", color: "var(--text-primary)" }}>rsrar</span>
                  <Badge>v{appVer()}</Badge>
                </div>
                <div style={{ "font-size": "10.5px", color: "var(--text-muted)" }}>MIT / Apache-2.0</div>
              </div>
            </div>

            <button type="button" class="sidebar-github-btn" onClick={openGithub} title={tr("Open GitHub repository", "Открыть репозиторий на GitHub")}>
              <span style={{ display: "inline-flex", "align-items": "center", gap: "7px", "min-width": 0 }}>
                <GithubIcon size={14} />
                <span style={{ overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap" }}>{repoSlug()}</span>
              </span>
              <span style={{ color: "var(--text-muted)", "font-size": "11px" }}>↗</span>
            </button>
          </div>
        </aside>

        <div class="settings-pane">
          <Show when={activeTab() === "interface"}>
            <div class="settings-pane-content">
              <GeneralSettingsSection settings={props.settings} onPatch={patch} />
            </div>
          </Show>
          <Show when={activeTab() === "extract"}>
            <div class="settings-pane-content">
              <ExtractionSettingsSection settings={props.settings} onPatch={patch} />
            </div>
          </Show>
          <Show when={activeTab() === "compress"}>
            <div class="settings-pane-content">
              <CompressionSettingsSection settings={props.settings} onPatch={patch} />
            </div>
          </Show>
          <Show when={activeTab() === "security"}>
            <div class="settings-pane-content">
              <SecuritySettingsSection settings={props.settings} onPatch={patch} />
            </div>
          </Show>
          <Show when={activeTab() === "system"}>
            <div class="settings-pane-content">
              <SystemSettingsSection
                settings={props.settings}
                diag={diag()}
                onRefreshDiag={refreshDiag}
                onPatch={patch}
                onClearRecent={props.onClearRecent}
              />
            </div>
          </Show>
          <Show when={activeTab() === "updates"}>
            <div class="settings-pane-content">
              <UpdatesSettingsSection settings={props.settings} appVer={appVer()} onPatch={patch} />
            </div>
          </Show>
        </div>
      </div>
    </Dialog>
  );
}
