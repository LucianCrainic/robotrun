import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  CircleCheck,
  CircleX,
  Clock,
  ExternalLink,
  FileText,
  GitMerge,
  History as HistoryIcon,
  ListChecks,
  Maximize2,
  Minimize2,
  PanelBottom,
  PanelBottomOpen,
  Pin,
  RefreshCw,
  ScrollText,
  Square,
  Terminal,
  Trash2,
  Undo2,
  X,
  Info,
  Radio,
} from "lucide-react";
import type { HistoryEntry, TestResultView } from "../protocol";
import { artifactUrl, canResetResults, countRoles } from "../derive";
import { openArtifact } from "../desktop";
import {
  ago,
  command,
  duration,
  groupRole,
  plural,
  revealTest,
  reviewRun,
  send,
  setView,
  type Tab,
  testRole,
  timestamp,
  useStore,
} from "../store";
import { Console } from "./Console";
import { setPrefs, usePrefs } from "../prefs";
import { keyLabel } from "../keys";

export function Tabs() {
  const tab = useStore((s) => s.tab);
  const pane = usePrefs((p) => p.pane);
  const s = useStore((s) => s.s)!;
  const lines = useStore((s) => s.log.lines.length);
  const resultCount = Object.keys(s.results).length;
  const artifacts = s.run.artifacts;
  const tabs: [Tab, string, typeof Info, number | null][] = [
    ["details", "Details", Info, null],
    ["console", "Console", Terminal, lines || null],
    ["results", "Results", ListChecks, resultCount || null],
    ["history", "History", HistoryIcon, s.history.entries.length || null],
  ];
  if (artifacts?.log) tabs.push(["log", "Log", ScrollText, null]);
  const current = tab === "log" && !artifacts?.log ? "results" : tab;
  const togglePane = (size: "tall" | "full") => {
    setPrefs({ pane: pane === size ? "split" : size });
  };

  return (
    <div className="panel">
      <div className="tabbar" role="tablist">
        {tabs.map(([value, label, Icon, badge]) => (
          <button
            key={value}
            role="tab"
            aria-selected={current === value}
            className={`tab ${current === value ? "on" : ""}`}
            onClick={() => setView({ tab: value })}
          >
            <Icon size={14} />
            {label}
            {badge !== null && <span className="count">{badge > 9999 ? "9999+" : badge}</span>}
          </button>
        ))}
        <div className="tools">
          <button
            className="icon-btn"
            title={pane === "tall" ? "Show the panes above and below again" : `Fold the panes above and below away (${keyLabel("mod+shift+enter")} cycles sizes)`}
            onClick={() => togglePane("tall")}
          >
            {pane === "tall" ? <PanelBottom size={15} /> : <PanelBottomOpen size={15} />}
          </button>
          <button
            className="icon-btn"
            title={pane === "full" ? "Restore the layout" : `Fill the window (${keyLabel("mod+shift+enter")} cycles sizes)`}
            onClick={() => togglePane("full")}
          >
            {pane === "full" ? <Minimize2 size={15} /> : <Maximize2 size={15} />}
          </button>
        </div>
      </div>
      <div className="tab-body">
        {current === "details" && <Details />}
        {current === "console" && <Console />}
        {current === "results" && <Results />}
        {current === "history" && <History />}
        {current === "log" && artifacts && <LogView id={artifacts.id} report={artifacts.report} />}
      </div>
    </div>
  );
}

// ---- Details ----

function Details() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const focused = useStore((s) => s.focused);
  const node = project.nodes.find((n) => n.key === focused);
  if (!node) {
    return (
      <div className="empty">
        <FileText size={26} />
        <strong>Nothing focused</strong>
        <span>Click a test or a suite in the explorer to see its details.</span>
      </div>
    );
  }
  if (node.kind !== "test") {
    const c = countRoles(s, node.tests);
    const selected = node.tests.filter((t) => s.selection.selected.includes(t)).length;
    const role = groupRole(s, node.tests);
    const n = node.tests.length;
    return (
      <div className="scroll">
        <div className="details">
          <div className="section-label">{node.kind.toUpperCase()}</div>
          <h2>
            <span className={`dot role-${role} role-dot`} />
            {node.label}
          </h2>
          <div className="where">
            {plural(n, "test")} · {selected} selected
          </div>
          <div className="stack">
            <div className="role-pass role-dot" style={{ width: `${(c.pass / n) * 100}%` }} />
            <div className="role-fail role-dot" style={{ width: `${(c.fail / n) * 100}%` }} />
            <div className="role-skip role-dot" style={{ width: `${(c.skip / n) * 100}%` }} />
            <div className="role-running role-dot" style={{ width: `${(c.running / n) * 100}%` }} />
          </div>
          <div className="group-counts">
            <span>
              <b>{c.pass}</b>passed
            </span>
            <span>
              <b>{c.fail}</b>failed
            </span>
            <span>
              <b>{c.skip}</b>skipped
            </span>
            <span>
              <b>{c.running}</b>running
            </span>
            <span>
              <b>{c.idle}</b>not run
            </span>
          </div>
          <div>
            <button className="btn primary" disabled={s.run.active} onClick={() => reviewRun({ kind: "reviewNode", key: node.key })}>
              Run {plural(n, "test")}
            </button>
          </div>
        </div>
      </div>
    );
  }
  return <TestDetails test={node.tests[0]} nodeKey={node.key} />;
}

function TestDetails({ test, nodeKey }: { test: number; nodeKey: string }) {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const source = useStore((s) => s.sources[test]);
  useEffect(() => {
    if (source === undefined) send({ type: "source", test });
  }, [test, source]);
  const t = project.tests[test];
  const role = testRole(s, test);
  const result = s.results[test];
  const roleWord = { pass: "PASS", fail: "FAIL", skip: "SKIP", running: "RUN", idle: "NOT RUN" }[role];
  return (
    <div className="scroll">
      <div className="details">
        <h2>
          {t.name}
          <span className={`badge role-${role}`}>{roleWord}</span>
        </h2>
        <div className="where mono">
          {t.suite} · {t.path}:{t.line}
          {result?.elapsedMs != null && ` · ${duration(result.elapsedMs)}`}
        </div>
        {t.tags.length > 0 && (
          <div className="tags">
            {t.tags.map((tag) => (
              <span key={tag} className="tag">
                {tag}
              </span>
            ))}
          </div>
        )}
        {result?.message && result.status !== "pass" && (
          <div className={`failure ${result.status === "skip" ? "role-skip" : ""}`}>
            <div className="label">{result.status === "skip" ? "SKIP MESSAGE" : "FAILURE MESSAGE"}</div>
            <pre>{result.message}</pre>
          </div>
        )}
        {t.doc && <div style={{ whiteSpace: "pre-wrap", color: "var(--muted)" }}>{t.doc}</div>}
        {(t.setup || t.teardown || t.timeout || t.template) && (
          <dl className="settings">
            {(
              [
                ["Setup", t.setup],
                ["Teardown", t.teardown],
                ["Timeout", t.timeout],
                ["Template", t.template],
              ] as const
            )
              .filter(([, value]) => value)
              .map(([label, value]) => (
                <div key={label} style={{ display: "contents" }}>
                  <dt>{label}</dt>
                  <dd>{value}</dd>
                </div>
              ))}
          </dl>
        )}
        <div>
          <div className="section-label">SOURCE</div>
          {source ? (
            <div className="source">
              {source.lines.map((line, i) => (
                <div className="line" key={i}>
                  <span className="ln">{source.startLine + i}</span>
                  <span>{highlight(line.text, line.tokens)}</span>
                </div>
              ))}
            </div>
          ) : (
            <div className="source" style={{ padding: 12, color: "var(--muted)" }}>
              Loading…
            </div>
          )}
        </div>
        <div>
          <button className="btn primary" disabled={s.run.active} onClick={() => reviewRun({ kind: "reviewNode", key: nodeKey })}>
            Run this test
          </button>
        </div>
      </div>
    </div>
  );
}

/** Spans for core's syntax tokens (UTF-16 offsets). */
function highlight(text: string, tokens: [number, number, string][]) {
  if (tokens.length === 0) return text || " ";
  const out: React.ReactNode[] = [];
  let at = 0;
  tokens.forEach(([start, length, kind], i) => {
    if (start > at) out.push(text.slice(at, start));
    out.push(
      <span key={i} className={`tok-${kind}`}>
        {text.slice(start, start + length)}
      </span>,
    );
    at = start + length;
  });
  if (at < text.length) out.push(text.slice(at));
  return out;
}

// ---- Results ----

function Results() {
  const s = useStore((s) => s.s)!;
  const [only, setOnly] = useState<"all" | "fail">("all");
  const rows = useMemo(() => {
    const order = { fail: 0, skip: 1, pass: 2 };
    return Object.entries(s.results)
      .map(([test, result]) => ({ test: Number(test), ...result }))
      .filter((r) => only === "all" || r.status === "fail")
      .sort((a, b) => order[a.status] - order[b.status] || a.test - b.test);
  }, [s.results, only]);
  return (
    <>
      <div className="history-tools">
        <div className="segmented">
          <button className={only === "all" ? "on" : ""} onClick={() => setOnly("all")}>
            All
          </button>
          <button className={only === "fail" ? "on" : ""} onClick={() => setOnly("fail")}>
            Failed
          </button>
        </div>
        <span>{plural(rows.length, "result")}</span>
      </div>
      {s.run.resultError && (
        <div className="failure" style={{ margin: 10 }}>
          <div className="label">RESULTS</div>
          <pre>{s.run.resultError}</pre>
        </div>
      )}
      {rows.length === 0 ? (
        <div className="empty">
          <ListChecks size={26} />
          <strong>No results</strong>
          <span>Results of the shown run appear here.</span>
        </div>
      ) : (
        <ResultList rows={rows} />
      )}
    </>
  );
}

/** Only the rows on screen are mounted: this list opens by itself when a run
 * ends, and a row per test of a large suite froze the window. */
function ResultList({ rows }: { rows: ({ test: number } & TestResultView)[] }) {
  const project = useStore((s) => s.project)!;
  const scroller = useRef<HTMLDivElement>(null);
  const virtual = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    // Messages and long names wrap: rows are measured, and keep their
    // height by test when the list is filtered or reordered.
    estimateSize: (index) => (rows[index].message ? 58 : 37),
    getItemKey: (index) => rows[index].test,
    overscan: 10,
  });
  return (
    <div className="scroll" ref={scroller}>
      <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
        {virtual.getVirtualItems().map((item) => {
          const r = rows[item.index];
          const t = project.tests[r.test];
          return (
            <div
              key={item.key}
              data-index={item.index}
              ref={virtual.measureElement}
              className={`list-row role-${r.status}`}
              style={{ position: "absolute", top: 0, left: 0, right: 0, transform: `translateY(${item.start}px)` }}
              onClick={() => revealTest(r.test)}
            >
              <span className="badge">{r.status.toUpperCase()}</span>
              <div style={{ flex: 1, minWidth: 0 }}>
                <div style={{ display: "flex", gap: 8 }}>
                  <span style={{ fontWeight: 500, flex: 1 }}>
                    <span style={{ color: "var(--muted)" }}>{t.suite}.</span>
                    {t.name}
                  </span>
                  <span style={{ color: "var(--subtle)", fontSize: "var(--text-xs)" }}>{duration(r.elapsedMs)}</span>
                </div>
                {r.message && <div className="msg">{r.message}</div>}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

// ---- History ----

function verdictIcon(entry: HistoryEntry) {
  if (entry.mergedFrom.length > 0) return GitMerge;
  switch (entry.verdict) {
    case "passed":
      return CircleCheck;
    case "failed":
      return CircleX;
    case "cancelled":
      return Square;
    default:
      return Clock;
  }
}
const verdictRole = (verdict: string | null) =>
  verdict === "passed" ? "pass" : verdict === "failed" || verdict === "error" ? "fail" : verdict === "cancelled" ? "skip" : "idle";

function History() {
  const s = useStore((s) => s.s)!;
  const marks = useStore((s) => s.runMarks);
  const entries = s.history.entries;
  const idle = !s.run.active;
  const toggleMark = (id: string) =>
    setView({ runMarks: marks.includes(id) ? marks.filter((m) => m !== id) : [...marks, id] });
  return (
    <>
      <div className="history-tools">
        <span>{marks.length ? `${plural(marks.length, "run")} checked` : "Check runs to merge or delete them"}</span>
        <button
          className="btn primary sm"
          disabled={marks.length < 2 || !idle}
          title="Combine the checked runs with rebot --merge; later runs replace earlier results"
          onClick={() => command({ kind: "mergeRuns", ids: marks })}
        >
          <GitMerge size={13} /> Merge
        </button>
        <button
          className="btn sm"
          disabled={marks.length === 0}
          onClick={() => command({ kind: "deleteRuns", ids: marks })}
        >
          <Trash2 size={13} /> Delete
        </button>
        {marks.length > 0 && (
          <button className="icon-btn" title="Clear the checks" onClick={() => setView({ runMarks: [] })}>
            <X size={14} />
          </button>
        )}
        <div className="spacer" />
        <button
          className="btn ghost sm"
          title="Clear the shown results (nothing is deleted)"
          disabled={!canResetResults(s)}
          onClick={() => command({ kind: "resetResults" })}
        >
          <Undo2 size={13} /> Reset results
        </button>
        <button className="icon-btn" title="Scan the history again" onClick={() => command({ kind: "refreshHistory" })}>
          <RefreshCw size={14} />
        </button>
      </div>
      {s.run.adopted && s.run.active && (
        <div className="history-adopted" role="status">
          <Radio size={13} />
          {s.run.adopted.owner
            ? "Reconnected to a run started before this window opened: it is recorded here when it ends."
            : "Watching a run another RobotRun records: stopping it here still stops it."}
        </div>
      )}
      {(s.history.live ?? []).length > 0 && (
        <div className="history-live">
          <span className="history-live-title">In progress, not watched here</span>
          {s.history.live.map((run) => (
            <div className="history-live-row" key={run.id}>
              <Radio size={13} />
              <span className="history-live-label">{run.label || run.id}</span>
              <span className="history-live-meta">{ago(run.startedMs)}</span>
              <button
                className="btn sm"
                disabled={s.run.active || s.run.adopting}
                title={s.run.active ? "Wait for the active run to finish" : "Show this run's progress and console here"}
                onClick={() => command({ kind: "attachRun", id: run.id })}
              >
                Attach
              </button>
            </div>
          ))}
        </div>
      )}
      {entries.length === 0 ? (
        <div className="empty">
          <HistoryIcon size={26} />
          <strong>No runs yet</strong>
          <span>Every run is kept with its log and report.</span>
        </div>
      ) : (
        <div className="scroll">
          {entries.map((entry) => {
            const Icon = entry.live ? Radio : verdictIcon(entry);
            const role = entry.live ? "running" : verdictRole(entry.verdict);
            const viewable = !entry.broken && !entry.live && idle;
            const marked = marks.includes(entry.id);
            const shown = s.run.viewedId === entry.id && !s.run.resultsReset;
            const title =
              entry.mergedFrom.length > 0 ? `merge of ${entry.mergedFrom.length} runs` : entry.scope || "Run";
            const meta = [
              timestamp(entry.startedMs),
              ago(entry.startedMs),
              entry.elapsedMs != null ? duration(entry.elapsedMs) : null,
              entry.environment?.name ?? "PATH",
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              <div
                key={entry.id}
                className={`hrow ${shown ? "shown" : ""} ${entry.broken || entry.live ? "broken" : ""}`}
                onClick={() => viewable && command({ kind: "viewRun", id: entry.id })}
              >
                <button
                  className={`check ${marked ? "all" : "none"}`}
                  role="checkbox"
                  aria-checked={marked}
                  aria-label={`Check the run of ${timestamp(entry.startedMs)}: ${title}`}
                  disabled={entry.live}
                  onClick={(event) => {
                    event.stopPropagation();
                    toggleMark(entry.id);
                  }}
                >
                  {marked && <span style={{ fontSize: 10, fontWeight: 700 }}>{marks.indexOf(entry.id) + 1}</span>}
                </button>
                <div className={`htile role-${role} role-bg`}>
                  <Icon size={16} />
                </div>
                {/* A click reaches the row; as a button it takes the keyboard too. */}
                <button className="main" disabled={!viewable} aria-current={shown || undefined}>
                  <span className="title">
                    <span>{title}</span>
                    {entry.live && <span className="badge role-running">RUNNING</span>}
                    {entry.verdict && <span className={`badge role-${role}`}>{entry.verdict.toUpperCase()}</span>}
                    {shown && <span className="badge role-running">SHOWN</span>}
                  </span>
                  <span className="meta">{meta}</span>
                  {entry.broken && <span className="meta" style={{ color: "var(--fail)" }}>{entry.broken}</span>}
                </button>
                {entry.counts && (
                  <div className="counts">
                    <span className="badge role-pass" style={{ minWidth: 30 }}>
                      {entry.counts.passed}
                    </span>
                    <span className={`badge ${entry.counts.failed ? "role-fail" : "role-idle"}`} style={{ minWidth: 30 }}>
                      {entry.counts.failed}
                    </span>
                    {entry.counts.skipped > 0 && (
                      <span className="badge role-skip" style={{ minWidth: 30 }}>
                        {entry.counts.skipped}
                      </span>
                    )}
                  </div>
                )}
                <button
                  className={`icon-btn ${entry.pinned ? "on" : ""}`}
                  title={entry.pinned ? "Pinned: kept however many runs follow" : "Pin: keep this run when older runs are pruned"}
                  onClick={(event) => {
                    event.stopPropagation();
                    command({ kind: "togglePin", id: entry.id });
                  }}
                >
                  <Pin size={14} fill={entry.pinned ? "currentColor" : "none"} />
                </button>
                {entry.hasLog && (
                  <a
                    className="icon-btn"
                    title="Open log.html in a new tab"
                    href={artifactUrl(entry.id, "log.html")}
                    target="_blank"
                    rel="noreferrer"
                    onClick={(event) => {
                      event.stopPropagation();
                      openArtifact(event, entry.id, "log.html");
                    }}
                  >
                    <ExternalLink size={14} />
                  </a>
                )}
              </div>
            );
          })}
        </div>
      )}
    </>
  );
}

// ---- Log ----

function LogView({ id, report }: { id: string; report: boolean }) {
  const [page, setPage] = useState<"log.html" | "report.html">("log.html");
  const [reload, setReload] = useState(0);
  const url = artifactUrl(id, page);
  return (
    <>
      <div className="history-tools">
        <div className="segmented">
          <button className={page === "log.html" ? "on" : ""} onClick={() => setPage("log.html")}>
            Log
          </button>
          <button className={page === "report.html" ? "on" : ""} disabled={!report} onClick={() => setPage("report.html")}>
            Report
          </button>
        </div>
        <span className="mono" style={{ overflow: "hidden", textOverflow: "ellipsis" }}>
          {id}/{page}
        </span>
        <div className="spacer" />
        <button className="icon-btn" title="Reload" onClick={() => setReload((n) => n + 1)}>
          <RefreshCw size={14} />
        </button>
        <a
          className="icon-btn"
          title="Open in a new browser tab"
          href={url}
          target="_blank"
          rel="noreferrer"
          onClick={(event) => openArtifact(event, id, page)}
        >
          <ExternalLink size={14} />
        </a>
      </div>
      <iframe key={`${url}#${reload}`} className="log-frame" src={url} title="Robot Framework log" />
    </>
  );
}
