import { useRef, useState } from "react";
import { Bell, BellDot, CircleAlert, Info, TriangleAlert } from "lucide-react";
import { ago, clearNotifications, clock, markNotificationsSeen, plural, useStore } from "../store";
import { Menu } from "./Workspace";

/** The title bar's bell: every message this window showed (run notices,
 * errors) and the warnings from reading the test files, in one scrolling
 * panel. The bell shows what is waiting: red for an unseen error, the accent
 * for unseen messages, amber when only file warnings are there. */
export function NotificationCenter() {
  const [open, setOpen] = useState(false);
  // What was unseen when the panel opened stays marked until it closes.
  const [seenAtOpen, setSeenAtOpen] = useState(0);
  const anchor = useRef<HTMLButtonElement>(null);
  const notifications = useStore((s) => s.notifications);
  const seen = useStore((s) => s.notificationsSeen);
  const project = useStore((s) => s.project);
  const warnings = project?.warnings ?? [];

  const unseen = notifications.filter((n) => n.id > seen);
  const unseenError = unseen.some((n) => n.error);
  const tone = unseenError ? "error" : unseen.length > 0 ? "info" : warnings.length > 0 ? "warn" : "";
  const summary = [
    unseen.length > 0 && `${plural(unseen.length, "new message")}${unseenError ? ", with errors" : ""}`,
    warnings.length > 0 && plural(warnings.length, "test file warning"),
  ].filter(Boolean);
  const label = `Notifications${summary.length ? `: ${summary.join(", ")}` : ""}`;

  const close = () => {
    markNotificationsSeen();
    setOpen(false);
  };
  const toggle = () => {
    if (open) return close();
    setSeenAtOpen(seen);
    markNotificationsSeen();
    setOpen(true);
  };

  const newestFirst = [...notifications].reverse();
  return (
    <>
      <button
        ref={anchor}
        className={`icon-btn notif-btn ${tone} ${open ? "on" : ""}`}
        title={label}
        aria-label={label}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={toggle}
      >
        {unseen.length > 0 ? <BellDot size={16} /> : <Bell size={16} />}
        {unseen.length > 0 ? (
          <span className="notif-count">{unseen.length > 99 ? "99+" : unseen.length}</span>
        ) : (
          warnings.length > 0 && <span className="notif-dot" />
        )}
      </button>
      {open && (
        <Menu anchor={anchor} onClose={close}>
          <div className="notif-panel" role="dialog" aria-label="Notifications">
            <div className="notif-head">
              <span className="menu-label">Notifications</span>
              <button disabled={notifications.length === 0} onClick={clearNotifications}>
                Clear
              </button>
            </div>
            <div className="notif-body">
              {newestFirst.length === 0 && <div className="menu-note notif-empty">No messages yet.</div>}
              {newestFirst.map((n) => (
                <div key={n.id} className={`notif-item ${n.error ? "error" : ""} ${n.id > seenAtOpen ? "unseen" : ""}`}>
                  {n.error ? <CircleAlert size={14} /> : <Info size={14} />}
                  <span className="text">{n.text}</span>
                  <time dateTime={new Date(n.at).toISOString()} title={clock(n.at, true)}>
                    {ago(n.at)}
                  </time>
                </div>
              ))}
              {warnings.length > 0 && (
                <details className="notif-warnings" open={notifications.length === 0}>
                  <summary>
                    <TriangleAlert size={14} />
                    {plural(warnings.length, "test file warning")}
                  </summary>
                  <p className="notif-hint">
                    Found while reading the test files: each names a file and line, and what RobotRun could not work out
                    there, such as a test it cannot pick out on its own.
                  </p>
                  <ul>
                    {warnings.map((warning, index) => (
                      <li key={index} title={warning}>
                        {relative(warning, project?.root)}
                      </li>
                    ))}
                  </ul>
                </details>
              )}
            </div>
          </div>
        </Menu>
      )}
    </>
  );
}

/** A warning's path from the suite's folder: `/work/suite/a.robot:9: …` →
 * `a.robot:9: …`. */
function relative(warning: string, root: string | undefined) {
  if (!root) return warning;
  for (const separator of ["/", "\\"]) {
    const prefix = root.endsWith(separator) ? root : root + separator;
    if (warning.startsWith(prefix)) return warning.slice(prefix.length);
  }
  return warning;
}
