import { For, Show, createMemo, createSignal } from "solid-js";
import { modKey } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { CheckShieldIcon, CloudIcon, ExtractIcon, FolderOpenIcon, FolderInputIcon, GitCompareIcon, KeyIcon, LayersIcon, PlusIcon, SearchIcon, SlidersIcon } from "../../ui/icons";
import { Dialog, Kbd } from "../../ui/primitives";

function getActions() {
  return [
    { id: "open", label: tr("Open Archive…", "Открыть архив…"), shortcut: modKey("O"), icon: <FolderOpenIcon size={14} />, needsSession: false },
    { id: "extract-here", label: tr("Extract Here (Smart Extract)", "Извлечь сюда (Smart Extract)"), shortcut: "", icon: <ExtractIcon size={14} />, needsSession: true },
    { id: "extract", label: tr("Extract To…", "Извлечь в…"), shortcut: modKey("E"), icon: <FolderInputIcon size={14} />, needsSession: true },
    { id: "create", label: tr("Create Archive", "Создать архив"), shortcut: modKey("N"), icon: <PlusIcon size={14} />, needsSession: false },
    { id: "test", label: tr("Test Archive Integrity", "Проверить целостность архива"), shortcut: "", icon: <CheckShieldIcon size={14} />, needsSession: true },
    { id: "search-content", label: tr("Search Inside Files", "Поиск внутри файлов"), shortcut: modKey("F", true), icon: <SearchIcon size={14} />, needsSession: true },
    { id: "remote", label: tr("Open Remote URL / S3", "Открыть URL / S3"), shortcut: modKey("U"), icon: <CloudIcon size={14} />, needsSession: false },
    { id: "convert", label: tr("Batch Converter", "Пакетный конвертер"), shortcut: "", icon: <LayersIcon size={14} />, needsSession: false },
    { id: "diff", label: tr("Compare Archives (Diff)", "Сравнить архивы (Diff)"), shortcut: "", icon: <GitCompareIcon size={14} />, needsSession: false },
    { id: "vault", label: tr("Password Vault", "Сейф паролей"), shortcut: "", icon: <KeyIcon size={14} />, needsSession: false },
    { id: "settings", label: tr("Settings", "Настройки"), shortcut: modKey(","), icon: <SlidersIcon size={14} />, needsSession: false },
  ];
}

export function CommandPaletteDialog(props: {
  hasSession: boolean;
  onClose: () => void;
  onAction: (id: string) => void;
}) {
  const [q, setQ] = createSignal("");
  const [activeIdx, setActiveIdx] = createSignal(0);

  const actions = createMemo(() => getActions());
  const filtered = createMemo(() => {
    const list = actions();
    const query = q().trim().toLowerCase();
    return query ? list.filter((a) => a.label.toLowerCase().includes(query)) : list;
  });

  const isDisabled = (a: { needsSession: boolean }) => a.needsSession && !props.hasSession;

  const findNextEnabled = (start: number, delta: 1 | -1): number => {
    const list = filtered();
    for (let i = start + delta; i >= 0 && i < list.length; i += delta) {
      if (!isDisabled(list[i]!)) return i;
    }
    return start;
  };

  const firstEnabled = (): number => {
    const idx = filtered().findIndex((a) => !isDisabled(a));
    return idx >= 0 ? idx : 0;
  };

  const run = (id: string) => {
    const item = filtered().find((a) => a.id === id);
    if (!item || isDisabled(item)) return;
    props.onClose();
    props.onAction(id);
  };

  return (
    <Dialog title={tr("Commands", "Команды")} width="min(520px, 92vw)" onClose={() => props.onClose()}>
      <div class="cmd-search-wrap">
        <span class="cmd-search-icon" aria-hidden="true">
          <SearchIcon size={14} />
        </span>
        <input
          class="ui-input cmd-search-input"
          autofocus
          aria-label={tr("Find a command", "Найти команду")}
          placeholder={tr("Find a command…", "Найти команду…")}
          value={q()}
          onInput={(e) => {
            setQ(e.currentTarget.value);
            setActiveIdx(firstEnabled());
          }}
          onKeyDown={(e) => {
            const list = filtered();
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActiveIdx((i) => (list.length === 0 ? 0 : findNextEnabled(i, 1)));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActiveIdx((i) => (list.length === 0 ? 0 : findNextEnabled(i, -1)));
            } else if (e.key === "Enter") {
              const target = list[Math.min(activeIdx(), Math.max(0, list.length - 1))];
              if (target && !isDisabled(target)) {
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
          fallback={<div class="empty-quiet">{tr("No commands found", "Команды не найдены")}</div>}
        >
          <For each={filtered()}>
            {(a, idx) => (
              <button
                type="button"
                class={`ui-menu-item ${idx() === activeIdx() ? "active" : ""}`}
                disabled={isDisabled(a)}
                style={isDisabled(a) ? { opacity: 0.45, cursor: "not-allowed" } : undefined}
                onMouseEnter={() => {
                  if (!isDisabled(a)) setActiveIdx(idx());
                }}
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
