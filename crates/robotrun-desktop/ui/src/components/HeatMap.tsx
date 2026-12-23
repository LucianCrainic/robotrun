// The test heat map, drawn on a canvas: one cell per test, coloured by its
// status. DOM tiles cost a node (and a React update) per test, which a
// several-thousand-test suite can't afford while statuses stream in; a canvas
// redraws every visible cell in about a millisecond. What moves (the running
// test, fresh results, outlines) is on a second canvas above it.
//
// Three layouts share one drawing and hit-testing model ("groups", each with
// an optional label and a grid of cells):
//   grid    every test in execution order, wrapping at the width
//   rows    one row per suite file: name, counts and a bar on the left, cells on the right
//   blocks  suite files packed side by side like a city map (the monitor)
// With `fit`, the cell size shrinks until everything fits the box (no scroll).
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { DEFAULTS, motionReduced, usePrefs } from "../prefs";

export interface HeatGroup {
  key: string;
  label: string;
  /** Hover text for the label (the suite file path). */
  title?: string;
  tests: number[];
}

export type HeatLayout = "grid" | "rows" | "blocks";

interface Props {
  groups: HeatGroup[];
  layout: HeatLayout;
  /** `P`, `F`, `S` or `.` per project test. */
  codes: string;
  running: number | null;
  focused?: number | null;
  /** Shrink cells until everything fits the box. */
  fit?: boolean;
  /** Largest cell size in CSS pixels (the default scales with the test count). */
  maxCell?: number;
  onPick?: (test: number) => void;
  /** Tooltip body for a test. */
  describe: (test: number) => ReactNode;
  className?: string;
}

type Role = "pass" | "fail" | "skip" | "running" | "idle";

interface Placed {
  group: HeatGroup;
  /** Label box (rows: left column; blocks: line above the cells). */
  lx: number;
  ly: number;
  lw: number;
  lh: number;
  /** First cell's top-left corner and the grid width in cells. */
  tx: number;
  ty: number;
  cols: number;
  /** Bottom edge of the group, label included. */
  bottom: number;
}

interface Geometry {
  cell: number;
  gap: number;
  pitch: number;
  placed: Placed[];
  height: number;
}

const ROW_LABEL_MIN = 170;
const ROW_LABEL_MAX = 280;
const ROW_INFO_HEIGHT = 44;
const ROW_GAP = 10;
const BLOCK_LABEL = 17;
const BLOCK_MIN_LABEL = 96;
const FLASH_MS = 1400;

function defaultCell(count: number) {
  return count <= 60 ? 22 : count <= 300 ? 16 : count <= 1500 ? 12 : 9;
}

function gapFor(cell: number) {
  return cell >= 14 ? 4 : cell >= 8 ? 3 : cell >= 5 ? 2 : 1;
}

function place(groups: HeatGroup[], layout: HeatLayout, width: number, cell: number): Geometry {
  const gap = gapFor(cell);
  const pitch = cell + gap;
  const placed: Placed[] = [];
  const colsIn = (w: number) => Math.max(1, Math.floor((w + gap) / pitch));
  if (layout === "grid") {
    const cols = colsIn(width);
    let y = 0;
    for (const group of groups) {
      const rows = Math.ceil(group.tests.length / cols);
      placed.push({ group, lx: 0, ly: y, lw: 0, lh: 0, tx: 0, ty: y, cols, bottom: y + rows * pitch - gap });
      y += rows * pitch;
    }
    return { cell, gap, pitch, placed, height: Math.max(0, y - gap) };
  }
  if (layout === "rows") {
    const labelWidth = Math.min(ROW_LABEL_MAX, Math.max(ROW_LABEL_MIN, width * 0.3));
    const tx = labelWidth + 16;
    const cols = colsIn(width - tx);
    let y = 0;
    for (const group of groups) {
      const rows = Math.ceil(group.tests.length / cols);
      const cells = rows * pitch - gap;
      const height = Math.max(ROW_INFO_HEIGHT, cells);
      placed.push({ group, lx: 0, ly: y, lw: labelWidth, lh: height, tx, ty: y + 2, cols, bottom: y + height });
      y += height + ROW_GAP * 2 + 1;
    }
    return { cell, gap, pitch, placed, height: Math.max(0, y - ROW_GAP * 2 - 1) };
  }
  // Blocks: each suite a small square-ish grid, packed left to right.
  const labelled = cell >= 6;
  const labelHeight = labelled ? BLOCK_LABEL : 0;
  const spacing = Math.max(10, Math.round(cell * 0.9));
  const maxCols = colsIn(width);
  let x = 0;
  let y = 0;
  let line = 0;
  for (const group of groups) {
    const n = group.tests.length;
    let cols = Math.min(maxCols, Math.max(1, Math.ceil(Math.sqrt(n * 2.2))));
    // Room for a readable name: widen short suites up to their test count.
    if (labelled) cols = Math.min(maxCols, Math.max(cols, Math.min(n, Math.ceil(BLOCK_MIN_LABEL / pitch))));
    const rows = Math.ceil(n / cols);
    const cellsWidth = cols * pitch - gap;
    const slot = labelled ? Math.max(cellsWidth, Math.min(BLOCK_MIN_LABEL, width)) : cellsWidth;
    const height = labelHeight + rows * pitch - gap;
    if (x > 0 && x + slot > width) {
      x = 0;
      y += line + spacing;
      line = 0;
    }
    placed.push({
      group,
      lx: x,
      ly: y,
      lw: slot,
      lh: labelHeight,
      tx: x,
      ty: y + labelHeight,
      cols,
      bottom: y + height,
    });
    x += slot + spacing;
    line = Math.max(line, height);
  }
  return { cell, gap, pitch, placed, height: y + line };
}

/** The design tokens the canvas paints with; re-read when the theme flips. */
function usePalette() {
  const read = () => {
    const css = getComputedStyle(document.documentElement);
    const v = (name: string) => css.getPropertyValue(name).trim();
    return {
      pass: v("--pass"),
      fail: v("--fail"),
      skip: v("--skip"),
      running: v("--accent"),
      idle: v("--idle-soft"),
      text: v("--text"),
      muted: v("--muted"),
      border: v("--border"),
      track: v("--sunken"),
      font: getComputedStyle(document.body).fontFamily,
      /** How much larger labels are than at the default text size. */
      grow: Math.max(0, usePrefs.getState().textSize - DEFAULTS.textSize) * 0.6,
    };
  };
  const [palette, setPalette] = useState(read);
  useEffect(() => {
    const observer = new MutationObserver(() => setPalette(read()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-theme-rev"] });
    return () => observer.disconnect();
  }, []);
  return palette;
}

function roleOf(code: string | undefined, test: number, running: number | null): Role {
  if (test === running) return "running";
  return code === "P" ? "pass" : code === "F" ? "fail" : code === "S" ? "skip" : "idle";
}

const cellRadius = (cell: number) => Math.max(1, cell / 4);
const isRounded = (ctx: CanvasRenderingContext2D, cell: number) => cell >= 6 && typeof ctx.roundRect === "function";

/** Fills one cell at a point with the current fill style. */
function cellPainter(ctx: CanvasRenderingContext2D, cell: number) {
  if (!isRounded(ctx, cell)) return (x: number, y: number) => ctx.fillRect(x, y, cell, cell);
  const radius = cellRadius(cell);
  return (x: number, y: number) => {
    ctx.beginPath();
    ctx.roundRect(x, y, cell, cell, radius);
    ctx.fill();
  };
}

function truncate(ctx: CanvasRenderingContext2D, text: string, width: number) {
  if (ctx.measureText(text).width <= width) return text;
  let lo = 0;
  let hi = text.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (ctx.measureText(`${text.slice(0, mid)}…`).width <= width) lo = mid;
    else hi = mid - 1;
  }
  return lo > 0 ? `${text.slice(0, lo)}…` : "";
}

export function HeatMap(props: Props) {
  const { groups, layout, codes, running, focused = null, fit = false } = props;
  const boxRef = useRef<HTMLDivElement>(null);
  const settledRef = useRef<HTMLCanvasElement>(null);
  const liveRef = useRef<HTMLCanvasElement>(null);
  const [box, setBox] = useState({ width: 0, height: 0 });
  const [scroll, setScroll] = useState(0);
  const [hover, setHover] = useState<{ test: number | null; group: HeatGroup; x: number; y: number; cx: number; cy: number } | null>(null);
  const palette = usePalette();
  const flashes = useRef(new Map<number, number>());
  const previous = useRef<string | null>(null);

  useLayoutEffect(() => {
    const element = boxRef.current;
    if (!element) return;
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      setBox((old) => (old.width === width && old.height === height ? old : { width, height }));
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const count = useMemo(() => groups.reduce((sum, g) => sum + g.tests.length, 0), [groups]);
  const geometry = useMemo(() => {
    if (box.width <= 0) return null;
    const largest = props.maxCell ?? defaultCell(count);
    if (!fit) return place(groups, layout, box.width, largest);
    for (let cell = largest; cell > 3; cell--) {
      const g = place(groups, layout, box.width, cell);
      if (g.height <= box.height) return g;
    }
    return place(groups, layout, box.width, 3);
  }, [groups, layout, box.width, box.height, fit, count, props.maxCell]);

  // Tests whose status just changed glow for a moment.
  useEffect(() => {
    const before = previous.current;
    previous.current = codes;
    if (before === null || before.length !== codes.length || motionReduced()) return;
    const now = performance.now();
    let changed = 0;
    for (let test = 0; test < codes.length; test++) {
      if (codes[test] !== before[test] && codes[test] !== ".") {
        flashes.current.set(test, now);
        // A switch to another run changes everything at once: no fireworks.
        if (++changed > 64) {
          flashes.current.clear();
          return;
        }
      }
    }
  }, [codes]);

  // Where each test's cell is: the animated ones are drawn on their own.
  const cells = useMemo(() => {
    const at = new Map<number, { x: number; y: number }>();
    if (!geometry) return at;
    for (const p of geometry.placed) {
      p.group.tests.forEach((test, i) =>
        at.set(test, { x: p.tx + (i % p.cols) * geometry.pitch, y: p.ty + Math.floor(i / p.cols) * geometry.pitch }),
      );
    }
    return at;
  }, [geometry]);

  /** The canvas's context, sized to the visible part of the box. */
  const prepare = useCallback(
    (canvas: HTMLCanvasElement | null) => {
      if (!canvas || !geometry) return null;
      const dpr = window.devicePixelRatio || 1;
      const width = box.width;
      const height = fit ? box.height : Math.min(box.height, geometry.height + 4);
      if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
        canvas.width = Math.round(width * dpr);
        canvas.height = Math.round(height * dpr);
        canvas.style.width = `${width}px`;
        canvas.style.height = `${height}px`;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);
      return { ctx, height };
    },
    [geometry, box, fit],
  );

  // Labels and settled cells have a canvas of their own, repainted only when
  // they change. Repainting every cell for each frame of the running test's
  // pulse kept a monitor on a large suite busy for the whole run.
  const paintSettled = useCallback(() => {
    const target = prepare(settledRef.current);
    if (!target || !geometry) return;
    const { ctx, height } = target;
    const top = fit ? 0 : scroll;
    const { cell, pitch } = geometry;
    const rect = cellPainter(ctx, cell);
    for (const p of geometry.placed) {
      if (p.bottom < top - 4 || p.ly > top + height + 4) continue;
      const tests = p.group.tests;
      // Group label.
      if (layout === "rows") drawRowInfo(ctx, p, top, codes, running, palette);
      else if (layout === "blocks" && p.lh > 0) {
        let fail = 0;
        let done = 0;
        for (const t of tests) {
          const c = codes[t];
          if (c === "F") fail++;
          if (c !== "." && c !== undefined) done++;
        }
        const live = running !== null && tests.includes(running);
        ctx.font = `600 ${11 + palette.grow}px ${palette.font}`;
        ctx.fillStyle = fail ? palette.fail : live || done > 0 ? palette.text : palette.muted;
        ctx.textBaseline = "middle";
        // Progress only while the suite is under way.
        const suffix = done === 0 || done === tests.length ? "" : ` ${done}/${tests.length}`;
        ctx.fillText(truncate(ctx, `${p.group.label}${suffix}`, p.lw), p.lx, p.ly - top + 7);
      }
      // Cells, but for the running one.
      for (let i = 0; i < tests.length; i++) {
        const test = tests[i];
        if (test === running) continue;
        const y = p.ty + Math.floor(i / p.cols) * pitch - top;
        if (y + cell < 0 || y > height) continue;
        ctx.fillStyle = palette[roleOf(codes[test], test, running)];
        rect(p.tx + (i % p.cols) * pitch, y);
      }
    }
  }, [prepare, geometry, fit, scroll, codes, running, palette, layout]);
  useEffect(paintSettled, [paintSettled]);

  /** The running test's pulse, the glow of fresh results and the outlines,
   * above the settled cells. True while something still moves. */
  const drawLive = useCallback(
    (now: number) => {
      const target = prepare(liveRef.current);
      if (!target || !geometry) return false;
      const { ctx, height } = target;
      const top = fit ? 0 : scroll;
      const { cell } = geometry;
      const rounded = isRounded(ctx, cell);
      const radius = cellRadius(cell);
      let animating = false;
      /** The cell's top-left corner on the canvas; null when out of view. */
      const visible = (test: number | null | undefined) => {
        const at = test == null ? undefined : cells.get(test);
        if (!at || at.y - top + cell < 0 || at.y - top > height) return null;
        return { x: at.x, y: at.y - top };
      };
      const outline = (x: number, y: number, spread: number, r: number) => {
        ctx.beginPath();
        if (rounded) ctx.roundRect(x - spread, y - spread, cell + spread * 2, cell + spread * 2, r);
        else ctx.rect(x - spread, y - spread, cell + spread * 2, cell + spread * 2);
        ctx.stroke();
      };

      const live = visible(running);
      if (live) {
        animating = true;
        ctx.globalAlpha = 0.45 + 0.55 * (0.5 + 0.5 * Math.sin(now / 260));
        ctx.fillStyle = palette.running;
        cellPainter(ctx, cell)(live.x, live.y);
        ctx.globalAlpha = 1;
      }
      for (const [test, flashed] of flashes.current) {
        const age = (now - flashed) / FLASH_MS;
        if (age >= 1) {
          flashes.current.delete(test);
          continue;
        }
        const at = visible(test);
        if (!at) continue;
        animating = true;
        const spread = 1 + age * Math.max(3, cell * 0.35);
        ctx.globalAlpha = (1 - age) * 0.85;
        ctx.strokeStyle = palette[roleOf(codes[test], test, running)];
        ctx.lineWidth = 2;
        outline(at.x, at.y, spread, radius + spread);
        ctx.globalAlpha = 1;
      }
      ctx.strokeStyle = palette.text;
      for (const test of new Set([focused, hover?.test])) {
        const at = visible(test);
        if (!at) continue;
        ctx.lineWidth = test === focused ? 2 : 1.5;
        outline(at.x, at.y, rounded ? 1.5 : 1, radius + 1);
      }
      return animating;
    },
    [prepare, geometry, cells, fit, scroll, codes, running, focused, hover?.test, palette],
  );

  // Draw now; keep animating at ~30 fps only while something pulses or glows.
  useEffect(() => {
    let frame = 0;
    let last = 0;
    const tick = (now: number) => {
      if (now - last >= 33) {
        last = now;
        if (!drawLive(now)) return;
      }
      frame = requestAnimationFrame(tick);
    };
    if (drawLive(performance.now())) frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [drawLive]);

  const hit = (clientX: number, clientY: number) => {
    const canvas = settledRef.current;
    if (!canvas || !geometry) return null;
    const bounds = canvas.getBoundingClientRect();
    const x = clientX - bounds.left;
    const y = clientY - bounds.top + (fit ? 0 : scroll);
    const { pitch, cell } = geometry;
    for (const p of geometry.placed) {
      if (y < p.ly - 2 || y > p.bottom + 2) continue;
      const col = Math.floor((x - p.tx) / pitch);
      const row = Math.floor((y - p.ty) / pitch);
      const inside = col >= 0 && col < p.cols && row >= 0 && x - p.tx - col * pitch <= cell && y - p.ty - row * pitch <= cell;
      const index = row * p.cols + col;
      const at = { x, y: y - (fit ? 0 : scroll), cx: clientX, cy: clientY };
      if (inside && index < p.group.tests.length) return { test: p.group.tests[index], group: p.group, ...at };
      if (x >= p.lx && x <= p.lx + p.lw && y >= p.ly && y <= p.ly + Math.max(p.lh, 14))
        return { test: null, group: p.group, ...at };
    }
    return null;
  };

  // Not fitted: the canvas covers the visible box (sticky) and a spacer gives
  // the scroll range, so a tall map never allocates a huge backing store.
  const total = geometry && !fit ? geometry.height + 4 : 0;
  const spacer = Math.max(0, total - Math.min(box.height, total));
  // The tooltip is fixed to the viewport: a short map must not clip it.
  const tipBelow = hover ? hover.cy < window.innerHeight - 150 : true;
  return (
    <div
      ref={boxRef}
      className={`heatmap ${fit ? "fit" : ""} ${props.className ?? ""}`}
      onScroll={(event) => setScroll(event.currentTarget.scrollTop)}
      onMouseMove={(event) => {
        const next = hit(event.clientX, event.clientY);
        setHover((old) =>
          next === null
            ? null
            : old && old.test === next.test && old.group === next.group && Math.abs(old.x - next.x) < 40
              ? old
              : next,
        );
      }}
      onMouseLeave={() => setHover(null)}
      onClick={(event) => {
        const target = hit(event.clientX, event.clientY);
        if (target?.test != null) props.onPick?.(target.test);
      }}
      style={{ cursor: hover?.test != null && props.onPick ? "pointer" : undefined }}
    >
      <div className="heatmap-view">
        <canvas ref={settledRef} />
        <canvas ref={liveRef} className="live" />
      </div>
      {!fit && <div style={{ height: spacer }} />}
      {hover && (hover.test !== null || hover.group.title) && (
        <div
          className="heat-tip"
          style={{
            left: Math.max(8, Math.min(hover.cx + 14, window.innerWidth - 316)),
            ...(tipBelow ? { top: hover.cy + 18 } : { bottom: window.innerHeight - hover.cy + 12 }),
          }}
        >
          {hover.test !== null ? props.describe(hover.test) : <span className="mono">{hover.group.title}</span>}
        </div>
      )}
    </div>
  );
}

/** The left column of a `rows` layout: status dot, suite name, counts, bar. */
function drawRowInfo(
  ctx: CanvasRenderingContext2D,
  p: Placed,
  top: number,
  codes: string,
  running: number | null,
  palette: ReturnType<typeof usePalette>,
) {
  let pass = 0;
  let fail = 0;
  let skip = 0;
  let live = false;
  for (const t of p.group.tests) {
    const c = codes[t];
    if (t === running) live = true;
    else if (c === "P") pass++;
    else if (c === "F") fail++;
    else if (c === "S") skip++;
  }
  const n = p.group.tests.length;
  const done = pass + fail + skip;
  const y = p.ly - top;
  const role: Role = live ? "running" : fail ? "fail" : done < n ? "idle" : pass ? "pass" : "skip";
  const dot = role === "idle" ? palette.muted : role === "running" ? palette.running : palette[role];
  ctx.fillStyle = dot;
  ctx.beginPath();
  ctx.arc(4, y + 9, 3.5, 0, Math.PI * 2);
  ctx.fill();
  ctx.textBaseline = "middle";
  ctx.font = `600 ${12.5 + palette.grow}px ${palette.font}`;
  ctx.fillStyle = palette.text;
  ctx.fillText(truncate(ctx, p.group.label, p.lw - 14), 14, y + 9);
  ctx.font = `${11.5 + palette.grow}px ${palette.font}`;
  ctx.fillStyle = fail ? palette.fail : palette.muted;
  const meta = `${done}/${n}${fail ? ` · ${fail} failed` : ""}${skip ? ` · ${skip} skipped` : ""}`;
  ctx.fillText(truncate(ctx, meta, p.lw - 14), 14, y + 26);
  // Proportion bar.
  const barY = y + 37;
  const barW = p.lw - 14;
  ctx.fillStyle = palette.track;
  ctx.fillRect(14, barY, barW, 3);
  let x = 14;
  for (const [count, color] of [
    [pass, palette.pass],
    [fail, palette.fail],
    [skip, palette.skip],
  ] as const) {
    const w = (count / n) * barW;
    ctx.fillStyle = color;
    ctx.fillRect(x, barY, w, 3);
    x += w;
  }
  // Divider under the row.
  ctx.fillStyle = palette.border;
  ctx.fillRect(0, p.bottom - top + ROW_GAP, p.tx + p.cols * 1000, 1);
}
