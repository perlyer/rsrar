import { Show, createSignal } from "solid-js";
import { type DiffReport, archiveDiff, isTauri, pickArchiveFileDialog } from "../../ipc/client";
import { Button, Dialog, Field } from "../../ui/primitives";

export function ArchiveDiffDialog(props: { onClose: () => void }) {
  const [a, setA] = createSignal("");
  const [b, setB] = createSignal("");
  const [diff, setDiff] = createSignal<DiffReport | null>(null);

  const pick = async (setter: (v: string) => void) => {
    if (!isTauri()) return;
    const p = await pickArchiveFileDialog();
    if (p) setter(p);
  };

  const run = async () => {
    if (!isTauri() || !a() || !b()) return;
    setDiff(await archiveDiff(a(), b()));
  };

  return (
    <Dialog
      title="Сравнить архивы (Diff)"
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>Закрыть</Button>
          <Button variant="primary" disabled={!a() || !b()} onClick={() => void run()}>Сравнить</Button>
        </>
      }
    >
      <Field label="Архив A">
        <div class="ui-input-row">
          <input class="ui-input" value={a()} onInput={(e) => setA(e.currentTarget.value)} />
          <Button onClick={() => void pick(setA)}>Выбрать…</Button>
        </div>
      </Field>
      <Field label="Архив B">
        <div class="ui-input-row">
          <input class="ui-input" value={b()} onInput={(e) => setB(e.currentTarget.value)} />
          <Button onClick={() => void pick(setB)}>Выбрать…</Button>
        </div>
      </Field>
      <Show when={diff()}>
        {(d) => (
          <pre class="code-block" style={{ "max-height": "260px" }}>
            {[
              ...d().added.map((x) => `+ ${x}`),
              ...d().removed.map((x) => `- ${x}`),
              ...d().changed.map((x) => `~ ${x}`),
            ].join("\n") || "Архивы идентичны"}
          </pre>
        )}
      </Show>
    </Dialog>
  );
}
