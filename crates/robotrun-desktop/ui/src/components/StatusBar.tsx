import { Wifi } from "lucide-react";
import { BuildBadge } from "./BuildBadge";

/** The build on the left, the connection on the right. Messages and
 * warnings live in the title bar's notification center. */
export function StatusBar() {
  return (
    <div className="statusbar">
      <BuildBadge channel />
      <div className="spacer" />
      <span title="Connected to the RobotRun core" aria-label="Connected to the RobotRun core" className="status-link">
        <Wifi size={12} />
      </span>
    </div>
  );
}
