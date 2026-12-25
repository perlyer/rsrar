import { For, Show, createEffect, createMemo, createSignal, on } from "solid-js";
import { tr } from "../../stores/i18n";
import { CheckIcon, ChevronRightIcon, CopyIcon } from "../../ui/icons";

export interface JsonTreeViewProps {
  label?: string;
  value: unknown;
  compact?: boolean;
}

function summarizeContainer(value: unknown): string {
  if (Array.isArray(value)) {
    if (value.length === 0) return "";
    const preview = value.slice(0, 3).map((item) => {
      if (typeof item === "string") return `"${item.length > 12 ? `${item.slice(0, 11)}…` : item}"`;
      if (typeof item === "number" || typeof item === "boolean" || item === null) return String(item);
      return Array.isArray(item) ? "[…]" : "{…}";
    });
    return `${preview.join(", ")}${value.length > 3 ? ", …" : ""}`;
  }
  if (value !== null && typeof value === "object") {
    const keys = Object.keys(value as Record<string, unknown>);
    if (keys.length === 0) return "";
    const shown = keys.slice(0, 3).join(", ");
    return `${shown}${keys.length > 3 ? ", …" : ""}`;
  }
  return "";
}

function JsonPrimitive(props: { value: unknown }) {
  return (
    <>
      <Show when={typeof props.value === "string"}>
        <span class="json-val-str">"{props.value as string}"</span>
      </Show>
      <Show when={typeof props.value === "number"}>
        <span class="json-val-num tabular">{String(props.value)}</span>
      </Show>
      <Show when={typeof props.value === "boolean"}>
        <span class="json-val-bool">{String(props.value)}</span>
      </Show>
      <Show when={props.value === null}>
        <span class="json-val-null">null</span>
      </Show>
    </>
  );
}

interface JsonBranchProps {
  keyName: string | null;
  value: unknown;
  depth: number;
  isLast: boolean;
  expandAllTick: number;
  expandAllState: boolean;
}

function JsonBranch(props: JsonBranchProps) {
  const isContainer = () => props.value !== null && typeof props.value === "object";
  const isArr = () => Array.isArray(props.value);
  const entries = createMemo<Array<[string | null, unknown]>>(() => {
    if (Array.isArray(props.value)) {
      return props.value.map((v, i) => [String(i), v]);
    }
    if (props.value !== null && typeof props.value === "object") {
      return Object.entries(props.value as Record<string, unknown>);
    }
    return [];
  });

  const [open, setOpen] = createSignal(props.depth < 1);

  createEffect(
    on(
      () => props.expandAllTick,
      () => {
        setOpen(props.expandAllState ? props.depth < 5 : false);
      },
      { defer: true },
    ),
  );

  const openBracket = () => (isArr() ? "[" : "{");
  const closeBracket = () => (isArr() ? "]" : "}");
  const hint = () => summarizeContainer(props.value);

  return (
    <Show
      when={isContainer()}
      fallback={
        <div class="json-row">
          <span class="json-chev-spacer" aria-hidden="true" />
          <Show when={props.keyName !== null}>
            <span class="json-key">"{props.keyName}"</span>
            <span class="json-punct">: </span>
          </Show>
          <JsonPrimitive value={props.value} />
          <Show when={!props.isLast}>
            <span class="json-punct">,</span>
          </Show>
        </div>
      }
    >
      <div class="json-node">
        <button
          type="button"
          class="json-row json-row--toggle"
          aria-expanded={open()}
          onClick={() => setOpen((v) => !v)}
        >
          <span class={`json-chev ${open() ? "open" : ""}`}>
            <ChevronRightIcon size={11} />
          </span>
          <Show when={props.keyName !== null}>
            <span class="json-key">"{props.keyName}"</span>
            <span class="json-punct">: </span>
          </Show>
          <span class="json-punct">{openBracket()}</span>
          <Show when={!open()}>
            <Show when={hint()}>
              <span class="json-inline-hint">{hint()}</span>
            </Show>
            <span class="json-punct">{closeBracket()}</span>
            <Show when={!props.isLast}>
              <span class="json-punct">,</span>
            </Show>
            <span class="json-chip">{entries().length}</span>
          </Show>
        </button>

        <Show when={open()}>
          <div class="json-children">
            <For each={entries()}>
              {([k, v], idx) => (
                <JsonBranch
                  keyName={isArr() ? null : k}
                  value={v}
                  depth={props.depth + 1}
                  isLast={idx() === entries().length - 1}
                  expandAllTick={props.expandAllTick}
                  expandAllState={props.expandAllState}
                />
              )}
            </For>
          </div>
          <div class="json-row">
            <span class="json-chev-spacer" aria-hidden="true" />
            <span class="json-punct">
              {closeBracket()}
              {props.isLast ? "" : ","}
            </span>
          </div>
        </Show>
      </div>
    </Show>
  );
}

/** Interactive syntax-colored JSON tree viewer with inline previews and copy/expand actions. */
export function JsonTreeView(props: JsonTreeViewProps) {
  const [expandAllTick, setExpandAllTick] = createSignal(0);
  const [expandAllState, setExpandAllState] = createSignal(false);
  const [copied, setCopied] = createSignal(false);

  const isContainer = () => props.value !== null && typeof props.value === "object";
  const isArr = () => Array.isArray(props.value);
  const topEntries = createMemo<Array<[string | null, unknown]>>(() => {
    if (Array.isArray(props.value)) {
      return props.value.map((v) => [null, v]);
    }
    if (props.value !== null && typeof props.value === "object") {
      return Object.entries(props.value as Record<string, unknown>);
    }
    return [];
  });

  const summaryLabel = () => {
    if (isArr()) return `[ ] ${topEntries().length} ${tr("items", "эл.")}`;
    if (isContainer()) return `{ } ${topEntries().length} ${tr("keys", "полей")}`;
    return "JSON";
  };

  const toggleExpandAll = () => {
    const next = !expandAllState();
    setExpandAllState(next);
    setExpandAllTick((t) => t + 1);
  };

  const copyJson = () => {
    try {
      void navigator.clipboard?.writeText(JSON.stringify(props.value, null, 2));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    } catch {
      // Ignore clipboard failures.
    }
  };

  return (
    <div class={`json-viewer ${props.compact ? "json-viewer--compact" : ""}`.trim()}>
      <div class="json-toolbar">
        <span class="json-meta tabular">{summaryLabel()}</span>
        <div style={{ display: "inline-flex", "align-items": "center", gap: "4px" }}>
          <Show when={isContainer()}>
            <button type="button" class="json-tool-btn" onClick={toggleExpandAll}>
              {expandAllState() ? tr("Collapse", "Свернуть") : tr("Expand", "Развернуть")}
            </button>
          </Show>
          <button type="button" class="json-tool-btn" onClick={copyJson} title={tr("Copy JSON", "Копировать JSON")}>
            <Show when={copied()} fallback={<CopyIcon size={11} />}>
              <span class="icon-check-pop"><CheckIcon size={11} /></span>
            </Show>
            <span>{copied() ? tr("Copied", "Скопировано") : tr("Copy", "Копировать")}</span>
          </button>
        </div>
      </div>

      <div class="json-body">
        <Show
          when={isContainer()}
          fallback={
            <div class="json-row">
              <JsonPrimitive value={props.value} />
            </div>
          }
        >
          <div class="json-root-brace">
            <span class="json-punct">{isArr() ? "[" : "{"}</span>
          </div>
          <div class="json-children json-children--root">
            <For each={topEntries()}>
              {([k, v], idx) => (
                <JsonBranch
                  keyName={k}
                  value={v}
                  depth={0}
                  isLast={idx() === topEntries().length - 1}
                  expandAllTick={expandAllTick()}
                  expandAllState={expandAllState()}
                />
              )}
            </For>
          </div>
          <div class="json-root-brace">
            <span class="json-punct">{isArr() ? "]" : "}"}</span>
          </div>
        </Show>
      </div>
    </div>
  );
}
