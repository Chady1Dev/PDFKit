import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import "pdfjs-dist/web/pdf_viewer.css";

// Block browser reload shortcuts (F5, Ctrl+R, Command+R, Ctrl+F5) and native browser zoom shortcuts app-wide
window.addEventListener(
  "keydown",
  (e: KeyboardEvent) => {
    if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && (e.key === "r" || e.key === "R"))) {
      e.preventDefault();
    }
    if ((e.ctrlKey || e.metaKey) && (e.key === "+" || e.key === "-" || e.key === "=" || e.key === "0")) {
      e.preventDefault();
    }
  },
  { capture: true, passive: false }
);

// Block WebView2 native Ctrl+Wheel browser zoom globally without stopping propagation to editor handlers
window.addEventListener(
  "wheel",
  (e: WheelEvent) => {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
    }
  },
  { capture: true, passive: false }
);

const app = mount(App, {
  target: document.getElementById("app")!,
});

export default app;
