import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import {
  FLAG_DIR,
  FLAG_ENCRYPTED,
  FLAG_SYMLINK,
  type ViewportRow,
  computeScrollMetrics,
  scrollTopToRow,
} from "../../ipc/binaryViewport";
import {
  describeFileType,
  formatBytes,
  formatDateTime,
  getUiScale,
  methodLabel,
} from "../../ipc/formatters";
import { modKey } from "../../ipc/client";
import { Button, Kbd, clampPopover } from "../../ui/primitives";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { ChevronDownIcon, LinkIcon, LockIcon } from "../../ui/icons";

export interface VirtualTableProps {
  tabId: string;
  dirNode: number;
  initialScrollTop: number;
  rows: ViewportRow[];
  totalRows: number;
  startRow: number;
  rowHeight?: number;
  selectedIds: Set<number>;
  showParentRow: boolean;
  sortField: string;
  sortAsc: boolean;
  filterText: string;
  onResetFilter: () => void;
  onSort: (field: string) => void;
  onRangeChange: (offset: number, limit: number) => void;
  onScrollTopChange: (scrollTop: number) => void;
  onSelect: (ids: number[]) => void;
  onOpenRow: (row: ViewportRow) => void;
  onGoUp: () => void;
  onDragOut: (nodeIds: number[]) => void;
  onQuickLook: (row: ViewportRow) => void;
  onExtractSelection?: () => void;
  onLiveEditSelection?: () => void;
}

interface MarqueeRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const VT_COLUMNS: ReadonlyArray<readonly [string, string, string, string]> = [
  ["name", "Name", "Имя", ""],
  ["size", "Size", "Размер", "num"],
  ["compressed", "Packed", "Сжатый", "num col-pack"],
  ["ratio", "Ratio", "Сжатие", "num col-pack"],
  ["kind", "Type", "Тип", "col-type"],
  ["modified", "Modified", "Изменён", ""],
  ["method", "Method", "Метод", "col-extra"],
  ["crc32", "CRC32", "CRC32", "num col-extra"],
];

export function VirtualTable(props: VirtualTableProps) {
  let scroller: HTMLDivElement | undefined;
  let ctxMenuRef: HTMLDivElement | undefined;
  const [viewportH, setViewportH] = createSignal(520);
  const [marquee, setMarquee] = createSignal<MarqueeRect | null>(null);
  const [anchorNodeId, setAnchorNodeId] = createSignal<number | null>(null);
  const [ctxMenu, setCtxMenu] = createSignal<{ x: number; y: number; row: ViewportRow } | null>(null);
  const rh = () => props.rowHeight ?? 28;
  const parentShift = () => (props.showParentRow ? rh() : 0);
  const metrics = () => computeScrollMetrics(props.totalRows, rh(), viewportH());

  createEffect(() => {
    const m = ctxMenu();
    if (!m) return;
    queueMicrotask(() => {
      if (!ctxMenuRef) return;
      const pos = clampPopover(ctxMenuRef, m.x, m.y);
      if (pos.left !== m.x || pos.top !== m.y) {
        setCtxMenu((cur) => (cur ? { ...cur, x: pos.left, y: pos.top } : null));
      }
    });
  });

  onMount(() => {
    const closeMenu = () => setCtxMenu(null);
    window.addEventListener("mousedown", closeMenu);
    window.addEventListener("blur", closeMenu);
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape" && ctxMenu()) {
        e.stopPropagation();
        closeMenu();
      }
    };
    window.addEventListener("keydown", onEsc, true);
    let ro: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined" && scroller) {
      ro = new ResizeObserver(() => {
        if (scroller) setViewportH(scroller.clientHeight || 520);
      });
      ro.observe(scroller);
      setViewportH(scroller.clientHeight || 520);
    }
    if (scroller && props.initialScrollTop > 0) {
      scroller.scrollTop = props.initialScrollTop;
    }
    onCleanup(() => {
      window.removeEventListener("mousedown", closeMenu);
      window.removeEventListener("blur", closeMenu);
      window.removeEventListener("keydown", onEsc, true);
      ro?.disconnect();
    });
  });

  let dragStart: { x: number; y: number; ids: number[]; fired: boolean; collapseToId?: number } | null = null;
  let marqueeStart: { x: number; y: number; additive: boolean; baseIds: Set<number> } | null = null;
  let lastRangeOffset = -1;
  let lastRangeLimit = -1;

  createEffect(
    on(
      () => [props.tabId, props.dirNode] as const,
      () => {
        if (scroller) scroller.scrollTop = props.initialScrollTop;
        lastRangeOffset = -1;
        lastRangeLimit = -1;
        setAnchorNodeId(null);
        setCtxMenu(null);
      },
    ),
  );

  createEffect(
    on(
      () => [props.totalRows, props.sortField, props.sortAsc, props.filterText, rh()],
      () => {
        lastRangeOffset = -1;
        lastRangeLimit = -1;
      },
      { defer: true },
    ),
  );

  const handleScroll = () => {
    if (!scroller) return;
    if (ctxMenu()) setCtxMenu(null);
    props.onScrollTopChange(scroller.scrollTop);
    const h = scroller.clientHeight || 520;
    setViewportH(h);
    const pShift = parentShift();
    const effectiveTop = Math.max(0, scroller.scrollTop - pShift);
    const first = scrollTopToRow(effectiveTop, rh(), metrics(), props.totalRows);
    const visibleCount = Math.max(1, Math.ceil(h / rh()));
    const maxOffset = Math.max(0, props.totalRows - visibleCount);
    const maxScrollTop = Math.max(1, metrics().scrollHeight + pShift - h);
    // At the bottom of scaled spacers (>16M px), snap offset precisely so the final row is reachable.
    const isNearBottom = scroller.scrollTop >= maxScrollTop - 2;
    const offset = isNearBottom
      ? Math.max(0, props.totalRows - Math.min(256, visibleCount + 40))
      : Math.min(maxOffset, Math.max(0, first - 10));
    const limit = Math.min(256, visibleCount + 40);
    if (offset === lastRangeOffset && limit === lastRangeLimit) return;
    lastRangeOffset = offset;
    lastRangeLimit = limit;
    props.onRangeChange(offset, limit);
  };

  const scrollRowIntoView = (rowIdxInSlice: number) => {
    if (!scroller) return;
    const h = scroller.clientHeight || viewportH();
    const headerH = 28;
    const visibleH = Math.max(rh(), h - headerH);
    const absRow = props.startRow + rowIdxInSlice;
    const rowTopPx = (absRow * rh()) / Math.max(0.0001, metrics().scale) + (props.showParentRow ? rh() : 0);
    const rowBottomPx = rowTopPx + rh();
    if (rowTopPx < scroller.scrollTop) {
      scroller.scrollTop = Math.max(0, rowTopPx);
    } else if (rowBottomPx > scroller.scrollTop + visibleH) {
      scroller.scrollTop = Math.max(0, rowBottomPx - visibleH);
    }
  };

  const handleRowPointerDown = (e: PointerEvent, row: ViewportRow) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const list = props.rows;
    let nextIds: number[];
    let collapseToId: number | undefined;
    if (e.shiftKey && anchorNodeId() !== null) {
      const a = list.findIndex((r) => r.nodeId === anchorNodeId());
      const b = list.findIndex((r) => r.nodeId === row.nodeId);
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a < b ? [a, b] : [b, a];
        nextIds = list.slice(lo, hi + 1).map((r) => r.nodeId);
      } else {
        nextIds = [row.nodeId];
      }
    } else if (e.metaKey || e.ctrlKey) {
      const s = new Set(props.selectedIds);
      if (s.has(row.nodeId)) s.delete(row.nodeId);
      else s.add(row.nodeId);
      nextIds = Array.from(s);
      setAnchorNodeId(row.nodeId);
    } else if (props.selectedIds.has(row.nodeId)) {
      nextIds = Array.from(props.selectedIds);
      if (props.selectedIds.size > 1) collapseToId = row.nodeId;
      setAnchorNodeId(row.nodeId);
    } else {
      nextIds = [row.nodeId];
      setAnchorNodeId(row.nodeId);
    }
    props.onSelect(nextIds);
    dragStart = { x: e.clientX, y: e.clientY, ids: nextIds, fired: false, collapseToId };
  };

  const handleViewportPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || !scroller) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest(".vt-header")) return;
    const s = getUiScale();
    const rect = scroller.getBoundingClientRect();
    const localX = (e.clientX - rect.left) / s;
    const localY = (e.clientY - rect.top) / s;
    // Ignore pointer-downs on scrollbar gutters so scrollbar drags never start a marquee box.
    if (localX >= scroller.clientWidth || localY >= scroller.clientHeight) return;
    const x = localX + scroller.scrollLeft;
    const y = localY + scroller.scrollTop - 28;
    const additive = e.metaKey || e.ctrlKey || e.shiftKey;
    marqueeStart = { x, y, additive, baseIds: additive ? new Set(props.selectedIds) : new Set() };
    if (!additive) props.onSelect([]);
    setMarquee({ x, y, w: 0, h: 0 });
  };

  const handlePointerMove = (e: PointerEvent) => {
    if (dragStart && !dragStart.fired) {
      if (Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y) > 5) {
        dragStart.fired = true;
        props.onDragOut(dragStart.ids);
      }
      return;
    }
    if (marqueeStart && scroller) {
      const s = getUiScale();
      const rect = scroller.getBoundingClientRect();
      const cx = (e.clientX - rect.left) / s + scroller.scrollLeft;
      const cy = (e.clientY - rect.top) / s + scroller.scrollTop - 28;
      const x = Math.min(marqueeStart.x, cx);
      const y = Math.min(marqueeStart.y, cy);
      const w = Math.abs(cx - marqueeStart.x);
      const h = Math.abs(cy - marqueeStart.y);
      setMarquee({ x, y, w, h });

      const layerTop = layerOffsetY();
      const parentShift = props.showParentRow && props.startRow === 0 ? rh() : 0;
      const next = new Set(marqueeStart.baseIds);
      for (let i = 0; i < props.rows.length; i++) {
        const rowTop = layerTop + parentShift + i * rh();
        if (rowTop + rh() >= y && rowTop <= y + h) next.add(props.rows[i].nodeId);
      }
      props.onSelect(Array.from(next));
    }
  };

  const finishPointer = (isPointerUp: boolean) => {
    if (isPointerUp && dragStart && !dragStart.fired && dragStart.collapseToId !== undefined) {
      props.onSelect([dragStart.collapseToId]);
    }
    dragStart = null;
    marqueeStart = null;
    setMarquee(null);
  };

  const handleKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Backspace" && props.showParentRow) {
      e.preventDefault();
      props.onGoUp();
      return;
    }
    const list = props.rows;
    if (list.length === 0) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      props.onSelect(list.map((r) => r.nodeId));
      return;
    }
    const activeId = Array.from(props.selectedIds)[0];
    const idx = list.findIndex((r) => r.nodeId === activeId);
    const pageStep = Math.max(1, Math.floor((viewportH() - 28) / rh()));
    if (e.key === "ArrowDown" || e.key === "PageDown") {
      e.preventDefault();
      const step = e.key === "PageDown" ? pageStep : 1;
      const nextIdx = Math.min(list.length - 1, idx < 0 ? 0 : idx + step);
      const next = list[nextIdx];
      if (next) {
        props.onSelect([next.nodeId]);
        setAnchorNodeId(next.nodeId);
        scrollRowIntoView(nextIdx);
      }
    } else if (e.key === "ArrowUp" || e.key === "PageUp") {
      e.preventDefault();
      const step = e.key === "PageUp" ? pageStep : 1;
      const prevIdx = Math.max(0, idx < 0 ? 0 : idx - step);
      const prev = list[prevIdx];
      if (prev) {
        props.onSelect([prev.nodeId]);
        setAnchorNodeId(prev.nodeId);
        scrollRowIntoView(prevIdx);
      }
    } else if (e.key === "Home") {
      e.preventDefault();
      if (scroller) scroller.scrollTop = 0;
      props.onRangeChange(0, Math.min(256, Math.ceil(viewportH() / rh()) + 40));
      if (props.startRow === 0 && list[0]) {
        props.onSelect([list[0].nodeId]);
        setAnchorNodeId(list[0].nodeId);
      }
    } else if (e.key === "End") {
      e.preventDefault();
      if (scroller) scroller.scrollTop = metrics().scrollHeight;
      const visible = Math.max(1, Math.ceil(viewportH() / rh()));
      props.onRangeChange(Math.max(0, props.totalRows - visible), visible);
    } else if (e.key === "Enter" && idx >= 0) {
      e.preventDefault();
      props.onOpenRow(list[idx]);
    } else if (e.key === " " && idx >= 0) {
      e.preventDefault();
      const target = list[idx];
      if ((target.flags & FLAG_DIR) !== 0) props.onOpenRow(target);
      else props.onQuickLook(target);
    }
  };

  const sortIcon = (field: string) => (
    <span class={`vt-sort-icon ${props.sortField === field ? "active" : ""} ${props.sortAsc ? "asc" : "desc"}`} aria-hidden="true">
      <ChevronDownIcon size={11} />
    </span>
  );
  const sortCls = (field: string, extra = "") =>
    `${extra} ${props.sortField === field ? "sorted" : ""}`.trim();
  const ariaSort = (field: string): "ascending" | "descending" | "none" =>
    props.sortField === field ? (props.sortAsc ? "ascending" : "descending") : "none";
  const layerOffsetY = () => {
    if (props.startRow === 0) return 0;
    const pShift = parentShift();
    const m = metrics();
    if (m.scale <= 1) return props.startRow * rh() + pShift;
    const visiblePx = props.rows.length * rh();
    const totalScrollable = m.scrollHeight + pShift;
    const rawOffset = props.startRow * rh();
    // Anchor the final slice cleanly at the very bottom of the scaled spacer so the last row is always visible.
    if (props.startRow + props.rows.length >= props.totalRows) {
      return Math.max(0, totalScrollable - visiblePx);
    }
    return Math.max(pShift, Math.min(totalScrollable - visiblePx, rawOffset / m.scale + pShift));
  };
  const ratioNum = (row: ViewportRow) => {
    if (row.uncompressedSize === 0n) return null;
    return Math.min(100, (Number(row.compressedSize) / Number(row.uncompressedSize)) * 100);
  };

  return (
    <div
      class="table-pane"
      onPointerMove={handlePointerMove}
      onPointerUp={() => finishPointer(true)}
      onPointerLeave={() => finishPointer(false)}
      onPointerCancel={() => finishPointer(false)}
    >
      <div
        class="vt-viewport"
        ref={scroller}
        tabIndex={0}
        role="grid"
        aria-label={tr("Archive contents", "Содержимое архива")}
        onScroll={handleScroll}
        onPointerDown={handleViewportPointerDown}
        onDragStart={(e) => e.preventDefault()}
        onKeyDown={handleKeyDown}
      >
        <div class="vt-header" role="row">
          <For each={VT_COLUMNS}>
            {([field, en, ru, extra]) => (
              <button
                type="button"
                role="columnheader"
                aria-sort={ariaSort(field)}
                class={sortCls(field, extra)}
                onClick={() => props.onSort(field)}
              >
                {tr(en, ru)} {sortIcon(field)}
              </button>
            )}
          </For>
        </div>

        <Show
          when={props.rows.length > 0 || (props.showParentRow && !props.filterText)}
          fallback={
            <div class="vt-empty">
              <span>
                {props.filterText
                  ? tr(`No matches for "${props.filterText}"`, `По запросу «${props.filterText}» ничего не найдено`)
                  : tr("Folder is empty", "Папка пуста")}
              </span>
              <Show when={props.filterText}>
                <Button size="sm" onClick={() => props.onResetFilter()}>{tr("Clear Filter", "Сбросить фильтр")}</Button>
              </Show>
            </div>
          }
        >
          <div class="vt-canvas" style={{ height: `${metrics().scrollHeight + (props.showParentRow ? rh() : 0)}px` }}>
            <Show when={marquee()}>
              {(m) => (
                <div
                  class="vt-marquee"
                  style={{ left: `${m().x}px`, top: `${m().y}px`, width: `${m().w}px`, height: `${m().h}px` }}
                />
              )}
            </Show>
            <div class="vt-layer" style={{ transform: `translate3d(0, ${layerOffsetY()}px, 0)` }}>
              <Show when={props.showParentRow && props.startRow === 0}>
                <div
                  class="vt-row vt-row--parent"
                  role="row"
                  onPointerDown={(e) => e.stopPropagation()}
                  onDblClick={() => props.onGoUp()}
                >
                  <div class="vt-name" role="gridcell">
                    <SystemFileIcon name=".." isDir isParent size={17} />
                    <span class="vt-name-text vt-name-text--dir">..</span>
                  </div>
                  <div class="vt-num" role="gridcell" />
                  <div class="vt-num col-pack" role="gridcell" />
                  <div class="vt-num col-pack" role="gridcell" />
                  <div class="vt-cell-text col-type" role="gridcell">{tr("File folder", "Папка с файлами")}</div>
                  <div class="vt-cell-date" role="gridcell" />
                  <div class="vt-cell-text col-extra" role="gridcell" />
                  <div class="vt-num col-extra" role="gridcell" />
                </div>
              </Show>
              <For each={props.rows}>
                {(row) => {
                  const isDir = () => (row.flags & FLAG_DIR) !== 0;
                  const isSymlink = () => (row.flags & FLAG_SYMLINK) !== 0;
                  const isSelected = createMemo(() => props.selectedIds.has(row.nodeId));
                  const r = () => ratioNum(row);
                  return (
                    <div
                      role="row"
                      aria-selected={isSelected()}
                      class={`vt-row ${isSelected() ? "selected" : ""}`}
                      onPointerDown={(e) => handleRowPointerDown(e, row)}
                      onDblClick={() => props.onOpenRow(row)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        if (!props.selectedIds.has(row.nodeId)) {
                          props.onSelect([row.nodeId]);
                          setAnchorNodeId(row.nodeId);
                        }
                        const s = getUiScale();
                        setCtxMenu({ x: Math.max(8, e.clientX / s), y: Math.max(8, e.clientY / s), row });
                      }}
                    >
                      <div class="vt-name" role="gridcell">
                        <Show
                          when={!isSymlink()}
                          fallback={<span class="vt-icon-file"><LinkIcon size={14} /></span>}
                        >
                          <SystemFileIcon name={row.name} isDir={isDir()} size={17} />
                        </Show>
                        <span class={`vt-name-text ${isDir() ? "vt-name-text--dir" : ""}`}>{row.name}</span>
                        <Show when={(row.flags & FLAG_ENCRYPTED) !== 0}>
                          <span style={{ color: "var(--accent-primary)", display: "inline-flex" }} title={tr("Encrypted", "Зашифровано")}>
                            <LockIcon size={12} />
                          </span>
                        </Show>
                      </div>
                      <div class="vt-num" role="gridcell">
                        {row.uncompressedSize > 0n ? formatBytes(row.uncompressedSize) : isDir() ? "" : "0 B"}
                      </div>
                      <div class="vt-num col-pack" role="gridcell">
                        {row.compressedSize > 0n ? formatBytes(row.compressedSize) : isDir() ? "" : "0 B"}
                      </div>
                      <div class="vt-num col-pack" role="gridcell">
                        <Show when={r() !== null && (!isDir() || row.uncompressedSize > 0n)} fallback="">
                          <div class="ratio-cell">
                            <span>{r()!.toFixed(0)}%</span>
                            <div class="ratio-bar-track">
                              <div class="ratio-bar-fill" style={{ transform: `scaleX(${Math.max(0.04, r()! / 100)})` }} />
                            </div>
                          </div>
                        </Show>
                      </div>
                      <div class="vt-cell-text col-type" role="gridcell" title={describeFileType(row.name, isDir(), isSymlink(), row.childCount)}>
                        {describeFileType(row.name, isDir(), isSymlink(), row.childCount)}
                      </div>
                      <div class="vt-cell-date" role="gridcell">{formatDateTime(row.mtimeUnixSec)}</div>
                      <div class="vt-cell-text col-extra" role="gridcell">{isDir() ? "" : methodLabel(row.methodCode)}</div>
                      <div class="vt-num vt-num--mono col-extra" role="gridcell">
                        {row.crc32 ? row.crc32.toString(16).toUpperCase().padStart(8, "0") : ""}
                      </div>
                    </div>
                  );
                }}
              </For>
            </div>
          </div>
        </Show>
      </div>

      <Show when={ctxMenu()}>
        {(m) => {
          const isDir = () => (m().row.flags & FLAG_DIR) !== 0;
          return (
            <Portal>
              <div
                ref={ctxMenuRef}
                class="ui-popover"
                role="menu"
                style={{ left: `${m().x}px`, top: `${m().y}px` }}
                onMouseDown={(e) => e.stopPropagation()}
              >
                <button
                  type="button"
                  role="menuitem"
                  class="ui-menu-item"
                  onClick={() => {
                    const r = m().row;
                    setCtxMenu(null);
                    props.onOpenRow(r);
                  }}
                >
                  <span>{isDir() ? tr("Open Folder", "Открыть папку") : tr("Quick Look", "Быстрый просмотр")}</span>
                  <Kbd>{isDir() ? "Enter" : "Space"}</Kbd>
                </button>
                <Show when={props.onExtractSelection}>
                  <button
                    type="button"
                    role="menuitem"
                    class="ui-menu-item"
                    onClick={() => {
                      setCtxMenu(null);
                      props.onExtractSelection?.();
                    }}
                  >
                    <span>{tr("Extract Selected…", "Извлечь выделенное…")}</span>
                    <Kbd>{modKey("E")}</Kbd>
                  </button>
                </Show>
                <Show when={!isDir() && props.onLiveEditSelection}>
                  <button
                    type="button"
                    role="menuitem"
                    class="ui-menu-item"
                    onClick={() => {
                      setCtxMenu(null);
                      props.onLiveEditSelection?.();
                    }}
                  >
                    <span>{tr("Live Edit Externally", "Правка во внешнем редакторе")}</span>
                    <Kbd>F4</Kbd>
                  </button>
                </Show>
                <div class="ui-menu-sep" role="separator" />
                <button
                  type="button"
                  role="menuitem"
                  class="ui-menu-item"
                  onClick={() => {
                    void navigator.clipboard?.writeText(m().row.name);
                    setCtxMenu(null);
                  }}
                >
                  <span>{tr("Copy Name", "Копировать имя")}</span>
                </button>
                <Show when={!isDir() && m().row.crc32 !== 0}>
                  <button
                    type="button"
                    role="menuitem"
                    class="ui-menu-item"
                    onClick={() => {
                      const hex = m().row.crc32.toString(16).toUpperCase().padStart(8, "0");
                      void navigator.clipboard?.writeText(hex);
                      setCtxMenu(null);
                    }}
                  >
                    <span>{tr("Copy CRC32", "Копировать CRC32")}</span>
                  </button>
                </Show>
              </div>
            </Portal>
          );
        }}
      </Show>
    </div>
  );
}
