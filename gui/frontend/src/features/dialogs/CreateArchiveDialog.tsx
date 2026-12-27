import { For, Show, createEffect, createSignal } from "solid-js";
import {
  type AppSettingsDto,
  cliSerializeCommand,
  isTauri,
  pickInputPathsDialog,
  taskEnqueueCompress,
} from "../../ipc/client";
import { basename } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { CheckIcon, CopyIcon, FolderInputIcon, TerminalIcon } from "../../ui/icons";
import { Badge, Button, Dialog, Field, SegmentedControl } from "../../ui/primitives";

export interface CreateArchiveDialogProps {
  settings: AppSettingsDto;
  initialInputs?: string[];
  onClose: () => void;
  onStarted: (taskId: string) => void;
}

const PRESETS = [
  { id: "fast", titleEn: "Fast", titleRu: "Быстрый", meta: "TAR.ZST · L3", format: "tar.zst", level: 3 },
  { id: "max", titleEn: "Ultra", titleRu: "Максимум", meta: "7z LZMA2 · L9", format: "7z", level: 9 },
  { id: "zip", titleEn: "Compatible", titleRu: "Совместимый", meta: "ZIP · L6", format: "zip", level: 6 },
  { id: "store", titleEn: "Store", titleRu: "Без сжатия", meta: "Store · L0", format: "zip", level: 0 },
] as const;

function randomPassword(len = 20): string {
  const alphabet = "abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789!@#$%&*-_";
  const buf = new Uint8Array(len);
  crypto.getRandomValues(buf);
  return Array.from(buf, (b) => alphabet[b % alphabet.length]).join("");
}

function estimateEntropyPct(pw: string): number {
  if (!pw) return 0;
  let pool = 0;
  if (/[a-z]/.test(pw)) pool += 26;
  if (/[A-Z]/.test(pw)) pool += 26;
  if (/[0-9]/.test(pw)) pool += 10;
  if (/[^a-zA-Z0-9]/.test(pw)) pool += 30;
  const bits = pw.length * Math.log2(Math.max(2, pool));
  return Math.min(100, Math.round((bits / 110) * 100));
}

function replaceArchiveExt(path: string, fmt: string): string {
  const re = /(\.tar\.zst\.rsrar|\.tar\.zst|\.tar\.xz|\.tar\.gz|\.7z|\.zip)$/i;
  return re.test(path) ? path.replace(re, `.${fmt}`) : `${path}.${fmt}`;
}

export function CreateArchiveDialog(props: CreateArchiveDialogProps) {
  const seed = props.initialInputs ?? [];
  const defaultOut = () => {
    if (seed.length > 0) {
      const first = seed[0];
      const base = basename(first) || "archive";
      const sep = Math.max(first.lastIndexOf("/"), first.lastIndexOf("\\"));
      const dir = sep > 0 ? first.slice(0, sep) : "~/Downloads";
      return `${dir}/${base}.${props.settings.defaultCreateFormat}`;
    }
    return `~/Downloads/archive.${props.settings.defaultCreateFormat}`;
  };
  const [tab, setTab] = createSignal<"basic" | "security" | "cli">("basic");
  const [inputs, setInputs] = createSignal(seed.join(", "));
  const [output, setOutput] = createSignal(defaultOut());
  const [format, setFormat] = createSignal<string>(props.settings.defaultCreateFormat);
  const [level, setLevel] = createSignal(props.settings.defaultCreateLevel);
  const [smartCompress, setSmartCompress] = createSignal(props.settings.defaultSmartCompress);
  const [gitignore, setGitignore] = createSignal(props.settings.defaultRespectGitignore);
  const [encrypt, setEncrypt] = createSignal(false);
  const [encryptHeaders, setEncryptHeaders] = createSignal(props.settings.defaultEncryptHeaders);
  const [password, setPassword] = createSignal("");
  const [shell, setShell] = createSignal<"posix" | "powershell" | "cmd">("posix");
  const [cliPreview, setCliPreview] = createSignal("");
  const [copiedCli, setCopiedCli] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);

  const copyCli = () => {
    void navigator.clipboard?.writeText(cliPreview());
    setCopiedCli(true);
    window.setTimeout(() => setCopiedCli(false), 1200);
  };

  createEffect(() => {
    const payload = {
      inputs: inputs().split(",").map((s) => s.trim()).filter(Boolean),
      output: output(),
      format: format(),
      level: level(),
      smartCompress: smartCompress(),
      encrypt: encrypt(),
      encryptHeaders: encryptHeaders(),
      respectGitignore: gitignore(),
    };
    if (isTauri()) {
      void cliSerializeCommand("compress", payload, shell()).then(setCliPreview).catch(() => {});
    } else {
      const encFlag = encrypt() ? " --encrypt --password-stdin" : "";
      setCliPreview(`rsrar compress -f ${format()} -l ${level()}${encFlag} ${output()} ${inputs()}`);
    }
  });

  const estRamMb = () => {
    if (level() === 0) return 8;
    if (format() === "7z") return Math.round(16 * Math.pow(1.65, level()));
    return Math.round(24 + level() * 14);
  };

  const applyPreset = (p: (typeof PRESETS)[number]) => {
    setFormat(p.format);
    setLevel(p.level);
    setOutput(replaceArchiveExt(output(), p.format));
  };

  const handleFormatChange = (nextFmt: string) => {
    setFormat(nextFmt);
    setOutput(replaceArchiveExt(output(), nextFmt));
    if (nextFmt === "tar.zst.rsrar") {
      setEncrypt(true);
    }
  };

  const pickInputs = async () => {
    if (!isTauri()) return;
    try {
      const picked = await pickInputPathsDialog(false);
      if (picked.length > 0) {
        setInputs(picked.join(", "));
        const first = picked[0];
        const base = basename(first) || "archive";
        const sep = Math.max(first.lastIndexOf("/"), first.lastIndexOf("\\"));
        const dir = sep > 0 ? first.slice(0, sep) : ".";
        setOutput(`${dir}/${base}.${format()}`);
      }
    } catch (e) {
      setErrMsg(String(e));
    }
  };

  const start = async () => {
    const list = inputs().split(",").map((s) => s.trim()).filter(Boolean);
    if (list.length === 0) return;
    if ((encrypt() || format() === "tar.zst.rsrar") && !password()) {
      setTab("security");
      setErrMsg(
        tr(
          "Password is required for encrypted archives",
          "Для зашифрованного архива требуется пароль",
        ),
      );
      return;
    }
    setErrMsg(null);
    if (isTauri()) {
      try {
        const id = await taskEnqueueCompress(
          list,
          output(),
          format(),
          level(),
          smartCompress(),
          encrypt(),
          encryptHeaders(),
          gitignore(),
          encrypt() ? password() : undefined,
        );
        props.onStarted(id);
      } catch (e) {
        setErrMsg(String(e));
        return;
      }
    }
    props.onClose();
  };

  const entropy = () => estimateEntropyPct(password());

  return (
    <Dialog
      title={tr("Create Archive", "Создать архив")}
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>{tr("Cancel", "Отмена")}</Button>
          <Button variant="primary" disabled={!inputs().trim()} onClick={() => void start()}>
            {tr("Create", "Создать")}
          </Button>
        </>
      }
    >
      <Show when={errMsg()}>
        {(m) => <Badge tone="danger">{m()}</Badge>}
      </Show>
      <SegmentedControl
        ariaLabel={tr("Section", "Раздел")}
        value={tab()}
        onChange={setTab}
        options={[
          { value: "basic", label: tr("General", "Основное") },
          { value: "security", label: tr("Encryption", "Шифрование") },
          { value: "cli", label: tr("CLI Command", "CLI-команда") },
        ]}
      />

      <Show when={tab() === "basic"}>
        <div class="preset-grid">
          <For each={PRESETS}>
            {(p) => (
              <button
                type="button"
                class={`preset-card ${format() === p.format && level() === p.level ? "active" : ""}`}
                onClick={() => applyPreset(p)}
              >
                <span class="preset-title">{tr(p.titleEn, p.titleRu)}</span>
                <span class="preset-meta tabular">{p.meta}</span>
              </button>
            )}
          </For>
        </div>

        <Field label={tr("Input files & folders", "Файлы и папки")} forId="create-inputs">
          <div class="ui-input-row">
            <input
              id="create-inputs"
              class="ui-input"
              placeholder={tr("Choose files or folders…", "Выберите файлы или папки…")}
              value={inputs()}
              onInput={(e) => setInputs(e.currentTarget.value)}
            />
            <Button onClick={() => void pickInputs()}>
              <FolderInputIcon size={13} />
              <span>{tr("Select…", "Выбрать…")}</span>
            </Button>
          </div>
        </Field>

        <div class="grid-2">
          <Field label={tr("Output archive", "Файл архива")} forId="create-output">
            <input id="create-output" class="ui-input" value={output()} onInput={(e) => setOutput(e.currentTarget.value)} />
          </Field>
          <Field label={tr("Format", "Формат")} forId="create-format">
            <select id="create-format" class="ui-select" value={format()} onChange={(e) => handleFormatChange(e.currentTarget.value)}>
              <option value="tar.zst">{tr("TAR.ZST (fast)", "TAR.ZST (быстрый)")}</option>
              <option value="7z">7z (LZMA2)</option>
              <option value="zip">{tr("ZIP (compatible)", "ZIP (совместимый)")}</option>
              <option value="tar.xz">TAR.XZ</option>
              <option value="tar.gz">TAR.GZ (zlib-rs)</option>
              <option value="tar.zst.rsrar">.RSRAR Vault (AEAD)</option>
            </select>
          </Field>
        </div>

        <Field
          label={tr(
            `Compression level: ${level()} · Est. RAM ~${estRamMb()} MiB`,
            `Уровень сжатия: ${level()} · Оценка ОЗУ ~${estRamMb()} МиБ`,
          )}
          forId="create-level"
        >
          <input id="create-level" class="ui-range" type="range" min="0" max="9" value={level()} onInput={(e) => setLevel(Number(e.currentTarget.value))} />
        </Field>

        <label class="ui-checkbox">
          <input type="checkbox" checked={smartCompress()} onChange={(e) => setSmartCompress(e.currentTarget.checked)} />
          <span>{tr("Smart Compression (store pre-compressed media & high-entropy blocks)", "Smart Compression (Store для медиа и высокой энтропии)")}</span>
        </label>
        <label class="ui-checkbox">
          <input type="checkbox" checked={gitignore()} onChange={(e) => setGitignore(e.currentTarget.checked)} />
          <span>{tr("Respect .gitignore rules", "Учитывать правила .gitignore")}</span>
        </label>
      </Show>

      <Show when={tab() === "security"}>
        <label class="ui-checkbox">
          <input type="checkbox" checked={encrypt()} onChange={(e) => setEncrypt(e.currentTarget.checked)} />
          <span>{tr("Encrypt archive", "Зашифровать архив")}</span>
        </label>
        <Show when={encrypt()}>
          <Field label={tr("Password", "Пароль")} forId="create-pw">
            <div class="ui-input-row">
              <input
                id="create-pw"
                class="ui-input"
                type="password"
                value={password()}
                onInput={(e) => setPassword(e.currentTarget.value)}
              />
              <Button onClick={() => setPassword(randomPassword())}>{tr("Generate", "Сгенерировать")}</Button>
            </div>
            <div class="entropy-bar">
              <div
                class="entropy-fill"
                style={{
                  transform: `scaleX(${entropy() / 100})`,
                  background: entropy() >= 70 ? "var(--status-ok)" : entropy() >= 40 ? "var(--status-warn)" : "var(--status-danger)",
                }}
              />
            </div>
          </Field>
        </Show>
        <label class="ui-checkbox">
          <input type="checkbox" checked={encryptHeaders()} onChange={(e) => setEncryptHeaders(e.currentTarget.checked)} />
          <span>{tr("Encrypt filenames & directory structure (7z / .rsrar)", "Шифровать имена файлов и структуру (7z / .rsrar)")}</span>
        </label>
        <Show when={encrypt() && format() === "zip"}>
          <Badge tone="warn">
            {tr("ZIP AE-2 leaves filenames unencrypted. Choose 7z or .rsrar for full header privacy.", "ZIP AE-2 оставляет имена файлов открытыми. Выберите 7z или .rsrar.")}
          </Badge>
        </Show>
      </Show>

      <Show when={tab() === "cli"}>
        <div style={{ display: "flex", "align-items": "center", "justify-content": "space-between", gap: "8px" }}>
          <SegmentedControl
            value={shell()}
            onChange={setShell}
            options={[
              { value: "posix", label: "Bash / Zsh" },
              { value: "powershell", label: "PowerShell" },
              { value: "cmd", label: "CMD" },
            ]}
          />
          <Button size="sm" onClick={copyCli}>
            <Show when={copiedCli()} fallback={<CopyIcon size={12} />}>
              <span class="icon-check-pop"><CheckIcon size={12} /></span>
            </Show>
            <span>{copiedCli() ? tr("Copied", "Скопировано") : tr("Copy", "Копировать")}</span>
          </Button>
        </div>
        <pre class="code-block">
          <TerminalIcon size={12} /> {cliPreview()}
        </pre>
      </Show>
    </Dialog>
  );
}
