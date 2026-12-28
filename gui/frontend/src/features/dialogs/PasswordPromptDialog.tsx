import { Show, createSignal } from "solid-js";
import { basename } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { LockIcon } from "../../ui/icons";
import { Badge, Button, Dialog, Field } from "../../ui/primitives";

export interface PasswordPromptDialogProps {
  source: string;
  invalidAttempt: boolean;
  onSubmit: (password: string, saveToVault: boolean) => void;
  onClose: () => void;
}

export function PasswordPromptDialog(props: PasswordPromptDialogProps) {
  const [pw, setPw] = createSignal("");
  const [saveToVault, setSaveToVault] = createSignal(false);

  const fileName = () => basename(props.source);

  const submit = () => {
    const val = pw();
    if (!val) return;
    props.onSubmit(val, saveToVault());
  };

  return (
    <Dialog
      title={tr("Encrypted Archive", "Архив защищён паролем")}
      width="min(440px, 92vw)"
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>{tr("Cancel", "Отмена")}</Button>
          <Button variant="primary" disabled={!pw()} onClick={submit}>
            {tr("Unlock", "Открыть")}
          </Button>
        </>
      }
    >
      <div style={{ display: "flex", "align-items": "center", gap: "8px", "flex-wrap": "wrap" }}>
        <Badge tone="warn">
          <LockIcon size={10} />
          <span>{tr("Key required", "Требуется ключ")}</span>
        </Badge>
        <span style={{ "font-size": "12.5px", color: "var(--text-secondary)", "word-break": "break-all" }}>
          {fileName()}
        </span>
      </div>

      <Show when={props.invalidAttempt}>
        <div style={{ color: "var(--status-danger)", "font-size": "12px" }}>
          {tr("Incorrect password. Check your keyboard layout and try again.", "Неверный пароль. Проверьте раскладку и повторите попытку.")}
        </div>
      </Show>

      <Field label={tr("Archive password", "Пароль архива")} forId="unlock-archive-pw">
        <input
          id="unlock-archive-pw"
          class="ui-input"
          type="password"
          autofocus
          placeholder={tr("Enter password…", "Введите пароль…")}
          value={pw()}
          onInput={(e) => setPw(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              submit();
            }
          }}
        />
      </Field>

      <label class="ui-checkbox">
        <input
          type="checkbox"
          checked={saveToVault()}
          onChange={(e) => setSaveToVault(e.currentTarget.checked)}
        />
        <span>{tr("Save password to OS Keychain Vault", "Сохранить пароль в системный Сейф (Keychain)")}</span>
      </label>
    </Dialog>
  );
}
