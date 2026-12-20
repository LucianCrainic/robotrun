import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./app.css";
import "./fonts.css";
import { App } from "./App";
import { connect } from "./store";
import { applyInitialTheme } from "./prefs";

// Linux gets bundled fonts (fonts.css): its system fonts are wider than the
// ones the layout is drawn with.
document.documentElement.dataset.platform = /Mac|iPhone|iPad/.test(navigator.platform)
  ? "mac"
  : /Linux|X11/.test(navigator.platform || navigator.userAgent)
    ? "linux"
    : "other";

applyInitialTheme();

connect();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
