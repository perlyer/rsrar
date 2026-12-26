import { Show, createSignal } from "solid-js";
import { isTauri, previewProtocolUrl } from "../ipc/client";
import { FileTextIcon, FolderIcon } from "./icons";

export interface SystemFileIconProps {
  name: string;
  isDir?: boolean;
  size?: number;
}

function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "file";
  const ext = name.slice(dot + 1).toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 16);
  return ext || "file";
}

/** Renders the native OS icon fetched from `NSWorkspace` via `rsrar-preview://localhost/icon/*`. */
export function SystemFileIcon(props: SystemFileIconProps) {
  const [failed, setFailed] = createSignal(false);
  const sz = () => props.size ?? 16;
  const src = () =>
    props.isDir
      ? previewProtocolUrl("/icon/dir")
      : previewProtocolUrl(`/icon/ext/${extensionOf(props.name)}`);

  return (
    <Show
      when={isTauri() && !failed()}
      fallback={
        <Show when={props.isDir} fallback={<FileTextIcon size={Math.max(13, sz() - 2)} />}>
          <FolderIcon size={Math.max(13, sz() - 2)} />
        </Show>
      }
    >
      <img
        src={src()}
        width={sz()}
        height={sz()}
        alt=""
        draggable={false}
        decoding="async"
        style={{ width: `${sz()}px`, height: `${sz()}px`, "object-fit": "contain", "flex-shrink": 0, display: "block" }}
        onError={() => setFailed(true)}
      />
    </Show>
  );
}
