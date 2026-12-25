import { Show, createSignal } from "solid-js";
import { FLAG_DIR, FLAG_ENCRYPTED, FLAG_SYMLINK, type ViewportRow } from "../../ipc/binaryViewport";
import type { SessionMeta } from "../../ipc/client";
import {
  describeFileType,
  formatBytes,
  formatDateTime,
  formatPermissions,
  methodLabel,
} from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { CheckIcon, CopyIcon, ExtractIcon, EyeIcon, LockIcon, ShieldAlertIcon } from "../../ui/icons";
import { Badge, Button, IconButton } from "../../ui/primitives";
import { InspectorPreviewPane } from "./InspectorPreviewPane";

export interface InspectorPanelProps {
  session: SessionMeta;
  selectedRow: ViewportRow | null;
  currentRows: ViewportRow[];
  selectedCount: number;
  autoPreviewReadme?: boolean;
  onEncodingChange: (label: string) => void;
  onPreview: (row: ViewportRow) => void;
  onExtractSelected: () => void;
  onNavigateDir: (nodeId: number) => void;
}

export function InspectorPanel(props: InspectorPanelProps) {
  const [copied, setCopied] = createSignal(false);

  const copyCrc = (crc: number) => {
    const hex = crc.toString(16).toUpperCase().padStart(8, "0");
    void navigator.clipboard?.writeText(hex);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1200);
  };

  const ratioPct = (row: ViewportRow) => {
    if (row.uncompressedSize === 0n) return 100;
    return Math.min(100, (Number(row.compressedSize) / Number(row.uncompressedSize)) * 100);
  };

  return (
    <aside class="inspector" aria-label={tr("Inspector", "Инспектор")}>
      <div class="insp-top">
        <Show
          when={props.selectedRow}
          fallback={
            <>
              <div class="insp-head">
                <SystemFileIcon name={props.session.source.split(/[/\\]/).pop() ?? "archive.zip"} size={28} />
                <div style={{ "min-width": 0 }}>
                  <div class="insp-title">{props.session.source.split(/[/\\]/).pop()}</div>
                  <div class="insp-sub">{props.session.format}</div>
                </div>
              </div>

              <div class="insp-badges">
                <Badge>{props.session.format}</Badge>
                <Show when={props.session.isSolid}><Badge>SOLID</Badge></Show>
                <Show when={props.session.isEncrypted}>
                  <Badge tone="warn"><LockIcon size={10} />{tr("Encrypted", "Шифрование")}</Badge>
                </Show>
                <Show when={props.session.hasTaint}>
                  <Badge tone="warn"><ShieldAlertIcon size={10} />{tr("Quarantine", "Карантин")}</Badge>
                </Show>
              </div>

              <div class="insp-section">
                <div class="insp-section-title">{tr("Archive Summary", "Паспорт архива")}</div>
                <div class="insp-kv">
                  <span class="insp-k">{tr("Entries", "Объектов")}</span>
                  <span class="insp-v tabular">{props.session.entryCount.toLocaleString()}</span>
                  <span class="insp-k">{tr("Archive Size", "Размер файла")}</span>
                  <span class="insp-v tabular">{formatBytes(props.session.totalArchiveBytes)}</span>
                  <Show when={props.session.isRemote}>
                    <span class="insp-k">{tr("Transferred", "Передано")}</span>
                    <span class="insp-v tabular">{formatBytes(props.session.bytesTransferred)}</span>
                  </Show>
                </div>
              </div>

              <div class="insp-section">
                <div class="insp-section-title">{tr("Filename Encoding", "Кодировка имён")}</div>
                <select
                  class="ui-select"
                  aria-label={tr("Filename encoding", "Кодировка имён файлов")}
                  value={props.session.activeEncoding}
                  onChange={(e) => props.onEncodingChange(e.currentTarget.value)}
                >
                  <option value="utf-8">UTF-8</option>
                  <option value="cp866">CP866 (DOS)</option>
                  <option value="windows-1251">Windows-1251</option>
                  <option value="windows-1252">Windows-1252</option>
                  <option value="cp437">CP437 (DOS)</option>
                  <option value="shift-jis">Shift-JIS</option>
                  <option value="gbk">GBK</option>
                </select>
              </div>

              <Show when={props.session.comment}>
                <div class="insp-section">
                  <div class="insp-section-title">{tr("Comment", "Комментарий")}</div>
                  <pre class="code-block" style={{ "max-height": "120px" }}>{props.session.comment}</pre>
                </div>
              </Show>
            </>
          }
        >
          {(row) => {
            const isDir = () => (row().flags & FLAG_DIR) !== 0;
            const isSymlink = () => (row().flags & FLAG_SYMLINK) !== 0;
            const r = () => ratioPct(row());
            const kindText = () => describeFileType(row().name, isDir(), isSymlink(), row().childCount);
            return (
              <>
                <div class="insp-head">
                  <SystemFileIcon name={row().name} isDir={isDir()} size={28} />
                  <div style={{ "min-width": 0 }}>
                    <div class="insp-title">{row().name}</div>
                    <div class="insp-sub">
                      {props.selectedCount > 1
                        ? tr(`${props.selectedCount} items selected`, `Выделено элементов: ${props.selectedCount}`)
                        : kindText()}
                    </div>
                  </div>
                </div>

                <div class="insp-section">
                  <Show when={row().uncompressedSize > 0n}>
                    <div class="insp-section-title">{tr("Ratio", "Сжатие")} ({r().toFixed(1)}%)</div>
                    <div class="insp-gauge-track">
                      <div class="insp-gauge-fill" style={{ transform: `scaleX(${Math.max(0.03, r() / 100)})` }} />
                    </div>
                  </Show>
                  <Show when={row().uncompressedSize === 0n}>
                    <div class="insp-section-title">{tr("Details", "Сведения")}</div>
                  </Show>
                  <div class="insp-kv">
                    <span class="insp-k">{tr("Type", "Тип")}</span>
                    <span class="insp-v">{kindText()}</span>
                    <Show when={isDir()}>
                      <span class="insp-k">{tr("Contents", "Содержимое")}</span>
                      <span class="insp-v tabular">{tr(`${row().childCount} items`, `${row().childCount} объектов`)}</span>
                    </Show>
                    <span class="insp-k">{tr("Original", "Исходный")}</span>
                    <span class="insp-v tabular">{formatBytes(row().uncompressedSize)}</span>
                    <span class="insp-k">{tr("Packed", "В архиве")}</span>
                    <span class="insp-v tabular">
                      {row().compressedSize > 0n || !isDir() ? formatBytes(row().compressedSize) : "—"}
                    </span>
                    <Show when={!isDir()}>
                      <span class="insp-k">{tr("Method", "Метод")}</span>
                      <span class="insp-v">{methodLabel(row().methodCode)}</span>
                    </Show>
                    <span class="insp-k">{tr("Modified", "Изменён")}</span>
                    <span class="insp-v tabular">{formatDateTime(row().mtimeUnixSec)}</span>
                    <span class="insp-k">{tr("Created", "Создан")}</span>
                    <span class="insp-v tabular">{formatDateTime(row().ctimeUnixSec)}</span>
                    <span class="insp-k">{tr("Mode", "Права")}</span>
                    <span class="insp-v mono-tabular">{formatPermissions(row().modeShort, isDir(), isSymlink())}</span>
                    <Show when={!isDir()}>
                      <span class="insp-k">CRC32</span>
                      <span class="insp-v" style={{ display: "inline-flex", "justify-content": "flex-end", "align-items": "center", gap: "4px" }}>
                        <span class="mono-tabular">{row().crc32 ? row().crc32.toString(16).toUpperCase().padStart(8, "0") : "—"}</span>
                        <Show when={row().crc32 !== 0}>
                          <IconButton label={copied() ? tr("Copied", "Скопировано") : tr("Copy CRC32", "Копировать CRC32")} size="sm" onClick={() => copyCrc(row().crc32)}>
                            <Show when={copied()} fallback={<CopyIcon size={12} />}>
                              <span class="icon-check-pop"><CheckIcon size={12} /></span>
                            </Show>
                          </IconButton>
                        </Show>
                      </span>
                    </Show>
                  </div>
                </div>

                <Show when={(row().flags & FLAG_ENCRYPTED) !== 0}>
                  <div class="insp-badges">
                    <Badge tone="warn"><LockIcon size={10} />{tr("Encrypted", "Зашифровано")}</Badge>
                  </div>
                </Show>

                <div class="insp-section">
                  <div class="insp-actions">
                    <Show when={!isDir()}>
                      <Button onClick={() => props.onPreview(row())}>
                        <EyeIcon size={13} />
                        <span>{tr("Preview", "Просмотр")}</span>
                      </Button>
                    </Show>
                    <Button variant="primary" onClick={() => props.onExtractSelected()}>
                      <ExtractIcon size={13} />
                      <span>{tr("Extract", "Извлечь")}</span>
                    </Button>
                  </div>
                </div>
              </>
            );
          }}
        </Show>
      </div>

      <InspectorPreviewPane
        session={props.session}
        selectedRow={props.selectedRow}
        currentRows={props.currentRows}
        autoPreviewReadme={props.autoPreviewReadme}
        onOpenFullPreview={props.onPreview}
        onNavigateDir={props.onNavigateDir}
      />
    </aside>
  );
}
