/* OpenUI declarative primitive library for SolidJS 1.9 (never destructure props). */
import { For, type JSX, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { MAC_KEY_SYMBOLS, splitKeyCombo } from "../ipc/client";
import { tr } from "../stores/i18n";
import { XIcon } from "./icons";

export interface ButtonProps {
  variant?: "default" | "primary" | "ghost" | "danger";
  size?: "sm" | "md" | "lg";
  disabled?: boolean;
  type?: "button" | "submit";
  title?: string;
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
    void props.options.length;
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

export interface PopoverMenuItem {
  id: string;
  label: string;
  icon?: JSX.Element;
  shortcut?: string;
  separatorBefore?: boolean;
}

export interface PopoverMenuProps {
  items: PopoverMenuItem[];
  onSelect: (id: string) => void;
  trigger: (props: { open: boolean; toggle: (e: MouseEvent) => void }) => JSX.Element;
  align?: "left" | "right";
}

export function PopoverMenu(props: PopoverMenuProps) {
  const [open, setOpen] = createSignal(false);
  const [pos, setPos] = createSignal({ top: 0, left: 0 });
  let menuRef: HTMLDivElement | undefined;

  const close = () => setOpen(false);

  const onDocDown = (e: MouseEvent) => {
    if (open() && menuRef && !menuRef.contains(e.target as Node)) {
      close();
    }
  };
  const onDocKey = (e: KeyboardEvent) => {
    if (open() && e.key === "Escape") close();
  };

  onMount(() => {
    window.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onDocKey);
    onCleanup(() => {
      window.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onDocKey);
    });
  });

  const toggle = (e: MouseEvent) => {
    e.stopPropagation();
    if (open()) {
      close();
      return;
    }
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const width = 230;
    const left = props.align === "right" ? Math.max(8, rect.right - width) : Math.min(window.innerWidth - width - 8, rect.left);
    setPos({ top: rect.bottom + 5, left });
    setOpen(true);
  };

  return (
    <>
      {props.trigger({ open: open(), toggle })}
      <Show when={open()}>
        <div
          ref={menuRef}
          class="ui-popover"
          role="menu"
          style={{ top: `${pos().top}px`, left: `${pos().left}px` }}
          onMouseDown={(e) => e.stopPropagation()}
        >
          <For each={props.items}>
            {(item) => (
              <>
                <Show when={item.separatorBefore}>
                  <div class="ui-menu-sep" role="separator" />
                </Show>
                <button
                  type="button"
                  role="menuitem"
                  class="ui-menu-item"
                  onClick={() => {
                    close();
                    props.onSelect(item.id);
                  }}
                >
                  <span class="ui-menu-item-left">
                    <Show when={item.icon}>{item.icon}</Show>
                    <span>{item.label}</span>
                  </span>
                  <Show when={item.shortcut}>
                    <Kbd>{item.shortcut}</Kbd>
                  </Show>
                </button>
              </>
            )}
          </For>
        </div>
      </Show>
    </>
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

export function Dialog(props: DialogProps) {
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        props.onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    onCleanup(() => window.removeEventListener("keydown", onKey, true));
  });

  return (
    <div class="ui-dialog-backdrop" onClick={() => props.onClose()}>
      <div
        class="ui-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={props.title}
        style={props.width ? { width: props.width } : undefined}
        onClick={(e) => e.stopPropagation()}
      >
        <div class="ui-dialog-header">
          <h2 class="ui-dialog-title">{props.title}</h2>
          <div style={{ display: "flex", "align-items": "center", gap: "6px" }}>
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
  );
}
