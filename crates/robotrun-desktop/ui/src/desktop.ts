// What the desktop app's window does natively (src/main.rs). Its webview
// (WebKitGTK on Linux) can crash the app on the Fullscreen API, and it opens
// no new tab for a `target="_blank"` link, so there full screen and a run's
// log and report go through Tauri commands. In a browser (robotrun-web) the
// web APIs and the link itself do the same.
import { type MouseEvent, useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { toast } from "./store";

async function fullscreenState(): Promise<boolean> {
  return isTauri() ? invoke<boolean>("fullscreen_state") : !!document.fullscreenElement;
}

async function setFullscreen(fullscreen: boolean): Promise<void> {
  if (isTauri()) return invoke("set_fullscreen", { fullscreen });
  if (fullscreen) await document.documentElement.requestFullscreen();
  else if (document.fullscreenElement) await document.exitFullscreen();
}

/** Enters or leaves full screen. */
export async function toggleFullscreen() {
  try {
    await setFullscreen(!(await fullscreenState()));
  } catch (error) {
    toast(`Could not change full screen: ${errorText(error)}`, true);
  }
}

/** Whether the window is full screen, however it got there (the button, the
 * browser's Escape, the window manager). */
export function useFullscreen(): boolean {
  const [fullscreen, setShown] = useState(false);
  useEffect(() => {
    let active = true;
    const sync = () => {
      fullscreenState()
        .then((value) => active && setShown(value))
        .catch(() => {});
    };
    const stop = onFullscreenChange(sync);
    sync();
    return () => {
      active = false;
      stop();
    };
  }, []);
  return fullscreen;
}

/** Whether this page is the desktop app's window (not a browser tab). */
export function inDesktopApp() {
  return isTauri();
}

/** The interface size, in percent: the desktop app zooms its webview as a
 * browser's zoom does; a browser tab scales the page with CSS. */
export async function setInterfaceScale(percent: number): Promise<void> {
  const root = document.documentElement;
  if (isTauri()) {
    root.style.removeProperty("zoom");
    return invoke("set_zoom", { scale: percent / 100 });
  }
  if (percent === 100) root.style.removeProperty("zoom");
  else root.style.setProperty("zoom", String(percent / 100));
}

/** Calls `handler` when the window may have entered or left full screen:
 * the browser says so; the desktop app's window only resizes. */
function onFullscreenChange(handler: () => void): () => void {
  const target: EventTarget = isTauri() ? window : document;
  const event = isTauri() ? "resize" : "fullscreenchange";
  target.addEventListener(event, handler);
  return () => target.removeEventListener(event, handler);
}

/** The click handler of a link to a run's log or report: in the desktop app
 * it opens the page in the default browser instead. */
export function openArtifact(event: MouseEvent, id: string, file: "log.html" | "report.html") {
  if (!isTauri()) return;
  event.preventDefault();
  invoke("open_artifact", { id, file }).catch((error: unknown) => toast(`Could not open ${file}: ${errorText(error)}`, true));
}

export function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}
