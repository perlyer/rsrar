import { Show, createSignal } from "solid-js";
import { type DiffReport, archiveDiff, isTauri, pickArchiveFileDialog } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { Badge, Button, Dialog, Field } from "../../ui/primitives";

export function ArchiveDiffDialog(props: { onClose: () => void }) {
  const [a, setA] = createSignal("");
  const [b, setB] = createSignal("");
  const [diff, setDiff] = createSignal<DiffReport | null>(null);
  const [comparing, setComparing] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);

  const pick = async (setter: (v: string) => void) => {
    if (!isTauri()) return;
    try {
      const p = await pickArchiveFileDialog();
      if (p) setter(p);
    } catch (e) {
      setErrMsg(String(e));
    }
  };

  const run = async () => {
    if (!isTauri() || comparing() || !a().trim() || !b().trim()) return;
    setComparing(true);
    setErrMsg(null);
    try {
      setDiff(await archiveDiff(a().trim(), b().trim()));
    } catch (e) {
      setErrMsg(String(e));
    } finally {
      setComparing(false);
    }
  };

  return (
    <Dialog
      title={tr("Compare Archives (Diff)", "Сравнить архивы (Diff)")}
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>{tr("Close", "Закрыть")}</Button>
          <Button variant="primary" disabled={comparing() || !a().trim() || !b().trim()} onClick={() => void run()}>
            {comparing() ? tr("Comparing…", "Сравнение…") : tr("Compare", "Сравнить")}
          </Button>
        </>
      }
    >
      <Show when={errMsg()}>
        {(m) => <Badge tone="danger">{m()}</Badge>}
      </Show>
      <Field label={tr("Archive A", "Архив A")} forId="diff-a">
        <div class="ui-input-row">
          <input id="diff-a" class="ui-input" value={a()} onInput={(e) => setA(e.currentTarget.value)} />
          <Button onClick={() => void pick(setA)}>{tr("Select…", "Выбрать…")}</Button>
        </div>
      </Field>
      <Field label={tr("Archive B", "Архив B")} forId="diff-b">
        <div class="ui-input-row">
          <input id="diff-b" class="ui-input" value={b()} onInput={(e) => setB(e.currentTarget.value)} />
          <Button onClick={() => void pick(setB)}>{tr("Select…", "Выбрать…")}</Button>
        </div>
      </Field>
      <Show when={diff()}>
        {(d) => (
          <pre class="code-block" style={{ "max-height": "260px" }}>
            {[
              ...d().added.map((x) => `+ ${x}`),
              ...d().removed.map((x) => `- ${x}`),
              ...d().changed.map((x) => `~ ${x}`),
            ].join("\n") || tr("Archives are identical", "Архивы идентичны")}
          </pre>
        )}
      </Show>
    </Dialog>
  );
}
