import { create } from "zustand";

/** Which build of RobotRun serves this UI (`/api/build`): its version and
 * whether it is a release or a development build of a checkout. */
export type BuildInfo = {
  version: string;
  /** `0.2.0`, or `0.2.0-dev+1411dd7` for a development build. */
  label: string;
  channel: "release" | "dev";
  commit: string;
};

export const useBuild = create<BuildInfo | null>(() => null);

export function appName(build: BuildInfo | null) {
  return build?.channel === "dev" ? "RobotRun Dev" : "RobotRun";
}

/** Ask the server once; a development build also gets its own favicon, so
 * its browser tab is told apart from a release's. */
export async function loadBuild() {
  try {
    const response = await fetch("/api/build");
    if (!response.ok) return;
    const build = (await response.json()) as BuildInfo;
    useBuild.setState(build, true);
    if (build.channel === "dev") {
      document.querySelector<HTMLLinkElement>("link[rel='icon']")?.setAttribute("href", "/robotrun-dev.svg");
    }
  } catch {
    // An older server has no /api/build: show no version.
  }
}
