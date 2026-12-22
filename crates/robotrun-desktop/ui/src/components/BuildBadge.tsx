import { useBuild } from "../build";

/** The running version, with a `DEV` badge on a development build; with
 * `channel`, a release says so too. */
export function BuildBadge({ channel = false }: { channel?: boolean }) {
  const build = useBuild();
  if (!build) return null;
  const dev = build.channel === "dev";
  const title = dev
    ? `Development build ${build.label}${build.commit ? `\nCommit ${build.commit}` : ""}`
    : `RobotRun ${build.label} (release)`;
  return (
    <span className="build-badge" title={title}>
      {dev ? <span className="chip dev">DEV</span> : channel && <span className="chip release">RELEASE</span>}
      <span className="build-version mono">v{build.label}</span>
    </span>
  );
}
