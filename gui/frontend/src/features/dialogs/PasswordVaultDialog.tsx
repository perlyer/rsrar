import { For, Show, createSignal, onMount } from "solid-js";
import { type PasswordProfile, isTauri, vaultDeleteProfile, vaultListProfiles, vaultSaveProfile } from "../../ipc/client";
import { Button, Dialog, Field } from "../../ui/primitives";

export function PasswordVaultDialog(props: { onClose: () => void }) {
  const [profiles, setProfiles] = createSignal<PasswordProfile[]>([]);
  const [label, setLabel] = createSignal("");
  const [hint, setHint] = createSignal("");
  const [secret, setSecret] = createSignal("");

  const refresh = async () => {
    if (!isTauri()) return;
    setProfiles(await vaultListProfiles());
  };
  onMount(() => void refresh());

  const save = async () => {
    if (!isTauri() || !label() || !secret()) return;
    await vaultSaveProfile(label(), hint(), secret());
    setLabel("");
    setHint("");
    setSecret("");
    await refresh();
  };

  return (
    <Dialog title="Сейф паролей (Keychain)" onClose={() => props.onClose()}>
      <div class="grid-2">
        <Field label="Название">
          <input class="ui-input" value={label()} onInput={(e) => setLabel(e.currentTarget.value)} />
        </Field>
        <Field label="Подсказка">
          <input class="ui-input" value={hint()} onInput={(e) => setHint(e.currentTarget.value)} />
        </Field>
      </div>
      <div class="ui-input-row">
        <input class="ui-input" type="password" placeholder="Пароль" value={secret()} onInput={(e) => setSecret(e.currentTarget.value)} />
        <Button variant="primary" onClick={() => void save()}>Сохранить</Button>
      </div>
      <div style={{ display: "flex", "flex-direction": "column", gap: "6px" }}>
        <Show
          when={profiles().length > 0}
          fallback={<div class="empty-quiet">Сохранённых паролей пока нет</div>}
        >
          <For each={profiles()}>
            {(p) => (
              <div class="queue-row" style={{ "justify-content": "space-between" }}>
                <span>{p.label}{p.hint ? ` (${p.hint})` : ""}</span>
                <Button variant="danger" size="sm" onClick={() => void vaultDeleteProfile(p.id).then(refresh)}>Удалить</Button>
              </div>
            )}
          </For>
        </Show>
      </div>
    </Dialog>
  );
}
