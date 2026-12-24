import { useEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, Copy, Folder, Terminal, TriangleAlert } from "lucide-react";
import { type Row, rowAt, rowCount } from "../console";
import { toast, useStore } from "../store";
import { usePrefs } from "../prefs";

export function Console() {
  const log = useStore((s) => s.log);
  const active = useStore((s) => s.s!.run.active);
  const error = useStore((s) => s.s!.run.resultError);
  const count = rowCount(log.lines, log.pending);
  const scroller = useRef<HTMLDivElement>(null);
  const [follow, setFollow] = useState(true);
  const wrap = usePrefs((p) => p.consoleWrap);

  const virtual = useVirtualizer({
    count,
    getScrollElement: () => scroller.current,
    estimateSize: () => 22,
    overscan: 20,
  });

  // Follow the tail while the view is at the bottom, like a terminal.
  useEffect(() => {
    if (follow && count > 0) virtual.scrollToIndex(count - 1, { align: "end" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [count, follow, log.pending]);

  if (count === 0) {
    return (
      <div className="empty">
        <Terminal size={26} />
        <strong>{active ? "Waiting for Robot Framework…" : error ? "No output" : "No output yet"}</strong>
        <span>
          {active ? "The console fills in as tests run." : (error ?? "Run tests to see Robot's console here.")}
        </span>
      </div>
    );
  }

  return (
    <>
      <div
        className={`console ${wrap ? "wrap" : ""}`}
        ref={scroller}
        onScroll={(event) => {
          const el = event.currentTarget;
          setFollow(el.scrollHeight - el.scrollTop - el.clientHeight < 24);
        }}
      >
        <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
          {virtual.getVirtualItems().map((item) => (
            <div
              key={item.key}
              data-index={item.index}
              ref={virtual.measureElement}
              style={{ position: "absolute", top: 0, left: 0, right: 0, transform: `translateY(${item.start}px)` }}
            >
              <ConsoleRow row={rowAt(log.lines, log.pending, item.index)} />
            </div>
          ))}
        </div>
      </div>
      <div className="floating">
        {!follow && (
          <button className="btn primary sm" onClick={() => setFollow(true)}>
            <ArrowDown size={13} /> Latest
          </button>
        )}
        <button
          className="btn sm"
          title="Copy the console"
          onClick={() => {
            const text = log.lines.map(([, line]) => line).join("\n");
            void navigator.clipboard.writeText(text).then(() => toast("Console copied to the clipboard"));
          }}
        >
          <Copy size={13} />
        </button>
      </div>
    </>
  );
}

function ConsoleRow({ row }: { row: Row }) {
  switch (row.kind) {
    case "rule":
      return (
        <div className="cl">
          <div className={`rule ${row.heavy ? "heavy" : ""}`} />
        </div>
      );
    case "stats":
      return (
        <div className="cl stats">
          <span style={{ color: "var(--muted)" }}>{row.total} tests</span>
          <span className="badge role-pass" style={{ minWidth: 0 }}>
            {row.passed} passed
          </span>
          <span className={`badge ${row.failed ? "role-fail" : "role-idle"}`} style={{ minWidth: 0 }}>
            {row.failed} failed
          </span>
          {row.skipped > 0 && (
            <span className="badge role-skip" style={{ minWidth: 0 }}>
              {row.skipped} skipped
            </span>
          )}
        </div>
      );
    case "artifact":
      return (
        <div className="cl">
          <span className="art-label">{row.label}</span>
          <span style={{ color: "var(--accent)", overflow: "hidden", textOverflow: "ellipsis" }} title={row.path}>
            {row.path}
          </span>
        </div>
      );
    case "status":
      return (
        <div className={`cl role-${row.role}`}>
          {row.suite ? (
            <>
              <span style={{ color: "var(--subtle)" }}>Suite</span>
              <span className="name" style={{ fontWeight: 600 }}>
                {row.name}
              </span>
            </>
          ) : (
            <>
              <span className="dot sm role-dot" />
              <span className="name">
                {row.name}
                {row.doc && <span className="doc"> :: {row.doc}</span>}
              </span>
            </>
          )}
          <span className="badge">{row.role.toUpperCase()}</span>
        </div>
      );
    case "suite":
      return (
        <div className="cl suite">
          <Folder size={13} />
          <span className="name">
            {row.name}
            {row.doc && <span className="doc"> :: {row.doc}</span>}
          </span>
        </div>
      );
    case "running":
      return (
        <div className="cl running">
          <span className="dot sm pulse" style={{ background: "var(--accent)" }} />
          <span className="name">{row.name}</span>
          {[...row.markers].map((m, i) => (
            <span
              key={i}
              className={`dot sm role-dot ${m === "F" ? "role-fail" : m === "S" ? "role-skip" : "role-pass"}`}
            />
          ))}
          <span className="badge role-running">RUN</span>
        </div>
      );
    case "message":
      return <div className={`cl message role-${row.role}`}>{row.text}</div>;
    case "stderr":
      return (
        <div className="cl stderr">
          <TriangleAlert size={12} style={{ flex: "none" }} />
          {row.text}
        </div>
      );
    default:
      return <div className="cl text">{row.text || " "}</div>;
  }
}
