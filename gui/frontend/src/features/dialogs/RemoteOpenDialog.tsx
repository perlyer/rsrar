import { createSignal } from "solid-js";
import { Button, Dialog, Field } from "../../ui/primitives";

export function RemoteOpenDialog(props: { onClose: () => void; onOpenUrl: (url: string) => void }) {
  const [url, setUrl] = createSignal("https://");
  const open = () => {
    const v = url().trim();
    if (!v) return;
    props.onOpenUrl(v);
    props.onClose();
  };

  return (
    <Dialog
      title="Открыть удалённый архив"
      onClose={() => props.onClose()}
      footer={
        <>
          <Button onClick={() => props.onClose()}>Отмена</Button>
          <Button variant="primary" onClick={open}>Открыть</Button>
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
          placeholder="https://example.com/archive.zip или s3://bucket/key.tar.zst"
        />
      </Field>
    </Dialog>
  );
}
