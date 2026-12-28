import { For, Show, createMemo } from "solid-js";
import { formatBytes } from "../../ipc/formatters";
import {
  type TaskSnapshot,
  cancelPostQueuePower,
  isTauri,
  modKey,
  openQuickProgressWindow,
  schedulePostQueuePower,
  taskControl,
} from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { PauseIcon, PlayIcon, XIcon } from "../../ui/icons";
import { Badge, Button, IconButton } from "../../ui/primitives";
import { SparklineCanvas } from "./SparklineCanvas";

export interface QueueDrawerProps {
  tasks: TaskSnapshot[];
  powerAction: string;
  onPowerActionChange: (val: string) => void;
  onClose: () => void;
}

function isFinished(status: TaskSnapshot["status"]): boolean {
  return status === "completed" || status === "failed" || status === "cancelled";
}

export function QueueDrawer(props: QueueDrawerProps) {
  // Stable ID list prevents SolidJS `<For>` from tearing down `.queue-row` buttons on telemetry ticks.
  const taskIds = createMemo(
    () => props.tasks.map((t) => t.id),
    [] as string[],
    { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) },
  );
  const taskMap = createMemo(() => {
    const m = new Map<string, TaskSnapshot>();
    for (const t of props.tasks) m.set(t.id, t);
    return m;
  });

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
    const map: Record<TaskSnapshot["status"], [string, string]> = {
      queued: ["Queued", "В очереди"],
      running: ["Running", "Выполняется"],
      paused: ["Paused", "Пауза"],
      completed: ["Done", "Готово"],
      failed: ["Failed", "Ошибка"],
      cancelled: ["Cancelled", "Отменено"],
    };
    return tr(map[s][0], map[s][1]);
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
    if (t.label.startsWith("Проверка") || t.label.startsWith("Verifying")) {
      return tr(
        `Integrity verified · ${t.files_done} files checked, 0 CRC errors`,
        `Целостность подтверждена · проверено файлов: ${t.files_done}, ошибок CRC нет`,
      );
    }
    return tr(`${t.files_done} files · ${formatBytes(t.bytes_done)}`, `${t.files_done} файл. · ${formatBytes(t.bytes_done)}`);
  };

  return (
    <div class="queue-drawer" role="region" aria-label={tr("Task queue", "Очередь операций")}>
      <div class="queue-drawer-head">
        <span class="queue-drawer-title">{tr("Task Queue", "Очередь операций")} ({props.tasks.length})</span>
        <div style={{ display: "inline-flex", "align-items": "center", gap: "6px" }}>
          <Show when={(activeCount() > 0 || props.powerAction !== "none") && isTauri()}>
            <select
              class="ui-select"
              style={{ height: "24px", "font-size": "11px", padding: "0 6px" }}
              aria-label={tr("After queue finishes", "После завершения очереди")}
              value={props.powerAction}
              onChange={(e) => {
                const val = e.currentTarget.value;
                props.onPowerActionChange(val);
                if (val === "none") void cancelPostQueuePower();
                else void schedulePostQueuePower(val, 30);
              }}
            >
              <option value="none">{tr("After: Do nothing", "После: ничего")}</option>
              <option value="sleep">{tr("After: Sleep", "После: сон")}</option>
              <option value="hibernate">{tr("After: Hibernate", "После: гибернация")}</option>
              <option value="shutdown">{tr("After: Shut down", "После: выключение")}</option>
            </select>
            <Show when={props.powerAction !== "none"}>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  props.onPowerActionChange("none");
                  void cancelPostQueuePower();
                }}
              >
                {tr("Cancel", "Отменить")}
              </Button>
            </Show>
          </Show>
          <Show when={activeCount() > 0 && isTauri()}>
            <Button size="sm" variant="ghost" onClick={() => void openQuickProgressWindow()}>
              {tr("Mini Window", "Мини-окно")}
            </Button>
          </Show>
          <Show when={hasFinished()}>
            <Button size="sm" variant="ghost" onClick={handleClearFinished}>
              {tr("Clear Finished", "Очистить готовые")}
            </Button>
          </Show>
          <IconButton label={tr(`Hide task queue (${modKey("J")})`, `Скрыть очередь операций (${modKey("J")})`)} size="sm" onClick={() => props.onClose()}>
            <XIcon size={13} />
          </IconButton>
        </div>
      </div>

      <Show
        when={taskIds().length > 0}
        fallback={<span style={{ color: "var(--text-muted)", "font-size": "12px", padding: "4px 2px" }}>{tr("No active operations", "Очередь операций пуста")}</span>}
      >
        <For each={taskIds()}>
          {(id) => {
            const task = createMemo(() => taskMap().get(id));
            return (
              <Show when={task()}>
                {(t) => (
                  <div class="queue-row">
                    <div class="queue-row-main">
                      <div style={{ display: "flex", "align-items": "center", gap: "8px", "min-width": 0 }}>
                        <span style={{ overflow: "hidden", "text-overflow": "ellipsis", "white-space": "nowrap", "font-weight": 500 }}>
                          {t().label}
                        </span>
                        <Badge tone={tone(t().status)}>{statusLabel(t().status)}</Badge>
                      </div>
                      <div class="progress-track">
                        <div
                          class={`progress-fill ${t().status === "running" ? "progress-fill--running" : t().status === "completed" ? "progress-fill--ok" : t().status === "failed" ? "progress-fill--danger" : ""}`.trim()}
                          style={{ transform: `scaleX(${pct(t()) / 100})` }}
                        />
                      </div>
                      <Show when={t().status === "completed"}>
                        <span style={{ color: "var(--text-muted)", "font-size": "11px" }}>{completedSummary(t())}</span>
                      </Show>
                      <Show when={t().error}>
                        <span style={{ color: "var(--status-danger)", "font-size": "11px" }}>{t().error}</span>
                      </Show>
                    </div>
                    <SparklineCanvas speeds={t().speed_history} width={120} height={24} />
                    <Show when={!isFinished(t().status)}>
                      <select
                        class="ui-select"
                        style={{ height: "22px", "font-size": "11px", padding: "0 4px", width: "68px" }}
                        aria-label={tr("I/O priority", "Приоритет I/O")}
                        value={t().priority}
                        onChange={(e) => void taskControl(id, e.currentTarget.value)}
                      >
                        <option value="low">{tr("Low", "Низк.")}</option>
                        <option value="normal">{tr("Norm", "Обыч.")}</option>
                        <option value="high">{tr("High", "Выс.")}</option>
                      </select>
                    </Show>
                    <span class="tabular" style={{ "font-size": "11px", color: "var(--text-secondary)", "min-width": "72px", "text-align": "right" }}>
                      {t().status === "running" ? `${formatBytes(t().speed_bps)}/s` : `${pct(t()).toFixed(0)}%`}
                    </span>
                    <Show when={t().status === "running" || t().status === "paused"}>
                      <IconButton
                        label={t().status === "paused" ? tr("Resume", "Продолжить") : tr("Pause", "Пауза")}
                        size="sm"
                        onClick={() => void taskControl(id, t().status === "paused" ? "resume" : "pause")}
                      >
                        <Show when={t().status === "paused"} fallback={<PauseIcon size={13} />}>
                          <PlayIcon size={13} />
                        </Show>
                      </IconButton>
                      <IconButton label={tr("Cancel task", "Отменить задачу")} size="sm" onClick={() => void taskControl(id, "cancel")}>
                        <XIcon size={13} />
                      </IconButton>
                    </Show>
                    <Show when={isFinished(t().status)}>
                      <IconButton label={tr("Dismiss", "Убрать из списка")} size="sm" onClick={() => handleDismissRow(id)}>
                        <XIcon size={13} />
                      </IconButton>
                    </Show>
                  </div>
                )}
              </Show>
            );
          }}
        </For>
      </Show>
    </div>
  );
}
