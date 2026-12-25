import { Show } from "solid-js";
import { tr } from "../../stores/i18n";
import {
  CheckShieldIcon,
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

/** Classic neutral WinRAR-style borderless icon-over-caption toolbar. */
export function ActionToolbar(props: ActionToolbarProps) {
  return (
    <div class="toolbar" role="toolbar" aria-label={tr("Archive actions", "Действия с архивом")}>
      <div class="toolbar-group">
        <button type="button" class="tool-tile" title={tr("Open archive (⌘O)", "Открыть архив (⌘O)")} onClick={() => props.onToolAction("open")}>
          <FolderOpenIcon size={18} />
          <span>{tr("Open", "Открыть")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr("Extract Here (Smart Extract)", "Извлечь сюда (Smart Extract)")} onClick={() => props.onExtractHere()}>
          <ExtractIcon size={18} />
          <span>{tr("Extract", "Извлечь")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr("Extract to folder (⌘E)", "Извлечь в выбранную папку")} onClick={() => props.onExtractDialog()}>
          <FolderInputIcon size={18} />
          <span>{tr("Extract To", "Извлечь в")}</span>
        </button>
        <button type="button" class="tool-tile" title={tr("Create archive (⌘N)", "Создать архив (⌘N)")} onClick={() => props.onCreate()}>
          <PlusIcon size={18} />
          <span>{tr("Create", "Создать")}</span>
        </button>

        <div class="toolbar-sep" aria-hidden="true" />

        <button type="button" class="tool-tile" disabled={!props.hasSession || !props.hasSelection} title={tr("Quick Look (Space)", "Предпросмотр (Space)")} onClick={() => props.onPreview()}>
          <EyeIcon size={18} />
          <span>{tr("View", "Просмотр")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr("Verify archive integrity and checksums", "Проверить целостность архива и контрольные суммы (без распаковки на диск)")} onClick={() => props.onTest()}>
          <CheckShieldIcon size={18} />
          <span>{tr("Test", "Проверка")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession || !props.hasSelection} title={tr("Live Edit in external editor (F4)", "Правка во внешнем редакторе (F4)")} onClick={() => props.onLiveEdit()}>
          <EditExternalIcon size={18} />
          <span>{tr("Edit", "Правка")}</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title={tr("Search inside contents (⌘⇧F)", "Поиск внутри файлов (⌘⇧F)")} onClick={() => props.onSearchContent()}>
          <SearchIcon size={18} />
          <span>{tr("Search", "Поиск")}</span>
        </button>

        <div class="toolbar-sep" aria-hidden="true" />

        <button type="button" class="tool-tile" title={tr("Batch converter", "Пакетный конвертер")} onClick={() => props.onToolAction("convert")}>
          <LayersIcon size={18} />
          <span>{tr("Convert", "Конвертер")}</span>
        </button>
        <button type="button" class="tool-tile" title={tr("Compare two archives", "Сравнить два архива")} onClick={() => props.onToolAction("diff")}>
          <GitCompareIcon size={18} />
          <span>Diff</span>
        </button>
        <button type="button" class="tool-tile" title={tr("Open URL / S3 (⌘U)", "Открыть URL / S3 (⌘U)")} onClick={() => props.onToolAction("remote")}>
          <CloudIcon size={18} />
          <span>URL / S3</span>
        </button>
        <button type="button" class="tool-tile" title={tr("Password Vault", "Сейф паролей")} onClick={() => props.onToolAction("vault")}>
          <KeyIcon size={18} />
          <span>{tr("Vault", "Пароли")}</span>
        </button>
      </div>

      <div class="toolbar-group">
        <button
          type="button"
          class={`tool-tile ${props.showTree ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showTree}
          title={tr("Folder tree (⌘B)", "Дерево каталогов (⌘B)")}
          onClick={() => props.onToggleTree()}
        >
          <SidebarIcon size={18} />
          <span>{tr("Tree", "Дерево")}</span>
        </button>
        <button
          type="button"
          class={`tool-tile ${props.showInspector ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showInspector}
          title={tr("Inspector (⌘I)", "Инспектор (⌘I)")}
          onClick={() => props.onToggleInspector()}
        >
          <InspectorIcon size={18} />
          <span>{tr("Info", "Инфо")}</span>
        </button>
        <button
          type="button"
          class={`tool-tile ${props.showQueue ? "tool-tile--active" : ""}`}
          aria-pressed={props.showQueue}
          title={tr("Task queue (⌘J)", "Очередь задач (⌘J)")}
          onClick={() => props.onToggleQueue()}
        >
          <Show when={props.activeTaskCount > 0}>
            <span class="tool-badge tabular">{props.activeTaskCount}</span>
          </Show>
          <QueueIcon size={18} />
          <span>{tr("Queue", "Очередь")}</span>
        </button>
        <button type="button" class="tool-tile" title={tr("Settings (⌘,)", "Настройки (⌘,)")} onClick={() => props.onToolAction("settings")}>
          <SlidersIcon size={18} />
          <span>{tr("Settings", "Настройки")}</span>
        </button>
      </div>
    </div>
  );
}
