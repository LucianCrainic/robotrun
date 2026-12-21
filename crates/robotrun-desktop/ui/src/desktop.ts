import { invoke, isTauri } from "@tauri-apps/api/core";

export function isDesktopApp() {
  return isTauri();
}

export function fullscreenState() {
  return isTauri() ? invoke<boolean>("fullscreen_state") : Promise.resolve(!!document.fullscreenElement);
}

export function setFullscreen(fullscreen: boolean) {
  if (isTauri()) return invoke<void>("set_fullscreen", { fullscreen });
  if (fullscreen) return document.documentElement.requestFullscreen();
  return document.fullscreenElement ? document.exitFullscreen() : Promise.resolve();
}

export function onFullscreenChange(handler: () => void) {
  if (isTauri()) return Promise.resolve(() => {});
  document.addEventListener("fullscreenchange", handler);
  return Promise.resolve(() => document.removeEventListener("fullscreenchange", handler));
}

export function openReport(id: string) {
  return invoke<void>("open_report", { id });
}
