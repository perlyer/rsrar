import { createSignal } from "solid-js";
import { tr } from "../../stores/i18n";
import { Button, Dialog, Field } from "../../ui/primitives";

export function RemoteOpenDialog(props: { onClose: () => void; onOpenUrl: (url: string) => void }) {
  const [url, setUrl] = createSignal("https://");
  const isValid = () => /^(https?:\/\/[^/\s]+|s3:\/\/[^/\s]+\/.+)/i.test(url().trim());
  const open = () => {
    const v = url().trim();
    if (!isValid()) return;
    props.onOpenUrl(v);
    props.onClose();
  };

  return (
    <Dialog
      title={tr("Open Remote Archive", "Открыть удалённый архив")}
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>{tr("Cancel", "Отмена")}</Button>
          <Button variant="primary" disabled={!isValid()} onClick={open}>{tr("Open", "Открыть")}</Button>
        </>
      }
    >
      <Field label="URL (HTTPS / HTTP / S3 SigV4 Range)" forId="remote-url">
        <input
          id="remote-url"
          class="ui-input"
          autofocus
          value={url()}
          onInput={(e) => setUrl(e.currentTarget.value)}
          onKeyDown={(e) => e.key === "Enter" && open()}
          placeholder={tr("https://example.com/archive.zip or s3://bucket/key.tar.zst", "https://example.com/archive.zip или s3://bucket/key.tar.zst")}
        />
      </Field>
    </Dialog>
  );
}
