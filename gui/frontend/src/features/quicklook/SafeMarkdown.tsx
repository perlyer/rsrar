import { For } from "solid-js";

/** Pure-TSX safe Markdown renderer (never uses innerHTML on untrusted input). */
export function SafeMarkdown(props: { text: string }) {
  const blocks = () => {
    const lines = props.text.split(/\r?\n/);
    const out: Array<{ kind: "h" | "code" | "li" | "p"; level?: number; text: string }> = [];
    let inCode = false;
    let codeBuf: string[] = [];
    for (const line of lines) {
      if (line.trimStart().startsWith("```")) {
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
      if (line.startsWith("### ")) out.push({ kind: "h", level: 3, text: line.slice(4) });
      else if (line.startsWith("## ")) out.push({ kind: "h", level: 2, text: line.slice(3) });
      else if (line.startsWith("# ")) out.push({ kind: "h", level: 1, text: line.slice(2) });
      else if (/^[-*]\s+/.test(line)) out.push({ kind: "li", text: line.replace(/^[-*]\s+/, "") });
      else if (line.trim().length > 0) out.push({ kind: "p", text: line });
    }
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
        if (b.kind === "li") return <ul><li>{renderInline(b.text)}</li></ul>;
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
          return (
            <a href={m[2]} target="_blank" rel="noopener noreferrer" style={{ color: "var(--accent-primary)" }}>
              {m[1]}
            </a>
          );
        }
        return seg;
      }}
    </For>
  );
}
