import { For, Show, createEffect, createSignal } from "solid-js";
import {
  type AppSettingsDto,
  cliSerializeCommand,
  isTauri,
  pickInputPathsDialog,
  taskEnqueueCompress,
} from "../../ipc/client";
import { CheckIcon, CopyIcon, FolderInputIcon, TerminalIcon } from "../../ui/icons";
import { Badge, Button, Dialog, Field, SegmentedControl } from "../../ui/primitives";

export interface CreateArchiveDialogProps {
  settings: AppSettingsDto;
  initialInputs?: string[];
  onClose: () => void;
  onStarted: (taskId: string) => void;
}

const PRESETS = [
  { id: "fast", title: "Быстрый", meta: "TAR.ZST · L3", format: "tar.zst", level: 3 },
  { id: "max", title: "Максимум", meta: "7z LZMA2 · L9", format: "7z", level: 9 },
  { id: "zip", title: "Совместимый", meta: "ZIP · L6", format: "zip", level: 6 },
  { id: "store", title: "Без сжатия", meta: "Store · L0", format: "zip", level: 0 },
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

export function CreateArchiveDialog(props: CreateArchiveDialogProps) {
  const seed = props.initialInputs ?? [];
  const defaultOut = () => {
    if (seed.length > 0) {
      const first = seed[0];
      const base = first.replace(/[/\\]+$/, "").split(/[/\\]/).pop() || "archive";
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
    setOutput(output().replace(/(\.tar\.zst|\.tar\.xz|\.tar\.gz|\.tar\.zst\.rsrar|\.7z|\.zip)$/i, `.${p.format}`));
  };

  const pickInputs = async () => {
    if (!isTauri()) return;
    const picked = await pickInputPathsDialog(false);
    if (picked.length > 0) {
      setInputs(picked.join(", "));
      const first = picked[0];
      const base = first.replace(/[/\\]+$/, "").split(/[/\\]/).pop() || "archive";
      const dir = first.slice(0, Math.max(0, first.lastIndexOf("/")));
      setOutput(`${dir || "."}/${base}.${format()}`);
    }
  };

  const start = async () => {
    const list = inputs().split(",").map((s) => s.trim()).filter(Boolean);
    if (list.length === 0) return;
    if (isTauri()) {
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
    }
    props.onClose();
  };

  const entropy = () => estimateEntropyPct(password());

  return (
    <Dialog
      title="Создать архив"
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>Отмена</Button>
          <Button variant="primary" disabled={!inputs().trim()} onClick={() => void start()}>Создать</Button>
        </>
      }
    >
      <SegmentedControl
        ariaLabel="Раздел"
        value={tab()}
        onChange={setTab}
        options={[
          { value: "basic", label: "Основное" },
          { value: "security", label: "Шифрование" },
          { value: "cli", label: "CLI-команда" },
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
                <span class="preset-title">{p.title}</span>
                <span class="preset-meta tabular">{p.meta}</span>
              </button>
            )}
          </For>
        </div>

        <Field label="Файлы и папки" forId="create-inputs">
          <div class="ui-input-row">
            <input
              id="create-inputs"
              class="ui-input"
              placeholder="Выберите файлы или папки…"
              value={inputs()}
              onInput={(e) => setInputs(e.currentTarget.value)}
            />
            <Button onClick={() => void pickInputs()}>
              <FolderInputIcon size={13} />
              <span>Выбрать…</span>
            </Button>
          </div>
        </Field>

        <div class="grid-2">
          <Field label="Файл архива" forId="create-output">
            <input id="create-output" class="ui-input" value={output()} onInput={(e) => setOutput(e.currentTarget.value)} />
          </Field>
          <Field label="Формат" forId="create-format">
            <select id="create-format" class="ui-select" value={format()} onChange={(e) => setFormat(e.currentTarget.value)}>
              <option value="tar.zst">TAR.ZST (быстрый)</option>
              <option value="7z">7z (LZMA2)</option>
              <option value="zip">ZIP (совместимый)</option>
              <option value="tar.xz">TAR.XZ</option>
              <option value="tar.gz">TAR.GZ (zlib-rs)</option>
              <option value="tar.zst.rsrar">.RSRAR Vault (AEAD)</option>
            </select>
          </Field>
        </div>

        <Field label={`Уровень сжатия: ${level()} · Оценка ОЗУ ~${estRamMb()} МиБ`} forId="create-level">
          <input id="create-level" class="ui-range" type="range" min="0" max="9" value={level()} onInput={(e) => setLevel(Number(e.currentTarget.value))} />
        </Field>

        <label class="ui-checkbox">
          <input type="checkbox" checked={smartCompress()} onChange={(e) => setSmartCompress(e.currentTarget.checked)} />
          <span>Smart Compression (Store для медиа и высокой энтропии)</span>
        </label>
        <label class="ui-checkbox">
          <input type="checkbox" checked={gitignore()} onChange={(e) => setGitignore(e.currentTarget.checked)} />
          <span>Учитывать правила .gitignore</span>
        </label>
      </Show>

      <Show when={tab() === "security"}>
        <label class="ui-checkbox">
          <input type="checkbox" checked={encrypt()} onChange={(e) => setEncrypt(e.currentTarget.checked)} />
          <span>Зашифровать архив</span>
        </label>
        <Show when={encrypt()}>
          <Field label="Пароль" forId="create-pw">
            <div class="ui-input-row">
              <input
                id="create-pw"
                class="ui-input"
                type="password"
                value={password()}
                onInput={(e) => setPassword(e.currentTarget.value)}
              />
              <Button onClick={() => setPassword(randomPassword())}>Сгенерировать</Button>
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
          <span>Шифровать имена файлов и структуру (7z / .rsrar)</span>
        </label>
        <Show when={encrypt() && format() === "zip"}>
          <Badge tone="warn">ZIP AE-2 оставляет имена файлов открытыми. Выберите 7z или .rsrar.</Badge>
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
            <span>{copiedCli() ? "Скопировано" : "Копировать"}</span>
          </Button>
        </div>
        <pre class="code-block">
          <TerminalIcon size={12} /> {cliPreview()}
        </pre>
      </Show>
    </Dialog>
  );
}
