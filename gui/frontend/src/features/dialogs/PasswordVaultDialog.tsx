import { For, Show, createSignal, onMount } from "solid-js";
import { type PasswordProfile, isTauri, vaultDeleteProfile, vaultListProfiles, vaultSaveProfile } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { Badge, Button, Dialog, Field } from "../../ui/primitives";

export function PasswordVaultDialog(props: { onClose: () => void }) {
  const [profiles, setProfiles] = createSignal<PasswordProfile[]>([]);
  const [label, setLabel] = createSignal("");
  const [hint, setHint] = createSignal("");
  const [secret, setSecret] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [errMsg, setErrMsg] = createSignal<string | null>(null);

  const refresh = async () => {
    if (!isTauri()) return;
    try {
      setProfiles(await vaultListProfiles());
    } catch (e) {
      setErrMsg(String(e));
    }
  };
  onMount(() => void refresh());

  const save = async () => {
    const cleanLabel = label().trim();
    if (!isTauri() || busy() || !cleanLabel || !secret()) return;
    setBusy(true);
    setErrMsg(null);
    try {
      await vaultSaveProfile(cleanLabel, hint().trim(), secret());
      setLabel("");
      setHint("");
      setSecret("");
      await refresh();
    } catch (e) {
      setErrMsg(String(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    if (!isTauri() || busy()) return;
    setBusy(true);
    setErrMsg(null);
    try {
      await vaultDeleteProfile(id);
      await refresh();
    } catch (e) {
      setErrMsg(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title={tr("Password Vault (Keychain)", "Сейф паролей (Keychain)")} onClose={() => props.onClose()}>
      <Show when={errMsg()}>
        {(m) => <Badge tone="danger">{m()}</Badge>}
      </Show>
      <div class="grid-2">
        <Field label={tr("Label", "Название")} forId="vault-label">
          <input id="vault-label" class="ui-input" value={label()} onInput={(e) => setLabel(e.currentTarget.value)} />
        </Field>
        <Field label={tr("Hint", "Подсказка")} forId="vault-hint">
          <input id="vault-hint" class="ui-input" value={hint()} onInput={(e) => setHint(e.currentTarget.value)} />
        </Field>
      </div>
      <div class="ui-input-row">
        <input
          class="ui-input"
          type="password"
          aria-label={tr("Password", "Пароль")}
          placeholder={tr("Password", "Пароль")}
          value={secret()}
          onInput={(e) => setSecret(e.currentTarget.value)}
        />
        <Button variant="primary" disabled={busy() || !label().trim() || !secret()} onClick={() => void save()}>
          {busy() ? tr("Saving…", "Сохранение…") : tr("Save", "Сохранить")}
        </Button>
      </div>
      <div style={{ display: "flex", "flex-direction": "column", gap: "6px" }}>
        <Show
          when={profiles().length > 0}
          fallback={<div class="empty-quiet">{tr("No saved passwords yet", "Сохранённых паролей пока нет")}</div>}
        >
          <For each={profiles()}>
            {(p) => (
              <div class="queue-row" style={{ "justify-content": "space-between" }}>
                <span>{p.label}{p.hint ? ` (${p.hint})` : ""}</span>
                <Button variant="danger" size="sm" disabled={busy()} onClick={() => void remove(p.id)}>
                  {tr("Delete", "Удалить")}
                </Button>
              </div>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}
