import { Show, createSignal } from "solid-js";
import { isTauri, pickDirectoryDialog, pickInputPathsDialog, taskEnqueueBatchConvert } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { FolderInputIcon } from "../../ui/icons";
import { Badge, Button, Dialog, Field } from "../../ui/primitives";

export function BatchConvertDialog(props: {
  onClose: () => void;
  onStarted: (taskId: string) => void;
}) {
  const [pathsText, setPathsText] = createSignal("");
  const [targetFormat, setTargetFormat] = createSignal("tar.zst");
  const [outputDir, setOutputDir] = createSignal("~/Downloads/converted");
  const [level, setLevel] = createSignal(3);
  const [password, setPassword] = createSignal("");
  const [verifyAfter, setVerifyAfter] = createSignal(true);
  const [trashOriginals, setTrashOriginals] = createSignal(false);
  const [submitting, setSubmitting] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);

  const needsPassword = () => targetFormat() === "tar.zst.rsrar";

  const pickArchives = async () => {
    if (!isTauri()) return;
    try {
      const list = await pickInputPathsDialog(true);
      if (list.length > 0) setPathsText(list.join("\n"));
    } catch (e) {
      setErrMsg(String(e));
    }
  };

  const pickOut = async () => {
    if (!isTauri()) return;
    try {
      const dir = await pickDirectoryDialog();
      if (dir) setOutputDir(dir);
    } catch (e) {
      setErrMsg(String(e));
    }
  };

  const run = async () => {
    if (submitting()) return;
    const archives = pathsText().split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
    if (archives.length === 0) return;
    if (needsPassword() && !password()) {
      setErrMsg(tr("Password is required for .rsrar vault format", "Для формата .rsrar требуется пароль"));
      return;
    }
    setErrMsg(null);
    if (isTauri()) {
      setSubmitting(true);
      try {
        const id = await taskEnqueueBatchConvert(
          archives,
          targetFormat(),
          outputDir(),
          level(),
          verifyAfter(),
          trashOriginals(),
          needsPassword() ? password() : undefined,
        );
        props.onStarted(id);
      } catch (e) {
        setErrMsg(String(e));
        return;
      } finally {
        setSubmitting(false);
      }
    }
    props.onClose();
  };

  return (
    <Dialog
      title={tr("Batch Converter", "Пакетный конвертер")}
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>{tr("Cancel", "Отмена")}</Button>
          <Button
            variant="primary"
            disabled={submitting() || !pathsText().trim() || (needsPassword() && !password())}
            onClick={() => void run()}
          >
            {submitting() ? tr("Converting…", "Конвертация…") : tr("Convert", "Конвертировать")}
          </Button>
        </>
      }
    >
      <Show when={errMsg()}>
        {(m) => <Badge tone="danger">{m()}</Badge>}
      </Show>
      <Field label={tr("Source archives (one path per line)", "Архивы (по одному пути на строку)")} forId="bc-archives">
        <textarea id="bc-archives" class="ui-textarea" rows={4} value={pathsText()} onInput={(e) => setPathsText(e.currentTarget.value)} />
        <div>
          <Button size="sm" onClick={() => void pickArchives()}>
            <FolderInputIcon size={12} />
            <span>{tr("Choose archives…", "Выбрать архивы…")}</span>
          </Button>
        </div>
      </Field>
      <div class="grid-2">
        <Field label={tr("Target format", "Целевой формат")} forId="bc-format">
          <select id="bc-format" class="ui-select" value={targetFormat()} onChange={(e) => setTargetFormat(e.currentTarget.value)}>
            <option value="tar.zst">.tar.zst (Zstd)</option>
            <option value="7z">.7z (LZMA2)</option>
            <option value="zip">.zip (Deflate)</option>
            <option value="tar.zst.rsrar">.tar.zst.rsrar (AEAD)</option>
          </select>
        </Field>
        <Field label={tr(`Compression level: ${level()}`, `Уровень сжатия: ${level()}`)} forId="bc-level">
          <input id="bc-level" class="ui-range" type="range" min={0} max={9} value={level()} onInput={(e) => setLevel(Number(e.currentTarget.value))} />
        </Field>
      </div>
      <Show when={needsPassword()}>
        <Field label={tr("Vault password", "Пароль хранилища .rsrar")} forId="bc-pw">
          <input
            id="bc-pw"
            class="ui-input"
            type="password"
            value={password()}
            onInput={(e) => setPassword(e.currentTarget.value)}
            placeholder={tr("Required for AEAD encryption", "Обязателен для AEAD-шифрования")}
          />
        </Field>
      </Show>
      <Field label={tr("Output directory", "Папка вывода")} forId="bc-out">
        <div class="ui-input-row">
          <input id="bc-out" class="ui-input" value={outputDir()} onInput={(e) => setOutputDir(e.currentTarget.value)} />
          <Button onClick={() => void pickOut()}>{tr("Browse…", "Обзор…")}</Button>
        </div>
      </Field>
      <label class="ui-checkbox">
        <input type="checkbox" checked={verifyAfter()} onChange={(e) => setVerifyAfter(e.currentTarget.checked)} />
        <span>{tr("Verify checksums after repacking", "Проверять контрольные суммы после перепаковки")}</span>
      </label>
      <label class="ui-checkbox">
        <input type="checkbox" checked={trashOriginals()} onChange={(e) => setTrashOriginals(e.currentTarget.checked)} />
        <span>{tr("Move original archives to Trash on 0 errors", "Переместить исходники в Корзину при 0 ошибок")}</span>
      </label>
    </Dialog>
  );
}
