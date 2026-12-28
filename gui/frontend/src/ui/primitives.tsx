/* OpenUI declarative primitive library for SolidJS 1.9 (never destructure props). */
import { For, type JSX, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { MAC_KEY_SYMBOLS, splitKeyCombo } from "../ipc/client";
import { getUiScale } from "../ipc/formatters";
import { tr } from "../stores/i18n";
import { XIcon } from "./icons";

export function useCopyFeedback(): [() => boolean, (text: string) => void] {
  const [copied, setCopied] = createSignal(false);
  let timer: number | undefined;
  onCleanup(() => {
    if (timer !== undefined) window.clearTimeout(timer);
  });
  const copy = (text: string) => {
    try {
      void navigator.clipboard?.writeText(text);
    } catch {
      // Ignore clipboard failures.
    }
    setCopied(true);
    if (timer !== undefined) window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      timer = undefined;
      setCopied(false);
    }, 1200);
  };
  return [copied, copy];
}

export function clampPopover(
  el: HTMLElement,
  x: number,
  y: number,
  flipTop?: number,
): { left: number; top: number } {
  const s = getUiScale();
  const vw = window.innerWidth / s;
  const vh = window.innerHeight / s;
  const w = el.offsetWidth || 240;
  const h = el.offsetHeight || 200;
  const left = Math.max(8, Math.min(vw - w - 8, x));
  let top = y;
  if (top + h + 8 > vh) {
    const alt = (flipTop ?? y) - h;
    top = alt >= 8 ? alt : Math.max(8, vh - h - 8);
  }
  return { left, top };
}

export interface ButtonProps {
  variant?: "default" | "primary" | "ghost" | "danger";
  size?: "sm" | "md" | "lg";
  disabled?: boolean;
  type?: "button" | "submit";
  title?: string;
  ariaLabel?: string;
  onClick?: (e: MouseEvent) => void;
  children: JSX.Element;
}

export function Button(props: ButtonProps) {
  const cls = () => {
    const v = props.variant ?? "default";
    const sz = props.size ?? "md";
    return `ui-btn ${v !== "default" ? `ui-btn--${v}` : ""} ${sz !== "md" ? `ui-btn--${sz}` : ""}`.trim();
  };
  return (
    <button
      type={props.type ?? "button"}
      class={cls()}
      disabled={props.disabled}
      title={props.title}
      aria-label={props.ariaLabel}
      onClick={(e) => props.onClick?.(e)}
    >
      {props.children}
    </button>
  );
}

export interface IconButtonProps {
  label: string;
  active?: boolean;
  disabled?: boolean;
  size?: "sm" | "md";
  onClick?: (e: MouseEvent) => void;
  children: JSX.Element;
}

export function IconButton(props: IconButtonProps) {
  return (
    <button
      type="button"
      class={`ui-icon-btn ${props.size === "sm" ? "ui-icon-btn--sm" : ""} ${props.active ? "ui-icon-btn--active" : ""}`.trim()}
      aria-label={props.label}
      aria-pressed={props.active !== undefined ? props.active : undefined}
      title={props.label}
      disabled={props.disabled}
      onClick={(e) => props.onClick?.(e)}
    >
      {props.children}
    </button>
  );
}

export interface KbdProps {
  children: JSX.Element;
}

export function Kbd(props: KbdProps) {
  const keys = () => (typeof props.children === "string" ? splitKeyCombo(props.children) : null);
  return (
    <Show when={keys()} fallback={<kbd class="keycap">{props.children}</kbd>}>
      {(list) => (
        <span class="key-combo">
          <For each={list()}>
            {(k) => (
              <kbd
                class={`keycap${MAC_KEY_SYMBOLS.has(k) ? " keycap--sym" : ""}${k.length > 2 ? " keycap--wide" : ""}`}
              >
                {k}
              </kbd>
            )}
          </For>
        </span>
      )}
    </Show>
  );
}

export interface BadgeProps {
  tone?: "neutral" | "accent" | "ok" | "warn" | "danger";
  children: JSX.Element;
}

export function Badge(props: BadgeProps) {
  const cls = () => {
    const t = props.tone ?? "neutral";
    return t === "neutral" ? "ui-badge" : `ui-badge ui-badge--${t}`;
  };
  return <span class={cls()}>{props.children}</span>;
}

export interface FieldProps {
  label: string;
  hint?: string;
  forId?: string;
  children: JSX.Element;
}

export function Field(props: FieldProps) {
  return (
    <div class="ui-field">
      <label class="ui-field-label" for={props.forId}>{props.label}</label>
      {props.children}
      <Show when={props.hint}>
        <span class="ui-field-hint">{props.hint}</span>
      </Show>
    </div>
  );
}

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
}

export interface SegmentedControlProps<T extends string> {
  options: readonly SegmentedOption<T>[];
  value: T;
  onChange: (value: T) => void;
  ariaLabel?: string;
}

export function SegmentedControl<T extends string>(props: SegmentedControlProps<T>) {
  let trackRef: HTMLDivElement | undefined;
  const btnRefs: HTMLButtonElement[] = [];
  const [thumb, setThumb] = createSignal({ x: 0, w: 0, ready: false });

  const measure = () => {
    const idx = props.options.findIndex((o) => o.value === props.value);
    const btn = idx >= 0 ? btnRefs[idx] : undefined;
    if (!btn || btn.offsetWidth === 0) return;
    setThumb({ x: btn.offsetLeft, w: btn.offsetWidth, ready: true });
  };

  createEffect(() => {
    void props.value;
    void props.options.map((o) => o.label).join("|");
    queueMicrotask(measure);
  });

  onMount(() => {
    requestAnimationFrame(measure);
    if (typeof ResizeObserver !== "undefined" && trackRef) {
      const ro = new ResizeObserver(measure);
      ro.observe(trackRef);
      onCleanup(() => ro.disconnect());
    }
  });

  return (
    <div ref={trackRef} class={`ui-segmented ${thumb().ready ? "has-thumb" : ""}`.trim()} role="tablist" aria-label={props.ariaLabel}>
      <span
        class={`ui-seg-thumb ${thumb().ready ? "ready" : ""}`.trim()}
        aria-hidden="true"
        style={{
          transform: `translate3d(${thumb().x}px, 0, 0)`,
          width: `${thumb().w}px`,
        }}
      />
      <For each={props.options}>
        {(opt, idx) => (
          <button
            ref={(el) => {
              btnRefs[idx()] = el;
            }}
            type="button"
            role="tab"
            class="ui-seg-item"
            aria-selected={props.value === opt.value}
            onClick={() => props.onChange(opt.value)}
          >
            {opt.label}
          </button>
        )}
      </For>
    </div>
  );
}

export interface DialogProps {
  title: string;
  width?: string;
  bodyClass?: string;
  onClose: () => void;
  headerExtra?: JSX.Element;
  footer?: JSX.Element;
  children: JSX.Element;
}

const DIALOG_FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function Dialog(props: DialogProps) {
  let dialogRef: HTMLDivElement | undefined;
  let prevFocused: HTMLElement | null = null;

  onMount(() => {
    prevFocused = document.activeElement as HTMLElement | null;
    queueMicrotask(() => {
      if (!dialogRef) return;
      const target =
        dialogRef.querySelector<HTMLElement>("[autofocus]:not([disabled])") ??
        dialogRef.querySelector<HTMLElement>(DIALOG_FOCUSABLE) ??
        dialogRef;
      target.focus();
    });
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        props.onClose();
        return;
      }
      if (e.key === "Tab" && dialogRef) {
        const focusables = Array.from(dialogRef.querySelectorAll<HTMLElement>(DIALOG_FOCUSABLE));
        if (focusables.length === 0) {
          e.preventDefault();
          dialogRef.focus();
          return;
        }
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        const active = document.activeElement;
        if (!dialogRef.contains(active)) {
          e.preventDefault();
          (e.shiftKey ? last : first).focus();
        } else if (e.shiftKey && (active === first || active === dialogRef)) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && active === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    onCleanup(() => {
      window.removeEventListener("keydown", onKey, true);
      prevFocused?.focus?.();
    });
  });

  return (
    <Portal>
      <div class="ui-dialog-backdrop" onClick={() => props.onClose()}>
        <div
          ref={dialogRef}
          tabIndex={-1}
          class="ui-dialog"
          role="dialog"
          aria-modal="true"
          aria-label={props.title}
          style={props.width ? { width: props.width } : undefined}
          onClick={(e) => e.stopPropagation()}
        >
          <div class="ui-dialog-header">
            <h2 class="ui-dialog-title" title={props.title}>{props.title}</h2>
            <div style={{ display: "flex", "align-items": "center", gap: "6px", "flex-shrink": 0 }}>
              <Show when={props.headerExtra}>{props.headerExtra}</Show>
              <IconButton label={tr("Close", "Закрыть")} size="sm" onClick={() => props.onClose()}>
                <XIcon size={14} />
              </IconButton>
            </div>
          </div>
          <div class={`ui-dialog-body ${props.bodyClass ?? ""}`.trim()}>{props.children}</div>
          <Show when={props.footer}>
            <div class="ui-dialog-footer">{props.footer}</div>
          </Show>
        </div>
      </div>
    </Portal>
  );
}
