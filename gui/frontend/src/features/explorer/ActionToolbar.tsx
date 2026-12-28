import { Show, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { modKey } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { getUiScale } from "../../ipc/formatters";
import {
  CheckShieldIcon,
  ChevronDownIcon,
  CloudIcon,
  EditExternalIcon,
  ExtractIcon,
  EyeIcon,
  FolderInputIcon,
  FolderOpenIcon,
  GitCompareIcon,
  InspectorIcon,
  KeyIcon,
  LayersIcon,
  PlusIcon,
  QueueIcon,
  SearchIcon,
  SidebarIcon,
  SlidersIcon,
} from "../../ui/icons";
import { Kbd, clampPopover } from "../../ui/primitives";

export interface ActionToolbarProps {
  hasSession: boolean;
  hasSelection: boolean;
  showTree: boolean;
  showInspector: boolean;
  showQueue: boolean;
  activeTaskCount: number;
  onExtractHere: () => void;
  onExtractDialog: () => void;
  onCreate: () => void;
  onPreview: () => void;
  onTest: () => void;
  onLiveEdit: () => void;
  onSearchContent: () => void;
  onToolAction: (id: string) => void;
  onToggleTree: () => void;
  onToggleInspector: () => void;
  onToggleQueue: () => void;
}

/** WinRAR-inspired ergonomic toolbar with colored semantic icons and compact Tools menu. */
export function ActionToolbar(props: ActionToolbarProps) {
  const [toolsOpen, setToolsOpen] = createSignal(false);
  const [menuPos, setMenuPos] = createSignal({ top: 0, left: 0 });
  let menuRef: HTMLDivElement | undefined;
  let btnRef: HTMLButtonElement | undefined;

  const closeTools = () => setToolsOpen(false);

  onMount(() => {
    const onDown = (e: MouseEvent) => {
      if (!toolsOpen()) return;
      const t = e.target as Node;
      if (menuRef?.contains(t) || btnRef?.contains(t)) return;
      closeTools();
    };
    const onKey = (e: KeyboardEvent) => {
      if (toolsOpen() && e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        closeTools();
      }
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", closeTools);
    onCleanup(() => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", closeTools);
    });
  });

  const toggleTools = () => {
    if (toolsOpen()) {
      closeTools();
      return;
    }
    if (btnRef) {
      const s = getUiScale();
      const r = btnRef.getBoundingClientRect();
      const vw = window.innerWidth / s;
      const left = Math.min(vw - 252, Math.max(8, r.left / s));
      setMenuPos({ top: r.bottom / s + 5, left });
    }
    setToolsOpen(true);
    queueMicrotask(() => {
      if (!menuRef || !btnRef) return;
      const s = getUiScale();
      const r = btnRef.getBoundingClientRect();
      setMenuPos(clampPopover(menuRef, r.left / s, r.bottom / s + 5, r.top / s - 5));
    });
  };

  const runTool = (fn: () => void) => {
    closeTools();
    fn();
  };

  return (
    <div class="toolbar" role="toolbar" aria-label={tr("Archive actions", "Действия с архивом")}>
      <div class="toolbar-group">
        <button type="button" class="tool-tile" title={tr(`Open archive (${modKey("O")})`, `Открыть архив (${modKey("O")})`)} onClick={() => props.onToolAction("open")}>
          <span class="tool-ico tool-ico--amber"><FolderOpenIcon size={19} /></span>
          <span class="tool-lbl">{tr("Open", "Открыть")}</span>
        </button>
        <button type="button" class="tool-tile tool-tile--primary" disabled={!props.hasSession} title={tr("Extract Here (Smart Extract)", "Извлечь сюда (Smart Extract)")} onClick={() => props.onExtractHere()}>
          <span class="tool-ico tool-ico--rust"><ExtractIcon size={19} /></span>
          <span class="tool-lbl">{tr("Extract", "Извлечь")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr(`Extract to folder (${modKey("E")})`, `Извлечь в выбранную папку (${modKey("E")})`)} onClick={() => props.onExtractDialog()}>
          <span class="tool-ico tool-ico--rust"><FolderInputIcon size={19} /></span>
          <span class="tool-lbl">{tr("Extract To", "Извлечь в")}</span>
        </button>
        <button type="button" class="tool-tile" title={tr(`Create archive (${modKey("N")})`, `Создать архив (${modKey("N")})`)} onClick={() => props.onCreate()}>
          <span class="tool-ico tool-ico--amber"><PlusIcon size={19} /></span>
          <span class="tool-lbl">{tr("Create", "Создать")}</span>
        </button>

        <div class="toolbar-sep" aria-hidden="true" />

        <button type="button" class="tool-tile" disabled={!props.hasSession || !props.hasSelection} title={tr("Quick Look (Space)", "Предпросмотр (Space)")} onClick={() => props.onPreview()}>
          <span class="tool-ico tool-ico--sky"><EyeIcon size={19} /></span>
          <span class="tool-lbl">{tr("View", "Просмотр")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr("Verify archive integrity and checksums", "Проверить целостность архива и контрольные суммы")} onClick={() => props.onTest()}>
          <span class="tool-ico tool-ico--emerald"><CheckShieldIcon size={19} /></span>
          <span class="tool-lbl">{tr("Test", "Проверка")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr(`Search inside contents (${modKey("F", true)})`, `Поиск внутри файлов (${modKey("F", true)})`)} onClick={() => props.onSearchContent()}>
          <span class="tool-ico"><SearchIcon size={19} /></span>
          <span class="tool-lbl">{tr("Search", "Поиск")}</span>
        </button>

        <button
          ref={btnRef}
          type="button"
          class={`tool-tile ${toolsOpen() ? "tool-tile--active" : ""}`}
          aria-expanded={toolsOpen()}
          aria-haspopup="menu"
          title={tr("More archive tools (Edit, Convert, Diff, URL/S3, Vault)", "Дополнительные инструменты (Правка, Конвертер, Diff, URL/S3, Пароли)")}
          onClick={toggleTools}
        >
          <span class="tool-ico"><LayersIcon size={19} /></span>
          <span class="tool-lbl tool-lbl--menu">
            {tr("Tools", "Утилиты")}
            <ChevronDownIcon size={10} />
          </span>
        </button>
      </div>

      <div class="toolbar-group toolbar-group--right">
        <button
          type="button"
          class={`tool-tile tool-tile--view ${props.showTree ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showTree}
          title={tr(`Folder tree (${modKey("B")})`, `Дерево каталогов (${modKey("B")})`)}
          onClick={() => props.onToggleTree()}
        >
          <SidebarIcon size={18} />
          <span class="tool-lbl">{tr("Tree", "Дерево")}</span>
        </button>
        <button
          type="button"
          class={`tool-tile tool-tile--view ${props.showInspector ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showInspector}
          title={tr(`Inspector (${modKey("I")})`, `Инспектор (${modKey("I")})`)}
          onClick={() => props.onToggleInspector()}
        >
          <InspectorIcon size={18} />
          <span class="tool-lbl">{tr("Info", "Инфо")}</span>
        </button>
        <button
          type="button"
          class={`tool-tile tool-tile--view ${props.showQueue ? "tool-tile--active" : ""}`}
          aria-pressed={props.showQueue}
          title={tr(`Task queue (${modKey("J")})`, `Очередь задач (${modKey("J")})`)}
          onClick={() => props.onToggleQueue()}
        >
          <Show when={props.activeTaskCount > 0}>
            <span class="tool-badge tabular">{props.activeTaskCount}</span>
          </Show>
          <QueueIcon size={18} />
          <span class="tool-lbl">{tr("Queue", "Очередь")}</span>
        </button>
        <button type="button" class="tool-tile tool-tile--view" title={tr(`Settings (${modKey(",")})`, `Настройки (${modKey(",")})`)} onClick={() => props.onToolAction("settings")}>
          <SlidersIcon size={18} />
          <span class="tool-lbl">{tr("Settings", "Настройки")}</span>
        </button>
      </div>

      <Show when={toolsOpen()}>
        <Portal>
          <div
            ref={menuRef}
            class="ui-popover"
            role="menu"
            style={{ top: `${menuPos().top}px`, left: `${menuPos().left}px`, "min-width": "244px" }}
            onMouseDown={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              role="menuitem"
              class="ui-menu-item"
              disabled={!props.hasSession || !props.hasSelection}
              onClick={() => runTool(() => props.onLiveEdit())}
            >
              <span class="ui-menu-item-left">
                <EditExternalIcon size={14} />
                <span>{tr("Live Edit in Editor", "Правка во внешнем редакторе")}</span>
              </span>
              <Kbd>F4</Kbd>
            </button>
            <div class="ui-menu-sep" role="separator" />
            <button type="button" role="menuitem" class="ui-menu-item" onClick={() => runTool(() => props.onToolAction("remote"))}>
              <span class="ui-menu-item-left">
                <CloudIcon size={14} />
                <span>{tr("Open Remote URL / S3…", "Открыть URL / S3…")}</span>
              </span>
              <Kbd>{modKey("U")}</Kbd>
            </button>
            <button type="button" role="menuitem" class="ui-menu-item" onClick={() => runTool(() => props.onToolAction("convert"))}>
              <span class="ui-menu-item-left">
                <LayersIcon size={14} />
                <span>{tr("Batch Archive Converter…", "Пакетный конвертер…")}</span>
              </span>
            </button>
            <button type="button" role="menuitem" class="ui-menu-item" onClick={() => runTool(() => props.onToolAction("diff"))}>
              <span class="ui-menu-item-left">
                <GitCompareIcon size={14} />
                <span>{tr("Compare Two Archives (Diff)…", "Сравнить два архива (Diff)…")}</span>
              </span>
            </button>
            <div class="ui-menu-sep" role="separator" />
            <button type="button" role="menuitem" class="ui-menu-item" onClick={() => runTool(() => props.onToolAction("vault"))}>
              <span class="ui-menu-item-left">
                <KeyIcon size={14} />
                <span>{tr("Password Vault…", "Сейф паролей…")}</span>
              </span>
            </button>
          </div>
        </Portal>
      </Show>
    </div>
  );
}
