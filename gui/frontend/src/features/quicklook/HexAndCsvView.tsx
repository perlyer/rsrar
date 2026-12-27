import { For } from "solid-js";

export function parseCsv(text: string, delim: string): string[][] {
  return text
    .split(/\r?\n/)
    .filter((l) => l.length > 0)
    .slice(0, 205)
    .map((line) => {
      const cols: string[] = [];
      let cur = "";
      let quoted = false;
      for (let i = 0; i < line.length; i++) {
        const ch = line[i];
        if (quoted && ch === '"' && line[i + 1] === '"') {
          cur += '"';
          i += 1;
        } else if (ch === '"') quoted = !quoted;
        else if (ch === delim && !quoted) {
          cols.push(cur);
          cur = "";
        } else cur += ch;
      }
      cols.push(cur);
      return cols;
    });
}

export function formatHexDump(bytes: Uint8Array): string {
  const lines: string[] = [];
  for (let i = 0; i < bytes.length; i += 16) {
    const slice = bytes.subarray(i, i + 16);
    const hex = Array.from(slice).map((b) => b.toString(16).padStart(2, "0")).join(" ").padEnd(47, " ");
    const ascii = Array.from(slice).map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : ".")).join("");
    lines.push(`${i.toString(16).padStart(8, "0")}  ${hex}  |${ascii}|`);
  }
  return lines.join("\n");
}

export function CsvTableView(props: { rows: string[][] }) {
  return (
    <table class="csv-table">
      <thead>
        <tr><For each={props.rows[0] ?? []}>{(h) => <th>{h}</th>}</For></tr>
      </thead>
      <tbody>
        <For each={props.rows.slice(1, 201)}>
          {(r) => <tr><For each={r}>{(cell) => <td>{cell}</td>}</For></tr>}
        </For>
      </tbody>
    </table>
  );
}
