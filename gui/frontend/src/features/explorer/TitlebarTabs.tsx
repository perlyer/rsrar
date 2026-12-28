import { For, Show, createMemo } from "solid-js";
import { type SessionMeta, modKey } from "../../ipc/client";
import { basename } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { CloudIcon, PlusIcon, SearchIcon, XIcon } from "../../ui/icons";
import { Badge, IconButton, Kbd } from "../../ui/primitives";

export interface TabHeaderInfo {
  id: string;
  session: SessionMeta | null;
}

export interface TitlebarTabsProps {
  tabs: TabHeaderInfo[];
  activeTabId: string;
  activeTaskCount: number;
  onSelectTab: (id: string) => void;
  onCloseTab: (id: string) => void;
  onNewTab: () => void;
  onOpenPalette: () => void;
}

export function TitlebarTabs(props: TitlebarTabsProps) {
  const activeSession = () => props.tabs.find((t) => t.id === props.activeTabId)?.session ?? null;
  const tabIds = createMemo(
    () => props.tabs.map((t) => t.id),
    [] as string[],
    { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) },
  );
  const tabMap = createMemo(() => {
    const m = new Map<string, TabHeaderInfo>();
    for (const t of props.tabs) m.set(t.id, t);
    return m;
  });

  return (
    <header class="titlebar">
      <div class="tab-strip" role="tablist" aria-label={tr("Archive tabs", "Вкладки архивов")}>
        <For each={tabIds()}>
          {(id) => {
            const tab = createMemo(() => tabMap().get(id));
            return (
              <Show when={tab()}>
                {(t) => {
                  const name = () => (t().session ? basename(t().session!.source) : tr("New Tab", "Новая вкладка"));
                  return (
                    <div class={`tab-item ${id === props.activeTabId ? "active" : ""}`}>
                      <button
                        type="button"
                        role="tab"
                        aria-selected={id === props.activeTabId}
                        class="tab-trigger"
                        onClick={() => props.onSelectTab(id)}
                      >
                        <Show when={t().session}>
                          <SystemFileIcon name={name()} size={14} />
                        </Show>
                        <span class="tab-label">{name()}</span>
                      </button>
                      <Show when={tabIds().length > 1}>
                        <button
                          type="button"
                          class="tab-close"
                          aria-label={tr("Close tab", "Закрыть вкладку")}
                          onClick={(e) => {
                            e.stopPropagation();
                            props.onCloseTab(id);
                          }}
                        >
                          <XIcon size={11} />
                        </button>
                      </Show>
                    </div>
                  );
                }}
              </Show>
            );
          }}
        </For>
        <IconButton label={tr(`New tab (${modKey("T")})`, `Новая вкладка (${modKey("T")})`)} size="sm" onClick={() => props.onNewTab()}>
          <PlusIcon size={13} />
        </IconButton>
      </div>

      <div class="titlebar-right">
        <Show when={activeSession()?.isRemote}>
          <Badge>
            <CloudIcon size={11} />
            Range {activeSession()!.trafficSavedPct.toFixed(0)}%
          </Badge>
        </Show>
        <Show when={props.activeTaskCount > 0}>
          <Badge>
            <span class="status-dot-live" aria-hidden="true" />
            <span class="tabular">{tr(`${props.activeTaskCount} active`, `${props.activeTaskCount} в работе`)}</span>
          </Badge>
        </Show>
        <button
          type="button"
          class="cmd-trigger"
          onClick={() => props.onOpenPalette()}
          title={tr(`Command Palette (${modKey("K")})`, `Палитра команд (${modKey("K")})`)}
        >
          <SearchIcon size={12} />
          <span class="cmd-trigger-lbl">{tr("Commands", "Команды")}</span>
          <Kbd>{modKey("K")}</Kbd>
        </button>
      </div>
    </header>
  );
}
