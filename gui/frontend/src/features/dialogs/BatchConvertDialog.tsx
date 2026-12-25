import { createSignal } from "solid-js";
import { isTauri, pickDirectoryDialog, pickInputPathsDialog, taskEnqueueBatchConvert } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { FolderInputIcon } from "../../ui/icons";
import { Button, Dialog, Field } from "../../ui/primitives";

export function BatchConvertDialog(props: {
  onClose: () => void;
  onStarted: (taskId: string) => void;
}) {
  const [pathsText, setPathsText] = createSignal("");
  const [targetFormat, setTargetFormat] = createSignal("tar.zst");
  const [outputDir, setOutputDir] = createSignal("~/Downloads/converted");
  const [level, setLevel] = createSignal(3);
  const [verifyAfter, setVerifyAfter] = createSignal(true);
  const [trashOriginals, setTrashOriginals] = createSignal(false);

  const pickArchives = async () => {
    if (!isTauri()) return;
    const list = await pickInputPathsDialog(true);
    if (list.length > 0) setPathsText(list.join("\n"));
  };

  const pickOut = async () => {
    if (!isTauri()) return;
    const dir = await pickDirectoryDialog();
    if (dir) setOutputDir(dir);
  };

  const run = async () => {
    const archives = pathsText().split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
    if (archives.length === 0) return;
    if (isTauri()) {
      const id = await taskEnqueueBatchConvert(archives, targetFormat(), outputDir(), level(), verifyAfter(), trashOriginals());
      props.onStarted(id);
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
          <Button variant="primary" disabled={!pathsText().trim()} onClick={() => void run()}>
            {tr("Convert", "Конвертировать")}
          </Button>
        </>
      }
    >
      <Field label={tr("Source archives (one path per line)", "Архивы (по одному пути на строку)")}>
        <textarea class="ui-textarea" rows={4} value={pathsText()} onInput={(e) => setPathsText(e.currentTarget.value)} />
        <div>
          <Button size="sm" onClick={() => void pickArchives()}>
            <FolderInputIcon size={12} />
            <span>{tr("Choose archives…", "Выбрать архивы…")}</span>
          </Button>
        </div>
      </Field>
      <div class="grid-2">
        <Field label={tr("Target format", "Целевой формат")}>
          <select class="ui-select" value={targetFormat()} onChange={(e) => setTargetFormat(e.currentTarget.value)}>
            <option value="tar.zst">.tar.zst (Zstd)</option>
            <option value="7z">.7z (LZMA2)</option>
            <option value="zip">.zip (Deflate)</option>
            <option value="tar.zst.rsrar">.tar.zst.rsrar (AEAD)</option>
          </select>
        </Field>
        <Field label={tr(`Compression level: ${level()}`, `Уровень сжатия: ${level()}`)}>
          <input class="ui-range" type="range" min={0} max={9} value={level()} onInput={(e) => setLevel(Number(e.currentTarget.value))} />
        </Field>
      </div>
      <Field label={tr("Output directory", "Папка вывода")}>
        <div class="ui-input-row">
          <input class="ui-input" value={outputDir()} onInput={(e) => setOutputDir(e.currentTarget.value)} />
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
