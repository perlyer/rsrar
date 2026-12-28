import { For, Show, createSignal } from "solid-js";
import { type ContentSearchHit, isTauri, searchInsideContents } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { Badge, Button, Dialog } from "../../ui/primitives";

export function ContentSearchDialog(props: {
  sessionId: number;
  onSelectHit?: (hit: ContentSearchHit) => void;
  onClose: () => void;
}) {
  const [pattern, setPattern] = createSignal("");
  const [hits, setHits] = createSignal<ContentSearchHit[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [searched, setSearched] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);
  let reqSeq = 0;

  const run = async () => {
    if (!isTauri() || searching() || !pattern().trim()) return;
    const seq = ++reqSeq;
    setSearching(true);
    setErrMsg(null);
    try {
      const found = await searchInsideContents(props.sessionId, pattern());
      if (seq !== reqSeq) return;
      setHits(found);
      setSearched(true);
    } catch (e) {
      if (seq === reqSeq) setErrMsg(String(e));
    } finally {
      if (seq === reqSeq) setSearching(false);
    }
  };

  return (
    <Dialog title={tr("Search Inside Files", "Поиск внутри файлов")} onClose={() => props.onClose()}>
      <Show when={errMsg()}>
        {(m) => <Badge tone="danger">{m()}</Badge>}
      </Show>
      <div class="ui-input-row">
        <input
          class="ui-input"
          autofocus
          aria-label={tr("Search pattern", "Поисковый запрос")}
          placeholder={tr("Regex or substring…", "Regex или подстрока…")}
          value={pattern()}
          onInput={(e) => setPattern(e.currentTarget.value)}
          onKeyDown={(e) => e.key === "Enter" && void run()}
        />
        <Button variant="primary" disabled={searching() || !pattern().trim()} onClick={() => void run()}>
          {searching() ? tr("Searching…", "Поиск…") : tr("Search", "Искать")}
        </Button>
      </div>
      <div style={{ "max-height": "300px", "overflow-y": "auto", display: "flex", "flex-direction": "column", gap: "6px" }}>
        <Show
          when={hits().length > 0}
          fallback={
            <div class="empty-quiet">
              {searched()
                ? tr("No matches found", "Совпадений не найдено")
                : tr("Enter a substring or regular expression to search file contents", "Введите строку или регулярное выражение для поиска по содержимому")}
            </div>
          }
        >
          <For each={hits()}>
            {(h) => (
              <button
                type="button"
                class={`search-hit ${props.onSelectHit ? "search-hit--interactive" : ""}`.trim()}
                disabled={!props.onSelectHit}
                onClick={() => {
                  if (props.onSelectHit) {
                    props.onSelectHit(h);
                    props.onClose();
                  }
                }}
              >
                <div class="search-hit-head">
                  <span style={{ overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap" }}>{h.path}</span>
                  <Badge>{tr(`ln ${h.line_number}`, `стр. ${h.line_number}`)}</Badge>
                </div>
                <div class="search-hit-snippet">{h.snippet}</div>
              </button>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}
