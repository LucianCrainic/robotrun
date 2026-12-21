// Monitor mode: a full-window live dashboard meant to stay on a second screen
// through a long run. Large type readable from across the room, the whole
// suite as a heat map that fits the screen without scrolling, what is running
// now, the failures as they land, and the pace of the run over time.
//
// Open it with the title bar's monitor button, `M`, or `#monitor` in the URL
// (a second browser window on a wall screen). Esc leaves, F goes full screen.
// It keeps the screen awake while open, where the browser allows it.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Expand, Minimize, X } from "lucide-react";
import { Logo } from "./Logo";
import type { ProjectView, Sections } from "../protocol";
import { elapsedMs, estimate, familiesOf, finishes, phase, type Finish, useNow, useTiles } from "../derive";
import { clock, coarse, plural, setView, toast, useStore } from "../store";
import { MONITOR_STRIP, setPrefs, usePrefs } from "../prefs";
import { fullscreenState, isDesktopApp, onFullscreenChange, setFullscreen as setWindowFullscreen } from "../desktop";
import { perMinuteLabel, Slowest, Stats, Suites, Trend } from "./MonitorInsights";
import { type HeatGroup, HeatMap } from "./HeatMap";
import { TestTip } from "./TestTip";

export function Monitor() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const mapView = usePrefs((p) => p.mapView);
  const cards = usePrefs((p) => p.monitorCards);
  const wakeLock = usePrefs((p) => p.monitorWakeLock);
  const now = useNow(true, 1000);
  const run = s.run;
  const elapsed = elapsedMs(s, now);
  const eta = estimate(s, elapsed, now);
  const { role, text } = phase(s);
  const done = run.passed + run.failed + run.skipped;
  const total = run.planned;
  const pct = total > 0 ? Math.floor((done / total) * 100) : 0;
  const shown = useTiles(project, s);
  const groups: HeatGroup[] = useMemo(
    () => (mapView === "whole" ? [{ key: "all", label: "", tests: shown }] : familiesOf(project, shown)),
    [mapView, project, shown],
  );
  const side = (["now", "failures", "pace", "latest"] as const).some((card) => cards[card]);
  const strip = MONITOR_STRIP.some((card) => cards[card]);
  const decided = run.passed + run.failed;
  const timeline = useMemo(() => finishes(s), [s.timeline, s.results, s.run.viewedId, s.run.active, s.run.viewingActive]); // eslint-disable-line react-hooks/exhaustive-deps
  const [fullscreen, setFullscreen] = useState(false);
  const idleCursor = useIdleCursor();
  useWakeLock(wakeLock);

  const changeFullscreen = useCallback(async (next?: boolean) => {
    try {
      const current = isDesktopApp() ? await fullscreenState() : !!document.fullscreenElement;
      const target = next ?? !current;
      await setWindowFullscreen(target);
      setFullscreen(target);
    } catch (error) {
      toast(`Could not ${next === false ? "leave" : "change"} full screen: ${error instanceof Error ? error.message : String(error)}`, true);
    }
  }, []);

  const closeMonitor = useCallback(() => {
    void changeFullscreen(false);
    setView({ monitor: false });
  }, [changeFullscreen]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (fullscreen) void changeFullscreen(false);
        else closeMonitor();
      } else if (event.key.toLowerCase() === "f") void changeFullscreen();
    };
    let active = true;
    let unlisten: (() => void) | undefined;
    const updateFullscreen = () => {
      void fullscreenState()
        .then((value) => {
          if (active) setFullscreen(value);
        })
        .catch((error: unknown) => {
          if (active) toast(`Could not read full screen state: ${error instanceof Error ? error.message : String(error)}`, true);
        });
    };
    window.addEventListener("keydown", onKey);
    void onFullscreenChange(updateFullscreen)
      .then((stop) => {
        if (active) unlisten = stop;
        else stop();
      })
      .catch((error: unknown) => {
        if (active) toast(`Could not listen for full screen changes: ${error instanceof Error ? error.message : String(error)}`, true);
      });
    updateFullscreen();
    return () => {
      active = false;
      unlisten?.();
      window.removeEventListener("keydown", onKey);
    };
  }, [changeFullscreen, closeMonitor, fullscreen]);

  const runningTest = run.active ? s.statuses.running : null;
  const title = (() => {
    if (run.phase === "launching") return "Starting…";
    if (run.active) return run.failed > 0 ? `Running · ${plural(run.failed, "failure")}` : "Running";
    switch (run.verdict) {
      case "passed":
        return "All tests passed";
      case "failed":
        return `${plural(run.failed, "test")} failed`;
      case "cancelled":
        return "Run cancelled";
      case "error":
        return "Execution error";
      default:
        return "Waiting for a run";
    }
  })();

  return (
    <div className={`monitor state-${role} ${idleCursor ? "hide-cursor" : ""}`}>
      <header className="mon-head">
        <div className="brand-mark">
          <Logo scale={2} />
        </div>
        <div className="mon-project">
          <strong>{project.name}</strong>
          {run.label && <span>{run.label}</span>}
        </div>
        {run.rerunAttempt > 0 ? (
          <div className="mon-chip running" title="Failures of the run are rerun automatically">
            Rerun {run.rerunAttempt} of {run.rerunFailed}
          </div>
        ) : run.rerunFailed > 0 ? (
          <div className="mon-chip" title="Failures are rerun automatically when a run ends">
            Auto rerun ×{run.rerunFailed}
          </div>
        ) : null}
        <div className={`mon-state role-${role}`}>
          <span className={`dot role-${role} role-dot ${run.active ? "pulse" : ""}`} />
          {text}
        </div>
        <div className="spacer" />
        <div className="mon-clock">{clock(now, true)}</div>
        <button className="icon-btn" title={fullscreen ? "Leave full screen (F)" : "Full screen (F)"} onClick={() => void changeFullscreen()}>
          {fullscreen ? <Minimize size={16} /> : <Expand size={16} />}
        </button>
        <button className="icon-btn" title="Close monitor (Esc)" onClick={closeMonitor}>
          <X size={16} />
        </button>
      </header>

      <section className="mon-summary">
        <div className="mon-hero">
          <div className={`mon-pct role-${role}`}>
            {total > 0 ? pct : "—"}
            {total > 0 && <small>%</small>}
          </div>
          <div className="mon-title">
            <h1>{title}</h1>
            <p>
              {total > 0 ? `${done} of ${plural(total, "test")}` : "No tests planned yet"}
              {decided > 0 ? ` · ${Math.round((run.passed / decided) * 100)}% passed` : ""}
              {run.startedAtMs && run.active ? ` · started ${clock(run.startedAtMs)}` : ""}
            </p>
          </div>
        </div>
        <div className="mon-kpis">
          <Big role="pass" label="Passed" value={run.passed} />
          <Big role="fail" label="Failed" value={run.failed} loud={run.failed > 0} />
          <Big role="skip" label="Skipped" value={run.skipped} />
          <Big role="idle" label="Remaining" value={Math.max(0, total - done)} />
          <Big role="running" label={run.active ? "Elapsed" : "Duration"} value={coarse(elapsed)} />
          <Big
            role="running"
            label={eta ? `Ends ≈ ${clock(eta.at)}` : "Pace"}
            value={eta ? coarse(eta.left) : rate(timeline, elapsed)}
            caption={eta ? `${perMinuteLabel(eta.perMinute)}` : undefined}
          />
        </div>
        <div className="mon-progress">
          {total > 0 && (
            <>
              <div className="role-pass role-dot" style={{ width: `${(run.passed / total) * 100}%` }} />
              <div className="role-fail role-dot" style={{ width: `${(run.failed / total) * 100}%` }} />
              <div className="role-skip role-dot" style={{ width: `${(run.skipped / total) * 100}%` }} />
              {run.active && <div className="edge" />}
            </>
          )}
        </div>
      </section>

      <main className={`mon-body ${side ? "" : "solo"}`}>
        <div className="mon-main">
        <div className="mon-map">
          <div className="mon-label">
            {mapView === "whole" ? "Whole suite" : `${plural(groups.length, "suite file")}`}
            <span className="mon-switch">
              {(["family", "whole"] as const).map((value) => (
                <button key={value} className={mapView === value ? "on" : ""} onClick={() => setPrefs({ mapView: value })}>
                  {value === "family" ? "By family" : "Whole suite"}
                </button>
              ))}
            </span>
          </div>
          {shown.length === 0 ? (
            <div className="mon-empty">Start a run and every test appears here, coloured as it finishes.</div>
          ) : (
            <HeatMap
              fit
              maxCell={34}
              groups={groups}
              layout={mapView === "whole" ? "grid" : "blocks"}
              codes={s.statuses.codes}
              running={runningTest}
              describe={(test) => <TestTip project={project} s={s} test={test} now={now} />}
            />
          )}
        </div>
        {strip && shown.length > 0 && (
          <div className="mon-strip">
            {cards.stats && <Stats s={s} shown={shown} elapsed={elapsed} />}
            {cards.slowest && <Slowest project={project} s={s} shown={shown} />}
            {cards.suites && <Suites project={project} s={s} shown={shown} />}
            {cards.trend && <Trend s={s} />}
          </div>
        )}
        </div>
        {side && (
          <aside className="mon-side">
            {cards.now && <NowRunning project={project} s={s} test={runningTest} now={now} />}
            {cards.failures && <Failures project={project} s={s} timeline={timeline} now={now} />}
            {cards.pace && <Pace timeline={timeline} now={now} active={run.active} startedAt={run.startedAtMs} />}
            {cards.latest && <Latest project={project} timeline={timeline} now={now} />}
          </aside>
        )}
      </main>
    </div>
  );
}

function rate(timeline: Finish[], elapsed: number) {
  if (timeline.length < 2 || elapsed <= 0) return "—";
  return perMinuteLabel((timeline.length / elapsed) * 60_000);
}

function Big(props: { role: string; label: string; value: number | string; caption?: string; loud?: boolean }) {
  return (
    <div className={`mon-kpi role-${props.role} ${props.loud ? "loud" : ""} ${props.value === 0 ? "zero" : ""}`}>
      <div className="mon-kpi-label">
        <span className={`dot sm role-${props.role} role-dot`} />
        {props.label}
      </div>
      <div className="mon-kpi-value">{props.value}</div>
      {props.caption && <div className="mon-kpi-caption">{props.caption}</div>}
    </div>
  );
}

function NowRunning({ project, s, test, now }: { project: ProjectView; s: Sections; test: number | null; now: number }) {
  if (test === null) {
    return (
      <div className="mon-card">
        <div className="mon-label">Now running</div>
        <div className="mon-muted">{s.run.phase === "launching" ? "Starting Robot Framework…" : s.run.active ? "Between tests…" : "Nothing is running."}</div>
      </div>
    );
  }
  const t = project.tests[test];
  const since = s.run.runningSinceMs;
  return (
    <div className="mon-card now">
      <div className="mon-label">
        Now running
        {since !== null && <span className="mon-timer">{coarse(Math.max(0, now - since))}</span>}
      </div>
      <div className="mon-now-name">{t.name}</div>
      <div className="mon-muted">{t.suite}</div>
    </div>
  );
}

function Failures({ project, s, timeline, now }: { project: ProjectView; s: Sections; timeline: Finish[]; now: number }) {
  const failed = useMemo(() => {
    const list = timeline.filter((f) => f.code === "F").reverse();
    if (list.length > 0 || timeline.length > 0) return list;
    // No timing known: the failed tests in project order.
    const out: Finish[] = [];
    for (let test = 0; test < s.statuses.codes.length; test++) if (s.statuses.codes[test] === "F") out.push({ test, code: "F", at: 0 });
    return out;
  }, [timeline, s.statuses.codes]);
  return (
    <div className="mon-card grow">
      <div className="mon-label">
        Failures <span className={`mon-count ${failed.length ? "bad" : ""}`}>{failed.length}</span>
      </div>
      {failed.length === 0 ? (
        <div className="mon-muted">None so far.</div>
      ) : (
        <ul className="mon-fails">
          {failed.slice(0, 30).map((f) => {
            const t = project.tests[f.test];
            const message = s.results[f.test]?.message?.trim();
            return (
              <li key={f.test}>
                <div className="mon-fail-head">
                  <span className="mon-fail-name">{t.name}</span>
                  {f.at > 0 && <span className="mon-ago">{since(f.at, now)}</span>}
                </div>
                <div className="mon-muted small">{t.suite}</div>
                {message && <div className="mon-fail-msg">{message}</div>}
              </li>
            );
          })}
          {failed.length > 30 && <li className="mon-muted">+{failed.length - 30} more</li>}
        </ul>
      )}
    </div>
  );
}

/** Tests finished per time slice, stacked by status: the run's heartbeat. */
function Pace({ timeline, now, active, startedAt }: { timeline: Finish[]; now: number; active: boolean; startedAt: number | null }) {
  const bars = useMemo(() => {
    if (timeline.length === 0) return null;
    const start = active && startedAt ? startedAt : timeline[0].at;
    const end = active ? now : timeline[timeline.length - 1].at;
    const span = Math.max(60_000, end - start);
    // A readable slice: the smallest of these giving at most 48 bars.
    const slice = [10, 30, 60, 120, 300, 600, 900, 1800, 3600].map((x) => x * 1000).find((x) => span / x <= 48) ?? 7_200_000;
    const count = Math.max(1, Math.ceil(span / slice));
    const out = Array.from({ length: count }, () => ({ P: 0, F: 0, S: 0 }));
    for (const f of timeline) {
      const index = Math.min(count - 1, Math.max(0, Math.floor((f.at - start) / slice)));
      out[index][f.code]++;
    }
    const max = Math.max(1, ...out.map((b) => b.P + b.F + b.S));
    return { out, max, slice, start };
    // Re-bucket at most every few seconds, not on every clock tick.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [timeline, active, startedAt, Math.floor(now / 5000)]);
  return (
    <div className="mon-card">
      <div className="mon-label">
        Pace
        {bars && <span className="mon-muted small">per {sliceName(bars.slice)}</span>}
      </div>
      {!bars ? (
        <div className="mon-muted">Appears as tests finish.</div>
      ) : (
        <>
          <div className="mon-pace">
            {bars.out.map((b, i) => {
              const sum = b.P + b.F + b.S;
              return (
                <div key={i} className="mon-bar" title={`${clock(bars.start + i * bars.slice)} · ${sum} finished${b.F ? `, ${b.F} failed` : ""}`}>
                  <div className="role-skip role-dot" style={{ height: `${(b.S / bars.max) * 100}%` }} />
                  <div className="role-fail role-dot" style={{ height: `${(b.F / bars.max) * 100}%` }} />
                  <div className="role-pass role-dot" style={{ height: `${(b.P / bars.max) * 100}%` }} />
                </div>
              );
            })}
          </div>
          <div className="mon-axis">
            <span>{clock(bars.start)}</span>
            <span>{clock(bars.start + bars.out.length * bars.slice)}</span>
          </div>
        </>
      )}
    </div>
  );
}

function Latest({ project, timeline, now }: { project: ProjectView; timeline: Finish[]; now: number }) {
  const latest = timeline.slice(-5).reverse();
  return (
    <div className="mon-card">
      <div className="mon-label">Latest results</div>
      {latest.length === 0 ? (
        <div className="mon-muted">—</div>
      ) : (
        <ul className="mon-latest">
          {latest.map((f) => (
            <li key={`${f.test}-${f.at}`}>
              <span className={`dot sm role-${f.code === "P" ? "pass" : f.code === "F" ? "fail" : "skip"} role-dot`} />
              <span className="mon-latest-name">{project.tests[f.test].name}</span>
              <span className="mon-ago">{since(f.at, now)}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function since(at: number, now: number) {
  const ms = Math.max(0, now - at);
  return ms < 5000 ? "now" : `${coarse(ms)} ago`;
}

function sliceName(ms: number) {
  return ms < 60_000 ? `${ms / 1000} s` : ms < 3_600_000 ? `${ms / 60_000} min` : `${ms / 3_600_000} h`;
}

/** Hide the pointer after a few still seconds, as video players do. */
function useIdleCursor() {
  const [idle, setIdle] = useState(false);
  const timer = useRef(0);
  useEffect(() => {
    const wake = () => {
      setIdle(false);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setIdle(true), 3000);
    };
    wake();
    window.addEventListener("mousemove", wake);
    return () => {
      window.removeEventListener("mousemove", wake);
      window.clearTimeout(timer.current);
    };
  }, []);
  return idle;
}

/** Keep the display on while the monitor is open (Screen Wake Lock API). */
function useWakeLock(enabled: boolean) {
  useEffect(() => {
    if (!enabled) return;
    let lock: { release: () => Promise<void> } | null = null;
    let gone = false;
    const take = async () => {
      try {
        const nav = navigator as Navigator & { wakeLock?: { request: (kind: "screen") => Promise<{ release: () => Promise<void> }> } };
        if (!nav.wakeLock || document.visibilityState !== "visible") return;
        lock = await nav.wakeLock.request("screen");
        if (gone) void lock.release();
      } catch {
        /* not allowed here: the screen may sleep */
      }
    };
    // The browser drops the lock when the tab is hidden; take it again on return.
    const onVisible = () => {
      if (document.visibilityState === "visible") void take();
    };
    void take();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      gone = true;
      document.removeEventListener("visibilitychange", onVisible);
      void lock?.release().catch(() => {});
    };
  }, [enabled]);
}
