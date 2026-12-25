import { For, Show, createSignal } from "solid-js";
import { CheckShieldIcon, CloudIcon, ExtractIcon, FolderOpenIcon, FolderInputIcon, GitCompareIcon, KeyIcon, LayersIcon, PlusIcon, SearchIcon, SlidersIcon } from "../../ui/icons";
import { Dialog, Kbd } from "../../ui/primitives";

const ACTIONS = [
  { id: "open", label: "Открыть архив…", shortcut: "⌘O", icon: <FolderOpenIcon size={14} /> },
  { id: "extract-here", label: "Извлечь сюда (Smart Extract)", shortcut: "", icon: <ExtractIcon size={14} /> },
  { id: "extract", label: "Извлечь в…", shortcut: "⌘E", icon: <FolderInputIcon size={14} /> },
  { id: "create", label: "Создать архив", shortcut: "⌘N", icon: <PlusIcon size={14} /> },
  { id: "test", label: "Проверить целостность архива", shortcut: "", icon: <CheckShieldIcon size={14} /> },
  { id: "search-content", label: "Поиск внутри файлов", shortcut: "⌘⇧F", icon: <SearchIcon size={14} /> },
  { id: "remote", label: "Открыть URL / S3", shortcut: "⌘U", icon: <CloudIcon size={14} /> },
  { id: "convert", label: "Пакетный конвертер", shortcut: "", icon: <LayersIcon size={14} /> },
  { id: "diff", label: "Сравнить архивы (Diff)", shortcut: "", icon: <GitCompareIcon size={14} /> },
  { id: "vault", label: "Сейф паролей", shortcut: "", icon: <KeyIcon size={14} /> },
  { id: "settings", label: "Настройки", shortcut: "⌘,", icon: <SlidersIcon size={14} /> },
];

export function CommandPaletteDialog(props: {
  onClose: () => void;
  onAction: (id: string) => void;
}) {
  const [q, setQ] = createSignal("");
  const [activeIdx, setActiveIdx] = createSignal(0);

  const filtered = () => {
    const query = q().trim().toLowerCase();
    return query ? ACTIONS.filter((a) => a.label.toLowerCase().includes(query)) : ACTIONS;
  };

  const run = (id: string) => {
    props.onAction(id);
    props.onClose();
  };

  return (
    <Dialog title="Команды" width="min(520px, 92vw)" onClose={() => props.onClose()}>
      <div class="cmd-search-wrap">
        <span class="cmd-search-icon" aria-hidden="true">
          <SearchIcon size={14} />
        </span>
        <input
          class="ui-input cmd-search-input"
          autofocus
          placeholder="Найти команду…"
          value={q()}
          onInput={(e) => {
            setQ(e.currentTarget.value);
            setActiveIdx(0);
          }}
          onKeyDown={(e) => {
            const list = filtered();
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActiveIdx((i) => (list.length === 0 ? 0 : Math.min(list.length - 1, i + 1)));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActiveIdx((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter") {
              const target = list[Math.min(activeIdx(), Math.max(0, list.length - 1))];
              if (target) {
                e.preventDefault();
                run(target.id);
              }
            }
          }}
        />
      </div>
      <div style={{ display: "flex", "flex-direction": "column", gap: "1px" }}>
        <Show
          when={filtered().length > 0}
          fallback={<div class="empty-quiet">Команды не найдены</div>}
        >
          <For each={filtered()}>
            {(a, idx) => (
              <button
                type="button"
                class={`ui-menu-item ${idx() === activeIdx() ? "active" : ""}`}
                onMouseEnter={() => setActiveIdx(idx())}
                onClick={() => run(a.id)}
              >
                <span class="ui-menu-item-left">
                  {a.icon}
                  <span>{a.label}</span>
                </span>
                <Show when={a.shortcut}>
                  <Kbd>{a.shortcut}</Kbd>
                </Show>
              </button>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}
