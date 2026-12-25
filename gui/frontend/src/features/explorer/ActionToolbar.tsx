import { Show } from "solid-js";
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
    <div class="toolbar" role="toolbar" aria-label="Действия с архивом">
      <div class="toolbar-group">
        <button type="button" class="tool-tile" title="Открыть архив (⌘O)" onClick={() => props.onToolAction("open")}>
          <FolderOpenIcon size={18} />
          <span>Открыть</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title="Извлечь сюда (Smart Extract)" onClick={() => props.onExtractHere()}>
          <ExtractIcon size={18} />
          <span>Извлечь</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title="Извлечь в выбранную папку" onClick={() => props.onExtractDialog()}>
          <FolderInputIcon size={18} />
          <span>Извлечь в</span>
        </button>
        <button type="button" class="tool-tile" title="Создать архив (⌘N)" onClick={() => props.onCreate()}>
          <PlusIcon size={18} />
          <span>Создать</span>
        </button>

        <div class="toolbar-sep" aria-hidden="true" />

        <button type="button" class="tool-tile" disabled={!props.hasSession || !props.hasSelection} title="Предпросмотр (Space)" onClick={() => props.onPreview()}>
          <EyeIcon size={18} />
          <span>Просмотр</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title="Проверить целостность архива и контрольные суммы (без распаковки на диск)" onClick={() => props.onTest()}>
          <CheckShieldIcon size={18} />
          <span>Проверка</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession || !props.hasSelection} title="Правка во внешнем редакторе (F4)" onClick={() => props.onLiveEdit()}>
          <EditExternalIcon size={18} />
          <span>Правка</span>
        </button>
        <button type="button" class="tool-tile" disabled={!props.hasSession} title="Поиск внутри файлов (⌘⇧F)" onClick={() => props.onSearchContent()}>
          <SearchIcon size={18} />
          <span>Поиск</span>
        </button>

        <div class="toolbar-sep" aria-hidden="true" />

        <button type="button" class="tool-tile" title="Пакетный конвертер" onClick={() => props.onToolAction("convert")}>
          <LayersIcon size={18} />
          <span>Конвертер</span>
        </button>
        <button type="button" class="tool-tile" title="Сравнить два архива" onClick={() => props.onToolAction("diff")}>
          <GitCompareIcon size={18} />
          <span>Diff</span>
        </button>
        <button type="button" class="tool-tile" title="Открыть URL / S3 (⌘U)" onClick={() => props.onToolAction("remote")}>
          <CloudIcon size={18} />
          <span>URL / S3</span>
        </button>
        <button type="button" class="tool-tile" title="Сейф паролей" onClick={() => props.onToolAction("vault")}>
          <KeyIcon size={18} />
          <span>Пароли</span>
        </button>
      </div>

      <div class="toolbar-group">
        <button
          type="button"
          class={`tool-tile ${props.showTree ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showTree}
          title="Дерево каталогов (⌘B)"
          onClick={() => props.onToggleTree()}
        >
          <SidebarIcon size={18} />
          <span>Дерево</span>
        </button>
        <button
          type="button"
          class={`tool-tile ${props.showInspector ? "tool-tile--active" : ""}`}
          disabled={!props.hasSession}
          aria-pressed={props.showInspector}
          title="Инспектор (⌘I)"
          onClick={() => props.onToggleInspector()}
        >
          <InspectorIcon size={18} />
          <span>Инфо</span>
        </button>
        <button
          type="button"
          class={`tool-tile ${props.showQueue ? "tool-tile--active" : ""}`}
          aria-pressed={props.showQueue}
          title="Очередь задач (⌘J)"
          onClick={() => props.onToggleQueue()}
        >
          <Show when={props.activeTaskCount > 0}>
            <span class="tool-badge tabular">{props.activeTaskCount}</span>
          </Show>
          <QueueIcon size={18} />
          <span>Очередь</span>
        </button>
        <button type="button" class="tool-tile" title="Настройки (⌘,)" onClick={() => props.onToolAction("settings")}>
          <SlidersIcon size={18} />
          <span>Настройки</span>
        </button>
      </div>
    </div>
  );
}
