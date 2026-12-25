import { For, Show, createSignal } from "solid-js";
import { type ContentSearchHit, isTauri, searchInsideContents } from "../../ipc/client";
import { Badge, Button, Dialog } from "../../ui/primitives";

export function ContentSearchDialog(props: {
  sessionId: number;
  onSelectPath?: (path: string) => void;
  onClose: () => void;
}) {
  const [pattern, setPattern] = createSignal("");
  const [hits, setHits] = createSignal<ContentSearchHit[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [searched, setSearched] = createSignal(false);

  const run = async () => {
    if (!isTauri() || !pattern().trim()) return;
    setSearching(true);
    try {
      setHits(await searchInsideContents(props.sessionId, pattern()));
      setSearched(true);
    } finally {
      setSearching(false);
    }
  };

  return (
    <Dialog title="Поиск внутри файлов" onClose={() => props.onClose()}>
      <div class="ui-input-row">
        <input
          class="ui-input"
          autofocus
          placeholder="Regex или подстрока…"
          value={pattern()}
          onInput={(e) => setPattern(e.currentTarget.value)}
          onKeyDown={(e) => e.key === "Enter" && void run()}
        />
        <Button variant="primary" disabled={searching() || !pattern().trim()} onClick={() => void run()}>
          {searching() ? "Поиск…" : "Искать"}
        </Button>
      </div>
      <div style={{ "max-height": "300px", "overflow-y": "auto", display: "flex", "flex-direction": "column", gap: "6px" }}>
        <Show
          when={hits().length > 0}
          fallback={
            <div class="empty-quiet">
              {searched() ? "Совпадений не найдено" : "Введите строку или регулярное выражение для поиска по содержимому"}
            </div>
          }
        >
          <For each={hits()}>
            {(h) => (
              <div
                class="search-hit"
                style={{ cursor: props.onSelectPath ? "pointer" : "default" }}
                onClick={() => {
                  if (props.onSelectPath) {
                    props.onSelectPath(h.path);
                    props.onClose();
                  }
                }}
              >
                <div class="search-hit-head">
                  <span style={{ overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap" }}>{h.path}</span>
                  <Badge>стр. {h.line_number}</Badge>
                </div>
                <div class="search-hit-snippet">{h.snippet}</div>
              </div>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}
