import { For, Show } from "solid-js";
import type { SessionMeta } from "../../ipc/client";
import { ENCODINGS, formatBytes } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { LockIcon, ShieldAlertIcon } from "../../ui/icons";
import { Badge } from "../../ui/primitives";

export interface StatusBarProps {
  session: SessionMeta | null;
  selectedCount: number;
  filteredCount: number;
  totalUncompressedBytes?: bigint;
  onEncodingChange: (label: string) => void;
}

export function StatusBar(props: StatusBarProps) {
  return (
    <footer class="statusbar">
      <div class="status-group">
        <Show when={props.session} fallback={<span>{tr("Ready", "Готово")}</span>}>
          {(s) => (
            <span class="tabular">
              {tr(
                `${props.filteredCount.toLocaleString()} of ${s().entryCount.toLocaleString()} items`,
                `Элементов: ${props.filteredCount.toLocaleString()} из ${s().entryCount.toLocaleString()}`,
              )}
              {props.totalUncompressedBytes && props.totalUncompressedBytes > 0n
                ? ` · ${formatBytes(props.totalUncompressedBytes)}`
                : ""}
              {props.selectedCount > 0
                ? tr(` · ${props.selectedCount} selected`, ` · выделено: ${props.selectedCount}`)
                : ""}
            </span>
          )}
        </Show>
      </div>

      <div class="status-group">
        <Show when={props.session}>
          {(s) => (
            <>
              <Badge>{s().format}</Badge>
              <Show when={s().isSolid}><Badge tone="accent">SOLID</Badge></Show>
              <Show when={s().hasTaint}>
                <Badge tone="warn"><ShieldAlertIcon size={10} />MOTW</Badge>
              </Show>
              <Show when={s().isEncrypted}>
                <Badge tone="warn"><LockIcon size={10} />AES</Badge>
              </Show>
              <select
                class="ui-select status-select"
                aria-label={tr("Filename encoding", "Кодировка")}
                value={s().activeEncoding}
                onChange={(e) => props.onEncodingChange(e.currentTarget.value)}
              >
                <For each={ENCODINGS}>{([v, l]) => <option value={v}>{l}</option>}</For>
              </select>
            </>
          )}
        </Show>
      </div>
    </footer>
  );
}
