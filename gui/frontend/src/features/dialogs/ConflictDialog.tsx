import { For } from "solid-js";
import type { ConflictItemDto } from "../../ipc/client";
import { formatBytes } from "../../ipc/formatters";
import { Badge, Button, Dialog } from "../../ui/primitives";

export function ConflictDialog(props: {
  conflicts: ConflictItemDto[];
  onResolve: (policy: "always" | "skip" | "rename") => void;
  onCancel: () => void;
}) {
  return (
    <Dialog
      title={`Конфликты при извлечении (${props.conflicts.length})`}
      width="min(720px, 95vw)"
      onClose={() => props.onCancel()}
      footer={
        <>
          <Button onClick={() => props.onCancel()}>Отмена</Button>
          <Button onClick={() => props.onResolve("skip")}>Пропустить</Button>
          <Button onClick={() => props.onResolve("rename")}>Переименовать</Button>
          <Button variant="primary" onClick={() => props.onResolve("always")}>Перезаписать все</Button>
        </>
      }
    >
      <div style={{ "max-height": "300px", "overflow-y": "auto" }}>
        <table class="csv-table">
          <thead>
            <tr>
              <th>Файл</th>
              <th>В архиве</th>
              <th>На диске</th>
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
                      {c.identicalBlake3 ? "совпадает" : "различается"}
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
