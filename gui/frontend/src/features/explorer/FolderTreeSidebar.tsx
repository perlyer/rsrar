import { For, Show, createEffect, createMemo, createSignal, on } from "solid-js";
import type { FolderTreeNode } from "../../ipc/client";
import { tr } from "../../stores/i18n";
import { SystemFileIcon } from "../../ui/SystemFileIcon";
import { ChevronRightIcon } from "../../ui/icons";

export interface FolderTreeSidebarProps {
  nodes: FolderTreeNode[];
  activeDir: number;
  archiveName: string;
  onSelectDir: (nodeId: number) => void;
}

interface IndentedNode {
  node_id: number;
  name: string;
  depth: number;
  hasChildren: boolean;
}

export function FolderTreeSidebar(props: FolderTreeSidebarProps) {
  const [collapsed, setCollapsed] = createSignal<Set<number>>(new Set());

  createEffect(
    on(
      () => props.archiveName,
      () => setCollapsed(new Set<number>()),
      { defer: true },
    ),
  );

  const toggleCollapse = (e: MouseEvent, nodeId: number) => {
    e.stopPropagation();
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(nodeId)) next.delete(nodeId);
      else next.add(nodeId);
      return next;
    });
  };

  const indented = createMemo<IndentedNode[]>(() => {
    const byParent = new Map<number, FolderTreeNode[]>();
    for (const n of props.nodes) {
      if (n.node_id === 0) continue;
      const pid = n.parent_id ?? 0;
      const list = byParent.get(pid);
      if (list) list.push(n);
      else byParent.set(pid, [n]);
    }
    for (const list of byParent.values()) {
      list.sort((a, b) => a.name.localeCompare(b.name));
    }

    const hidden = collapsed();
    const out: IndentedNode[] = [];
    const walk = (parentId: number, depth: number) => {
      if (depth > 24 || out.length >= 2500) return;
      const children = byParent.get(parentId);
      if (!children) return;
      for (const c of children) {
        const hasChildren = (byParent.get(c.node_id)?.length ?? 0) > 0;
        out.push({ node_id: c.node_id, name: c.name, depth, hasChildren });
        if (hasChildren && !hidden.has(c.node_id)) {
          walk(c.node_id, depth + 1);
        }
      }
    };
    walk(0, 1);
    return out;
  });

  return (
    <aside class="sidebar" aria-label={tr("Folder tree", "Дерево каталогов")}>
      <button
        type="button"
        class={`tree-row ${props.activeDir === 0 ? "active" : ""}`}
        style={{ "padding-left": "8px" }}
        onClick={() => props.onSelectDir(0)}
      >
        <span class="tree-disclosure-spacer" aria-hidden="true" />
        <span class="vt-icon-archive">
          <SystemFileIcon name={props.archiveName} size={15} />
        </span>
        <span class="tree-name">{props.archiveName}</span>
      </button>
      <For each={indented()}>
        {(n) => {
          const isOpen = () => !collapsed().has(n.node_id);
          return (
            <div
              role="button"
              tabIndex={0}
              class={`tree-row ${props.activeDir === n.node_id ? "active" : ""}`}
              style={{ "padding-left": `${Math.min(120, 6 + n.depth * 13)}px` }}
              onClick={() => props.onSelectDir(n.node_id)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  props.onSelectDir(n.node_id);
                }
              }}
            >
              <Show
                when={n.hasChildren}
                fallback={<span class="tree-disclosure-spacer" aria-hidden="true" />}
              >
                <button
                  type="button"
                  class="tree-disclosure"
                  aria-label={isOpen() ? tr("Collapse folder", "Свернуть папку") : tr("Expand folder", "Развернуть папку")}
                  aria-expanded={isOpen()}
                  onClick={(e) => toggleCollapse(e, n.node_id)}
                >
                  <span class={`tree-chev ${isOpen() ? "open" : ""}`}>
                    <ChevronRightIcon size={10} />
                  </span>
                </button>
              </Show>
              <span class="vt-icon-dir">
                <SystemFileIcon name={n.name} isDir size={15} />
              </span>
              <span class="tree-name">{n.name}</span>
            </div>
          );
        }}
      </For>
    </aside>
  );
}
