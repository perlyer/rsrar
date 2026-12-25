import { render } from "solid-js/web";
import { ExplorerShell } from "./features/explorer/ExplorerShell";
import "./styles/primitives.css";
import "./styles/semantics.css";
import "./styles/components.css";
import "./styles/explorer.css";

const root = document.getElementById("root");
if (root) {
  render(() => <ExplorerShell />, root);
}
