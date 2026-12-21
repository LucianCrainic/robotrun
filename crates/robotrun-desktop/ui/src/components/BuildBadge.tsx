import { useBuild } from "../build";

/** The running version, and a `DEV` badge on a development build. */
export function BuildBadge() {
  const build = useBuild();
  if (!build) return null;
  const dev = build.channel === "dev";
  const title = dev
    ? `Development build ${build.label}${build.commit ? `\nCommit ${build.commit}` : ""}`
    : `RobotRun ${build.label}`;
  return (
    <span className="build-badge" title={title}>
      {dev && <span className="chip dev">DEV</span>}
      <span className="build-version mono">v{build.label}</span>
    </span>
  );
}
