import { For } from "solid-js";
import type { ConflictItemDto } from "../../ipc/client";
import { formatBytes } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { Badge, Button, Dialog } from "../../ui/primitives";

export function ConflictDialog(props: {
  conflicts: ConflictItemDto[];
  onResolve: (policy: "always" | "skip" | "rename") => void;
  onCancel: () => void;
}) {
  return (
    <Dialog
      title={tr(`Extraction Conflicts (${props.conflicts.length})`, `Конфликты при извлечении (${props.conflicts.length})`)}
      width="min(720px, 95vw)"
      onClose={() => props.onCancel()}
      footer={
        <>
          <Button onClick={() => props.onCancel()}>{tr("Cancel", "Отмена")}</Button>
          <Button onClick={() => props.onResolve("skip")}>{tr("Skip", "Пропустить")}</Button>
          <Button onClick={() => props.onResolve("rename")}>{tr("Auto-rename", "Переименовать")}</Button>
          <Button variant="primary" onClick={() => props.onResolve("always")}>{tr("Overwrite all", "Перезаписать все")}</Button>
        </>
      }
    >
      <div style={{ "max-height": "300px", "overflow-y": "auto" }}>
        <table class="csv-table">
          <thead>
            <tr>
              <th>{tr("File", "Файл")}</th>
              <th>{tr("In archive", "В архиве")}</th>
              <th>{tr("On disk", "На диске")}</th>
              <th>BLAKE3</th>
            </tr>
          </thead>
          <tbody>
            <For each={props.conflicts}>
              {(c) => (
                <tr>
                  <td>{c.archivePath}</td>
                  <td class="tabular">{formatBytes(c.srcSize)}</td>
                  <td class="tabular">{formatBytes(c.dstSize)}</td>
                  <td>
                    <Badge tone={c.identicalBlake3 ? "ok" : "warn"}>
                      {c.identicalBlake3 ? tr("identical", "совпадает") : tr("differs", "различается")}
                    </Badge>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Dialog>
  );
}
