import { For, Show, createSignal } from "solid-js";
import { isTauri, modKey, previewProtocolUrl } from "../../ipc/client";
import { basename } from "../../ipc/formatters";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { CloudIcon, FolderOpenIcon, PlusIcon, RsrarBrandMark } from "../../ui/icons";
import { Button, Kbd } from "../../ui/primitives";

export interface WelcomeDropzoneProps {
  recentPaths: string[];
  externalDragOver?: boolean;
  onPickArchive: () => void;
  onCreate: () => void;
  onRemote: () => void;
  onOpenPath: (path: string) => void;
}

export function WelcomeDropzone(props: WelcomeDropzoneProps) {
  const [dragOver, setDragOver] = createSignal(false);
  const [iconErr, setIconErr] = createSignal(false);
  const isOver = () => dragOver() || !!props.externalDragOver;

  return (
    <section
      class="welcome"
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDragOver(false);
      }}
    >
      <div
        class={`welcome-surface${isOver() ? " dragover" : ""}${props.recentPaths.length > 0 ? " has-recent" : ""}`}
      >
        <div class="w-head">
          <div class="welcome-icon-wrap">
            <Show when={isTauri() && !iconErr()} fallback={<RsrarBrandMark size={84} />}>
              <img
                src={previewProtocolUrl("/icon/app")}
                width={84}
                height={84}
                alt="rsrar"
                draggable={false}
                onError={() => setIconErr(true)}
              />
            </Show>
          </div>
          <h1 class="welcome-title">rsrar</h1>
          <span class="w-drop">{tr("Drop an archive here", "Перетащите архив сюда")}</span>
          <p class="welcome-desc">
            {tr(
              "Drop an archive here or browse to open. Supports RAR, ZIP, 7z, TAR.ZST, .RSRAR AEAD, ISO, DMG, WIM, and remote HTTP / S3 Range.",
              "Перетащите архив сюда или выберите файл. Поддерживаются RAR, ZIP, 7z, TAR.ZST, ISO, DMG, WIM и удалённые URL / S3.",
            )}
          </p>
        </div>

        <div class="w-body">
          <div class="welcome-actions">
            <Button variant="primary" size="lg" onClick={() => props.onPickArchive()}>
              <FolderOpenIcon size={15} />
              <span>{tr("Open Archive", "Открыть архив")}</span>
              <Kbd>{modKey("O")}</Kbd>
            </Button>
            <Button size="lg" onClick={() => props.onCreate()}>
              <PlusIcon size={15} />
              <span>{tr("Create", "Создать")}</span>
              <Kbd>{modKey("N")}</Kbd>
            </Button>
            <Button size="lg" onClick={() => props.onRemote()}>
              <CloudIcon size={15} />
              <span>URL / S3</span>
            </Button>
          </div>

          <Show when={props.recentPaths.length > 0}>
            <div class="recent-list">
              <div class="recent-label">{tr("Recent", "Недавние")}</div>
              <For each={props.recentPaths.slice(0, 5)}>
                {(p) => {
                  const name = () => basename(p);
                  return (
                    <button type="button" class="recent-item" onClick={() => props.onOpenPath(p)}>
                      <span class="recent-name">
                        <SystemFileIcon name={name()} size={14} />
                        {name()}
                      </span>
                      <span class="recent-path">{p}</span>
                    </button>
                  );
                }}
              </For>
            </div>
          </Show>
        </div>

        <div class="welcome-hints" aria-hidden="true">
          <span class="welcome-hint"><Kbd>{modKey("O")}</Kbd><span>{tr("Open", "Открыть")}</span></span>
          <span class="welcome-hint"><Kbd>{modKey("N")}</Kbd><span>{tr("Create", "Создать")}</span></span>
          <span class="welcome-hint"><Kbd>{modKey("K")}</Kbd><span>{tr("Commands", "Команды")}</span></span>
        </div>
      </div>
    </section>
  );
}
