import { For } from "solid-js";
import { appOpenUrl, isTauri } from "../../ipc/client";

type MdBlock =
  | { kind: "h"; level: 1 | 2 | 3; text: string }
  | { kind: "code"; text: string }
  | { kind: "ul"; items: string[] }
  | { kind: "p"; text: string };

/** Pure-TSX safe Markdown renderer (never uses innerHTML on untrusted input). */
export function SafeMarkdown(props: { text: string }) {
  const blocks = (): MdBlock[] => {
    const lines = props.text.split(/\r?\n/);
    const out: MdBlock[] = [];
    let inCode = false;
    let codeBuf: string[] = [];
    let listBuf: string[] = [];
    const flushList = () => {
      if (listBuf.length > 0) {
        out.push({ kind: "ul", items: listBuf });
        listBuf = [];
      }
    };
    for (const line of lines) {
      if (line.trimStart().startsWith("```")) {
        flushList();
        if (inCode) {
          out.push({ kind: "code", text: codeBuf.join("\n") });
          codeBuf = [];
          inCode = false;
        } else {
          inCode = true;
        }
        continue;
      }
      if (inCode) {
        codeBuf.push(line);
        continue;
      }
      if (/^[-*]\s+/.test(line)) {
        listBuf.push(line.replace(/^[-*]\s+/, ""));
        continue;
      }
      flushList();
      if (line.startsWith("### ")) out.push({ kind: "h", level: 3, text: line.slice(4) });
      else if (line.startsWith("## ")) out.push({ kind: "h", level: 2, text: line.slice(3) });
      else if (line.startsWith("# ")) out.push({ kind: "h", level: 1, text: line.slice(2) });
      else if (line.trim().length > 0) out.push({ kind: "p", text: line });
    }
    flushList();
    if (inCode && codeBuf.length > 0) out.push({ kind: "code", text: codeBuf.join("\n") });
    return out;
  };

  return (
    <For each={blocks()}>
      {(b) => {
        if (b.kind === "code") return <pre class="code-block">{b.text}</pre>;
        if (b.kind === "h" && b.level === 1) return <h1>{b.text}</h1>;
        if (b.kind === "h" && b.level === 2) return <h2>{b.text}</h2>;
        if (b.kind === "h") return <h3>{b.text}</h3>;
        if (b.kind === "ul") {
          return (
            <ul>
              <For each={b.items}>{(item) => <li>{renderInline(item)}</li>}</For>
            </ul>
          );
        }
        return <p>{renderInline(b.text)}</p>;
      }}
    </For>
  );
}

function renderInline(line: string) {
  const parts = line.split(/(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\(https?:\/\/[^)]+\))/g);
  return (
    <For each={parts}>
      {(seg) => {
        if (seg.startsWith("`") && seg.endsWith("`")) return <code>{seg.slice(1, -1)}</code>;
        if (seg.startsWith("**") && seg.endsWith("**")) return <strong>{seg.slice(2, -2)}</strong>;
        const m = /^\[([^\]]+)\]\((https?:\/\/[^)]+)\)$/.exec(seg);
        if (m) {
          const href = m[2];
          return (
            <a
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              style={{ color: "var(--accent-primary)" }}
              onClick={(e) => {
                if (isTauri()) {
                  e.preventDefault();
                  void appOpenUrl(href);
                }
              }}
            >
              {m[1]}
            </a>
          );
        }
        return seg;
      }}
    </For>
  );
}
