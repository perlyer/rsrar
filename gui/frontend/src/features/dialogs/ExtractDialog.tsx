import { Show, createEffect, createSignal } from "solid-js";
import { defaultExtractDirFor } from "../../ipc/formatters";
import {
  type AppSettingsDto,
  type ConflictItemDto,
  checkExtractConflicts,
  cliSerializeCommand,
  isTauri,
  pickDirectoryDialog,
  taskEnqueueExtract,
} from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { CheckIcon, CopyIcon, FolderInputIcon, TerminalIcon } from "../../ui/icons";
import { Badge, Button, Dialog, Field } from "../../ui/primitives";
import { ConflictDialog } from "./ConflictDialog";

export interface ExtractDialogProps {
  sessionId: number;
  archiveSource: string;
  selectedNodeIds: number[];
  settings: AppSettingsDto;
  onClose: () => void;
  onStarted: (taskId: string) => void;
}

export function ExtractDialog(props: ExtractDialogProps) {
  const initialDir =
    props.settings.defaultExtractDirMode === "custom" && props.settings.customExtractDir.trim()
      ? props.settings.customExtractDir.trim()
      : defaultExtractDirFor(props.archiveSource);
  const [outputDir, setOutputDir] = createSignal(initialDir);
  const [smartExtract, setSmartExtract] = createSignal<string>(props.settings.defaultSmartExtract);
  const [overwrite, setOverwrite] = createSignal<string>(props.settings.defaultOverwrite);
  const [preserveMotw, setPreserveMotw] = createSignal(props.settings.preserveMotw);
  const [trashSource, setTrashSource] = createSignal(false);
  const [conflicts, setConflicts] = createSignal<ConflictItemDto[] | null>(null);
  const [cliPreview, setCliPreview] = createSignal("");
  const [copiedCli, setCopiedCli] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);

  createEffect(() => {
    const payload = {
      archive: props.archiveSource,
      outputDir: outputDir(),
      smartExtract: smartExtract(),
      overwrite: overwrite(),
      preserveMotw: preserveMotw(),
      trashSource: trashSource(),
      innerPaths: [],
    };
    if (isTauri()) {
      void cliSerializeCommand("extract", payload, "posix").then(setCliPreview).catch(() => {});
    } else {
      setCliPreview(`rsrar extract --output-dir ${outputDir()} ${props.archiveSource}`);
    }
  });

  const copyCli = () => {
    void navigator.clipboard?.writeText(cliPreview());
    setCopiedCli(true);
    window.setTimeout(() => setCopiedCli(false), 1200);
  };

  const browseDir = async () => {
    if (!isTauri()) return;
    const picked = await pickDirectoryDialog();
    if (picked) {
      setConflicts(null);
      setOutputDir(picked);
    }
  };

  const enqueue = async (policy: string) => {
    setErrMsg(null);
    if (isTauri()) {
      try {
        const id = await taskEnqueueExtract(
          props.sessionId,
          props.selectedNodeIds,
          outputDir(),
          smartExtract(),
          policy,
          preserveMotw(),
          trashSource(),
        );
        props.onStarted(id);
      } catch (e) {
        setErrMsg(String(e));
        return;
      }
    }
    props.onClose();
  };

  const start = async () => {
    setErrMsg(null);
    if (isTauri() && overwrite() === "prompt") {
      try {
        const found = await checkExtractConflicts(
          props.sessionId,
          props.selectedNodeIds,
          outputDir(),
          smartExtract(),
        );
        if (found.length > 0) {
          setConflicts(found);
          return;
        }
      } catch (e) {
        setErrMsg(String(e));
        return;
      }
      await enqueue("always");
      return;
    }
    await enqueue(overwrite());
  };

  return (
    <Show
      when={conflicts()}
      fallback={
        <Dialog
          title={
            props.selectedNodeIds.length > 0
              ? tr(`Extract (${props.selectedNodeIds.length})`, `Извлечь (${props.selectedNodeIds.length})`)
              : tr("Extract Archive", "Извлечь архив")
          }
          onClose={() => props.onClose()}
          footer={
            <>
              <Button onClick={() => props.onClose()}>{tr("Cancel", "Отмена")}</Button>
              <Button variant="primary" onClick={() => void start()}>{tr("Extract", "Извлечь")}</Button>
            </>
          }
        >
          <Show when={errMsg()}>
            {(m) => <Badge tone="danger">{m()}</Badge>}
          </Show>
          <Field label={tr("Destination folder", "Папка назначения")} forId="extract-dir">
            <div class="ui-input-row">
              <input id="extract-dir" class="ui-input" value={outputDir()} onInput={(e) => { setConflicts(null); setOutputDir(e.currentTarget.value); }} />
              <Button onClick={() => void browseDir()}>
                <FolderInputIcon size={13} />
                <span>{tr("Browse…", "Обзор…")}</span>
              </Button>
            </div>
          </Field>

          <div class="grid-2">
            <Field label="Smart Extract" forId="extract-smart">
              <select id="extract-smart" class="ui-select" value={smartExtract()} onChange={(e) => { setConflicts(null); setSmartExtract(e.currentTarget.value); }}>
                <option value="auto">{tr("Auto (no nested folder)", "Авто (без двойной папки)")}</option>
                <option value="always">{tr("Always create subfolder", "Всегда создавать подпапку")}</option>
                <option value="never">{tr("Directly into destination", "Прямо в папку назначения")}</option>
              </select>
            </Field>
            <Field label={tr("Overwrite policy", "Перезапись")} forId="extract-ow">
              <select id="extract-ow" class="ui-select" value={overwrite()} onChange={(e) => setOverwrite(e.currentTarget.value)}>
                <option value="prompt">{tr("Ask on conflict", "Спросить при конфликте")}</option>
                <option value="always">{tr("Overwrite", "Перезаписывать")}</option>
                <option value="skip">{tr("Skip", "Пропускать")}</option>
                <option value="rename">{tr("Auto-rename", "Авто-переименование")}</option>
                <option value="newer">{tr("Only newer", "Только новее")}</option>
                <option value="fail">{tr("Fail on conflict", "Ошибка при конфликте")}</option>
              </select>
            </Field>
          </div>

          <label class="ui-checkbox">
            <input type="checkbox" checked={preserveMotw()} onChange={(e) => setPreserveMotw(e.currentTarget.checked)} />
            <span>{tr("Propagate quarantine taint (MOTW / Quarantine)", "Передавать метку карантина (MOTW / Quarantine)")}</span>
          </label>
          <label class="ui-checkbox">
            <input type="checkbox" checked={trashSource()} onChange={(e) => setTrashSource(e.currentTarget.checked)} />
            <span>{tr("Move source archive to Trash after verification", "Переместить исходный архив в Корзину после проверки")}</span>
          </label>

          <Show when={cliPreview()}>
            <div style={{ display: "flex", "align-items": "center", "justify-content": "space-between", gap: "8px", "padding-top": "4px", "border-top": "1px solid var(--border-hairline)" }}>
              <code style={{ "font-family": "var(--font-mono)", "font-size": "11px", color: "var(--text-secondary)", overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap" }}>
                <TerminalIcon size={11} /> {cliPreview()}
              </code>
              <Button size="sm" variant="ghost" onClick={copyCli}>
                <Show when={copiedCli()} fallback={<CopyIcon size={11} />}>
                  <span class="icon-check-pop"><CheckIcon size={11} /></span>
                </Show>
                <span>{copiedCli() ? tr("Copied", "Скопировано") : "CLI"}</span>
              </Button>
            </div>
          </Show>
        </Dialog>
      }
    >
      {(found) => (
        <ConflictDialog
          conflicts={found()}
          onResolve={(policy) => void enqueue(policy)}
          onCancel={() => setConflicts(null)}
        />
      )}
    </Show>
  );
}
