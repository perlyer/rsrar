import { For, Show, createEffect, createSignal } from "solid-js";
import { type BreadcrumbNode, modKey } from "../../ipc/client";
import { basename } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { ArrowLeftIcon, ArrowRightIcon, ArrowUpIcon, ChevronRightIcon, SearchIcon, XIcon } from "../../ui/icons";
import { IconButton, Kbd } from "../../ui/primitives";

export interface NavigationBarProps {
  hasSession: boolean;
  source: string;
  breadcrumbs: BreadcrumbNode[];
  canGoBack: boolean;
  canGoForward: boolean;
  canGoUp: boolean;
  filterText: string;
  editingPath: boolean;
  onSetEditingPath: (v: boolean) => void;
  onBack: () => void;
  onForward: () => void;
  onUp: () => void;
  onNavigateDir: (nodeId: number) => void;
  onOpenPath: (path: string) => void;
  onFilterChange: (text: string) => void;
  filterInputRef?: (el: HTMLInputElement) => void;
  addressInputRef?: (el: HTMLInputElement) => void;
}

export function NavigationBar(props: NavigationBarProps) {
  const [draft, setDraft] = createSignal("");
  let localAddressEl: HTMLInputElement | undefined;

  createEffect(() => {
    if (props.editingPath) {
      setDraft(props.source);
      queueMicrotask(() => {
        localAddressEl?.focus();
        localAddressEl?.select();
      });
    }
  });

  const startEdit = () => {
    setDraft(props.source);
    props.onSetEditingPath(true);
  };

  return (
    <div class="navbar">
      <div style={{ display: "flex", gap: "2px", "align-items": "center" }}>
        <IconButton label={tr("Back", "Назад")} size="sm" disabled={!props.canGoBack} onClick={() => props.onBack()}>
          <ArrowLeftIcon size={13} />
        </IconButton>
        <IconButton label={tr("Forward", "Вперёд")} size="sm" disabled={!props.canGoForward} onClick={() => props.onForward()}>
          <ArrowRightIcon size={13} />
        </IconButton>
        <IconButton label={tr("Up one level (Backspace)", "На уровень вверх (Backspace)")} size="sm" disabled={!props.canGoUp} onClick={() => props.onUp()}>
          <ArrowUpIcon size={13} />
        </IconButton>
      </div>

      <div
        class="breadcrumb-box"
        onClick={() => {
          if (!props.editingPath) startEdit();
        }}
      >
        <span class="crumb-lead-icon" aria-hidden="true">
          <SystemFileIcon
            name={props.hasSession ? basename(props.source) : "folder"}
            isDir={!props.hasSession || props.canGoUp}
            size={15}
          />
        </span>
        <Show
          when={props.hasSession && !props.editingPath}
          fallback={
            <input
              ref={(el) => {
                localAddressEl = el;
                props.addressInputRef?.(el);
              }}
              class="address-input"
              aria-label={tr("Archive path or URL", "Путь к архиву или URL")}
              placeholder={tr("Archive path or https:// / s3:// (Enter)", "Путь к архиву или https:// / s3:// (Enter)")}
              value={draft()}
              onInput={(e) => setDraft(e.currentTarget.value)}
              onBlur={() => {
                if (props.hasSession) props.onSetEditingPath(false);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  const v = draft().trim();
                  if (v) props.onOpenPath(v);
                  props.onSetEditingPath(false);
                } else if (e.key === "Escape") {
                  props.onSetEditingPath(false);
                }
              }}
            />
          }
        >
          <For each={props.breadcrumbs.length > 0 ? props.breadcrumbs : [{ node_id: 0, name: "/" }]}>
            {(b, idx) => (
              <>
                <Show when={idx() > 0}>
                  <span class="crumb-sep">
                    <ChevronRightIcon size={12} />
                  </span>
                </Show>
                <button
                  type="button"
                  class={`crumb-btn ${idx() === Math.max(0, props.breadcrumbs.length - 1) ? "current" : ""}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    props.onNavigateDir(b.node_id);
                  }}
                >
                  {b.node_id === 0 ? basename(props.source) : b.name}
                </button>
              </>
            )}
          </For>
        </Show>
      </div>

      <div class="filter-wrap">
        <span class="filter-icon">
          <SearchIcon size={13} />
        </span>
        <input
          ref={props.filterInputRef}
          class="filter-input"
          aria-label={tr("Filter entries", "Фильтр файлов")}
          placeholder={tr("Filter…", "Фильтр…")}
          value={props.filterText}
          onInput={(e) => props.onFilterChange(e.currentTarget.value)}
        />
        <Show when={props.filterText.length === 0}>
          <span class="filter-kbd">
            <Kbd>{modKey("F")}</Kbd>
          </span>
        </Show>
        <Show when={props.filterText.length > 0}>
          <div class="filter-clear">
            <IconButton label={tr("Clear filter", "Очистить фильтр")} size="sm" onClick={() => props.onFilterChange("")}>
              <XIcon size={12} />
            </IconButton>
          </div>
        </Show>
      </div>
    </div>
  );
}
