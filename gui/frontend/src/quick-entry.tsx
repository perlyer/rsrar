import { render } from "solid-js/web";
import { QuickProgressMini } from "./features/queue/QuickProgressMini";
import "./styles/mini.css";

const root = document.getElementById("root");
if (root) {
  render(() => <QuickProgressMini />, root);
}
