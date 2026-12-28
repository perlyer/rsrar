import { Show, createSignal, onCleanup, onMount } from "solid-js";
import { Channel, invoke } from "@tauri-apps/api/core";
import { type DecodedTaskSnapshot, decodeQueuePacket } from "../../ipc/binaryQueue";
import { applyThemeMode, formatBytes, isTauri } from "../../ipc/formatters";
import type { AppSettingsDto, ThemeMode } from "../../ipc/types";
import { applyLanguageMode, tr } from "../../stores/i18n";
import { SparklineCanvas } from "./SparklineCanvas";

export function QuickProgressMini() {
  const [task, setTask] = createSignal<DecodedTaskSnapshot | null>(null);
  let themeMode: ThemeMode = "system";

  onMount(() => {
    try {
      const saved = localStorage.getItem("rsrar.theme") as ThemeMode | null;
      if (saved === "dark" || saved === "light" || saved === "system") {
        themeMode = saved;
        applyThemeMode(saved);
      }
    } catch {
      // Ignore storage access failures.
    }
    const mq = window.matchMedia?.("(prefers-color-scheme: light)");
    const onScheme = () => {
      if (themeMode === "system") applyThemeMode("system");
    };
    mq?.addEventListener?.("change", onScheme);
    onCleanup(() => mq?.removeEventListener?.("change", onScheme));
    if (!isTauri()) return;
    void invoke<AppSettingsDto>("settings_get")
      .then((s) => {
        themeMode = s.theme;
        applyThemeMode(s.theme);
        applyLanguageMode(s.language);
      })
      .catch(() => {});
    const ch = new Channel<ArrayBuffer>();
    ch.onmessage = (buf) => {
      try {
        const list = decodeQueuePacket(buf);
        const active = list.find((t) => t.status === "running" || t.status === "paused") ?? list[0];
        setTask(active ?? null);
      } catch {
        // Ignore trailing frame during teardown.
      }
    };
    void invoke<void>("subscribe_queue_channel", { channel: ch });
  });

  const isDone = () => {
    const s = task()?.status;
    return s === "completed" || s === "failed" || s === "cancelled";
  };

  const pct = () => {
    const t = task();
    if (!t || t.bytes_total <= 0) return t?.status === "completed" ? 100 : 0;
    return Math.min(100, (t.bytes_done / t.bytes_total) * 100);
  };

  const etaStr = () => {
    const ms = task()?.eta_ms;
    if (!ms) return "—";
    const sec = Math.max(0, Math.round(ms / 1000));
    return `${String(Math.floor(sec / 60)).padStart(2, "0")}:${String(sec % 60).padStart(2, "0")}`;
  };

  const control = (action: string) => {
    const t = task();
    if (t && isTauri()) {
      void invoke<void>("task_control", { taskId: t.id, action });
    }
  };

  const closeWindow = () => {
    if (isTauri()) void invoke<void>("plugin:window|close", { label: "quick-progress" });
    else window.close();
  };

  return (
    <div class="mini-card">
      <div class="mini-top">
        <span class="mini-title">{task()?.label ?? tr("rsrar — operation", "rsrar — операция")}</span>
        <span class="tabular" style={{ "font-weight": "600" }}>{pct().toFixed(1)}%</span>
      </div>
      <div class="progress-track">
        <div class="progress-fill" style={{ transform: `scaleX(${pct() / 100})` }} />
      </div>
      <div class="mini-mid">
        <SparklineCanvas speeds={task()?.speed_history ?? []} width={215} height={32} />
        <div class="tabular mini-stats">
          <div>{formatBytes(task()?.speed_bps ?? 0)}/s</div>
          <div>ETA {etaStr()}</div>
        </div>
      </div>
      <Show
        when={task()?.error}
        fallback={<div class="mini-entry">{task()?.current_entry || tr("Preparing…", "Подготовка...")}</div>}
      >
        {(err) => (
          <div class="mini-entry" style={{ color: "var(--danger)" }}>
            {err()}
          </div>
        )}
      </Show>
      <div class="mini-actions">
        <Show
          when={!isDone()}
          fallback={
            <button type="button" class="mini-btn" onClick={closeWindow}>
              {tr("Close", "Закрыть")}
            </button>
          }
        >
          <button
            type="button"
            class="mini-btn"
            disabled={!task()}
            onClick={() => control(task()?.status === "paused" ? "resume" : "pause")}
          >
            {task()?.status === "paused" ? tr("Resume", "Продолжить") : tr("Pause", "Пауза")}
          </button>
          <button type="button" class="mini-btn mini-btn--danger" disabled={!task()} onClick={() => control("cancel")}>
            {tr("Cancel", "Отмена")}
          </button>
        </Show>
      </div>
    </div>
  );
}
