import { For, Show } from "solid-js";
import { formatBytes } from "../../ipc/formatters";
import { type TaskSnapshot, isTauri, openQuickProgressWindow, taskControl } from "../../ipc/client";
import { PauseIcon, PlayIcon, XIcon } from "../../ui/icons";
import { Badge, Button, IconButton } from "../../ui/primitives";
import { SparklineCanvas } from "./SparklineCanvas";

export interface QueueDrawerProps {
  tasks: TaskSnapshot[];
  onClose: () => void;
}

function isFinished(status: TaskSnapshot["status"]): boolean {
  return status === "completed" || status === "failed" || status === "cancelled";
}

export function QueueDrawer(props: QueueDrawerProps) {
  const pct = (t: TaskSnapshot) =>
    t.bytes_total > 0 ? Math.min(100, (t.bytes_done / t.bytes_total) * 100) : t.status === "completed" ? 100 : 0;

  const tone = (s: TaskSnapshot["status"]) => {
    if (s === "completed") return "ok";
    if (s === "failed") return "danger";
    if (s === "paused") return "warn";
    if (s === "running") return "accent";
    return "neutral";
  };

  const statusLabel = (s: TaskSnapshot["status"]) => {
    const map: Record<TaskSnapshot["status"], string> = {
      queued: "В очереди",
      running: "Выполняется",
      paused: "Пауза",
      completed: "Готово",
      failed: "Ошибка",
      cancelled: "Отменено",
    };
    return map[s];
  };

  const hasFinished = () => props.tasks.some((t) => isFinished(t.status));
  const activeCount = () => props.tasks.filter((t) => !isFinished(t.status)).length;

  const handleClearFinished = () => {
    const shouldClose = activeCount() === 0;
    void taskControl("", "clear_finished");
    if (shouldClose) props.onClose();
  };

  const handleDismissRow = (taskId: string) => {
    const shouldClose = props.tasks.length <= 1;
    void taskControl(taskId, "dismiss");
    if (shouldClose) props.onClose();
  };

  const completedSummary = (t: TaskSnapshot) => {
    if (t.label.startsWith("Проверка")) {
      return `Целостность подтверждена · проверено файлов: ${t.files_done}, ошибок CRC нет`;
    }
    return `${t.files_done} файл. · ${formatBytes(t.bytes_done)}`;
  };

  return (
    <div class="queue-drawer" role="region" aria-label="Очередь операций">
      <div class="queue-drawer-head">
        <span class="queue-drawer-title">Очередь операций ({props.tasks.length})</span>
        <div style={{ display: "inline-flex", "align-items": "center", gap: "6px" }}>
          <Show when={activeCount() > 0 && isTauri()}>
            <Button size="sm" variant="ghost" onClick={() => void openQuickProgressWindow()}>
              Мини-окно
            </Button>
          </Show>
          <Show when={hasFinished()}>
            <Button size="sm" variant="ghost" onClick={handleClearFinished}>
              Очистить готовые
            </Button>
          </Show>
          <IconButton label="Скрыть очередь операций (⌘J)" size="sm" onClick={() => props.onClose()}>
            <XIcon size={13} />
          </IconButton>
        </div>
      </div>

      <Show
        when={props.tasks.length > 0}
        fallback={<span style={{ color: "var(--text-muted)", "font-size": "12px", padding: "4px 2px" }}>Очередь операций пуста</span>}
      >
        <For each={props.tasks}>
          {(t) => (
            <div class="queue-row">
              <div class="queue-row-main">
                <div style={{ display: "flex", "align-items": "center", gap: "8px", "min-width": 0 }}>
                  <span style={{ overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap", "font-weight": 500 }}>
                    {t.label}
                  </span>
                  <Badge tone={tone(t.status)}>{statusLabel(t.status)}</Badge>
                </div>
                <div class="progress-track">
                  <div
                    class={`progress-fill ${t.status === "running" ? "progress-fill--running" : t.status === "completed" ? "progress-fill--ok" : t.status === "failed" ? "progress-fill--danger" : ""}`.trim()}
                    style={{ transform: `scaleX(${pct(t) / 100})` }}
                  />
                </div>
                <Show when={t.status === "completed"}>
                  <span style={{ color: "var(--text-muted)", "font-size": "11px" }}>{completedSummary(t)}</span>
                </Show>
                <Show when={t.error}>
                  <span style={{ color: "var(--status-danger)", "font-size": "11px" }}>{t.error}</span>
                </Show>
              </div>
              <SparklineCanvas speeds={t.speed_history} ratios={t.ratio_history} width={120} height={24} />
              <span class="tabular" style={{ "font-size": "11px", color: "var(--text-secondary)", "min-width": "72px", "text-align": "right" }}>
                {t.status === "running" ? `${formatBytes(t.speed_bps)}/s` : `${pct(t).toFixed(0)}%`}
              </span>
              <Show when={t.status === "running" || t.status === "paused"}>
                <IconButton
                  label={t.status === "paused" ? "Продолжить" : "Пауза"}
                  size="sm"
                  onClick={() => void taskControl(t.id, t.status === "paused" ? "resume" : "pause")}
                >
                  <Show when={t.status === "paused"} fallback={<PauseIcon size={13} />}>
                    <PlayIcon size={13} />
                  </Show>
                </IconButton>
                <IconButton label="Отменить задачу" size="sm" onClick={() => void taskControl(t.id, "cancel")}>
                  <XIcon size={13} />
                </IconButton>
              </Show>
              <Show when={isFinished(t.status)}>
                <IconButton label="Убрать из списка" size="sm" onClick={() => handleDismissRow(t.id)}>
                  <XIcon size={13} />
                </IconButton>
              </Show>
            </div>
          )}
        </For>
      </Show>
    </div>
  );
}
