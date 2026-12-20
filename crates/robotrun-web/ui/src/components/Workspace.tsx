// The main window's panes around the tabs (details, console, results…):
// each of the explorer, the dashboard and the failures feed sits in one of
// four docks — a column left or right of the tabs, or a strip above or below
// them — or is hidden. Panes sharing a dock split it (a column stacks them, a
// strip sets them side by side). A pane moves by dragging its grip onto a
// dock, or from the grip's menu; both write the layout to the preferences.
import { createContext, Fragment, type ReactNode, useContext, useEffect, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  Check,
  EyeOff,
  GripVertical,
  PanelBottom,
  PanelLeft,
  PanelRight,
  PanelTop,
  Settings2,
} from "lucide-react";
import { type Dock, DOCKS, PANE_NAMES, type PaneId, type Prefs, setPrefs, usePrefs } from "../prefs";
import { setView } from "../store";
import { Dashboard } from "./Dashboard";
import { ErrorBoundary } from "./ErrorBoundary";
import { Explorer } from "./Explorer";
import { Failures } from "./Failures";
import { Gutter } from "./Gutter";
import { Tabs } from "./Tabs";

export const DOCK_NAMES: Record<Dock, string> = { left: "Left", top: "Top", bottom: "Bottom", right: "Right" };
export const DOCK_ICONS = { left: PanelLeft, top: PanelTop, bottom: PanelBottom, right: PanelRight };

const LIMITS: Record<Dock, [number, number]> = { left: [220, 760], right: [220, 760], top: [120, 1400], bottom: [120, 1400] };

/** The panes of each dock, in order, leaving out hidden ones. */
export function docked(prefs: Pick<Prefs, "layout">): Record<Dock, PaneId[]> {
  const out: Record<Dock, PaneId[]> = { left: [], top: [], bottom: [], right: [] };
  for (const pane of prefs.layout.order) {
    if (!prefs.layout.hidden.includes(pane)) out[prefs.layout.dock[pane]].push(pane);
  }
  return out;
}

/** Move a pane to a dock (last in it), showing it if it was hidden. */
export function movePane(pane: PaneId, dock: Dock) {
  setPrefs((p) => ({
    layout: {
      dock: { ...p.layout.dock, [pane]: dock },
      order: [...p.layout.order.filter((x) => x !== pane), pane],
      hidden: p.layout.hidden.filter((x) => x !== pane),
    },
  }));
}

export function setPaneHidden(pane: PaneId, hidden: boolean) {
  setPrefs((p) => ({
    layout: {
      ...p.layout,
      hidden: hidden ? [...new Set([...p.layout.hidden, pane])] : p.layout.hidden.filter((x) => x !== pane),
    },
  }));
}

/** Swap a pane with its neighbour in the same dock. */
export function shiftPane(pane: PaneId, step: -1 | 1) {
  setPrefs((p) => {
    const mates = docked(p)[p.layout.dock[pane]];
    const neighbour = mates[mates.indexOf(pane) + step];
    if (!neighbour) return {};
    const order = [...p.layout.order];
    const a = order.indexOf(pane);
    const b = order.indexOf(neighbour);
    [order[a], order[b]] = [order[b], order[a]];
    return { layout: { ...p.layout, order } };
  });
}

function setSize(key: string, value: number) {
  setPrefs((p) => ({ sizes: { ...p.sizes, [key]: value } }));
}

// ---- dragging a pane onto a dock ----

interface DragState {
  pane: PaneId;
  target: Dock | null;
}
const DragContext = createContext<{
  drag: DragState | null;
  setDrag: (drag: DragState | null) => void;
  area: React.RefObject<HTMLDivElement | null>;
} | null>(null);
const PaneContext = createContext<PaneId | null>(null);

/** Which dock a point over the workspace drops on: the outer fifths are the
 * columns, the middle is split between the strips above and below. */
function dropTarget(area: DOMRect, x: number, y: number): Dock | null {
  if (x < area.left || x > area.right || y < area.top || y > area.bottom) return null;
  const edge = Math.min(area.width * 0.2, 280);
  if (x < area.left + edge) return "left";
  if (x > area.right - edge) return "right";
  return y < area.top + area.height / 2 ? "top" : "bottom";
}

export function Workspace({ narrow }: { narrow: boolean }) {
  const prefs = usePrefs();
  const [drag, setDrag] = useState<DragState | null>(null);
  const area = useRef<HTMLDivElement>(null);
  const docks = docked(prefs);
  // Focus modes (⌘⇧↩): "tall" folds the strips away, "full" every dock.
  if (prefs.pane !== "split") {
    docks.top = [];
    docks.bottom = [];
  }
  if (prefs.pane === "full") {
    docks.left = [];
    docks.right = [];
  }
  // A narrow window keeps one column (the explorer's, else the left one):
  // the other column's panes join it rather than vanish.
  if (narrow && docks.left.length && docks.right.length) {
    if (docks.right.includes("explorer")) {
      docks.right = [...docks.right, ...docks.left];
      docks.left = [];
    } else {
      docks.left = [...docks.left, ...docks.right];
      docks.right = [];
    }
  }
  const { sizes } = prefs;
  const size = (dock: Dock) => {
    const [min, max] = LIMITS[dock];
    const value = Math.min(max, Math.max(min, sizes[dock] ?? 300));
    return dock === "left" || dock === "right" ? Math.min(value, Math.max(220, window.innerWidth * 0.34)) : value;
  };
  const resize = (dock: Dock, delta: number) => {
    const [min, max] = LIMITS[dock];
    setSize(dock, Math.min(max, Math.max(min, size(dock) + delta)));
  };

  return (
    <DragContext.Provider value={{ drag, setDrag, area }}>
      <div className={`columns ${drag ? "dragging-pane" : ""}`} ref={area}>
        {docks.left.length > 0 && (
          <>
            <DockArea dock="left" panes={docks.left} style={{ width: size("left"), flex: "none" }} />
            <Gutter onDrag={(dx) => resize("left", dx)} />
          </>
        )}
        <div className="column center">
          {docks.top.length > 0 && (
            <>
              <DockArea dock="top" panes={docks.top} style={{ height: size("top"), flex: "none" }} />
              <Gutter horizontal onDrag={(dy) => resize("top", dy)} />
            </>
          )}
          <ErrorBoundary name="tab pane">
            <Tabs />
          </ErrorBoundary>
          {docks.bottom.length > 0 && (
            <>
              <Gutter horizontal onDrag={(dy) => resize("bottom", -dy)} />
              <DockArea dock="bottom" panes={docks.bottom} style={{ height: size("bottom"), flex: "none" }} />
            </>
          )}
        </div>
        {docks.right.length > 0 && (
          <>
            <Gutter onDrag={(dx) => resize("right", -dx)} />
            <DockArea dock="right" panes={docks.right} style={{ width: size("right"), flex: "none" }} />
          </>
        )}
        {drag && <DropZones target={drag.target} pane={drag.pane} />}
      </div>
    </DragContext.Provider>
  );
}

function DockArea({ dock, panes, style }: { dock: Dock; panes: PaneId[]; style: React.CSSProperties }) {
  const sizes = usePrefs((p) => p.sizes);
  const ref = useRef<HTMLDivElement>(null);
  const column = dock === "left" || dock === "right";
  const share = (pane: PaneId) => sizes[`share.${pane}`] ?? 1;
  // Dragging the divider between two panes moves share from one to the other.
  const divide = (before: PaneId, after: PaneId, delta: number) => {
    const box = ref.current?.getBoundingClientRect();
    if (!box) return;
    const total = panes.reduce((sum, p) => sum + share(p), 0);
    const length = column ? box.height : box.width;
    const moved = (delta / Math.max(1, length)) * total;
    const floor = total * 0.12;
    const a = share(before) + moved;
    const b = share(after) - moved;
    if (a < floor || b < floor) return;
    setPrefs((p) => ({ sizes: { ...p.sizes, [`share.${before}`]: a, [`share.${after}`]: b } }));
  };
  return (
    <div ref={ref} className={`dock dock-${dock}`} style={{ ...style, flexDirection: column ? "column" : "row" }}>
      {panes.map((pane, i) => (
        <Fragment key={pane}>
          {i > 0 && <Gutter horizontal={column} onDrag={(d) => divide(panes[i - 1], pane, d)} />}
          <div className="column" style={{ flex: `${share(pane)} 1 0` }}>
            <PaneContext.Provider value={pane}>
              <ErrorBoundary name={PANE_NAMES[pane].toLowerCase()}>{paneView(pane)}</ErrorBoundary>
            </PaneContext.Provider>
          </div>
        </Fragment>
      ))}
    </div>
  );
}

function paneView(pane: PaneId): ReactNode {
  switch (pane) {
    case "explorer":
      return <Explorer />;
    case "dashboard":
      return <Dashboard />;
    case "failures":
      return <Failures />;
  }
}

function DropZones({ target, pane }: { target: Dock | null; pane: PaneId }) {
  return (
    <div className="drop-zones" aria-hidden>
      {DOCKS.map((dock) => {
        const Icon = DOCK_ICONS[dock];
        return (
          <div key={dock} className={`drop-zone ${dock} ${target === dock ? "on" : ""}`}>
            <span>
              <Icon size={16} />
              {target === dock ? `Move the ${PANE_NAMES[pane].toLowerCase()} here` : DOCK_NAMES[dock]}
            </span>
          </div>
        );
      })}
    </div>
  );
}

/** The pane's grip, placed in its header: drag it onto a dock, or click it
 * for the pane menu. */
export function PaneGrip() {
  const pane = useContext(PaneContext);
  const context = useContext(DragContext);
  const prefs = usePrefs();
  const [menu, setMenu] = useState(false);
  const start = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  if (!pane || !context) return null;
  const { drag, setDrag, area } = context;
  const dock = prefs.layout.dock[pane];
  const mates = docked(prefs)[dock];
  const index = mates.indexOf(pane);
  const column = dock === "left" || dock === "right";

  return (
    <div className="pane-grip-wrap">
      <button
        ref={button}
        className={`icon-btn pane-grip ${menu ? "on" : ""}`}
        title={`${PANE_NAMES[pane]}: drag to move, click for options`}
        aria-label={`${PANE_NAMES[pane]} options`}
        aria-haspopup="menu"
        aria-expanded={menu}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          start.current = { x: event.clientX, y: event.clientY, moved: false };
        }}
        onPointerMove={(event) => {
          const s = start.current;
          if (!s) return;
          if (!s.moved && Math.hypot(event.clientX - s.x, event.clientY - s.y) < 5) return;
          s.moved = true;
          const box = area.current?.getBoundingClientRect();
          const target = box ? dropTarget(box, event.clientX, event.clientY) : null;
          if (!drag || drag.target !== target) setDrag({ pane, target });
          document.body.style.cursor = "grabbing";
        }}
        onPointerUp={() => {
          const s = start.current;
          start.current = null;
          document.body.style.cursor = "";
          if (s?.moved) {
            if (drag?.target) movePane(pane, drag.target);
            setDrag(null);
          } else setMenu((open) => !open);
        }}
        onPointerCancel={() => {
          start.current = null;
          document.body.style.cursor = "";
          setDrag(null);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            setMenu((open) => !open);
          }
        }}
      >
        <GripVertical size={15} />
      </button>
      {menu && (
        <Menu anchor={button} onClose={() => setMenu(false)}>
          <div className="menu-label">Dock {PANE_NAMES[pane].toLowerCase()}</div>
          {DOCKS.map((d) => {
            const Icon = DOCK_ICONS[d];
            return (
              <button key={d} role="menuitemradio" aria-checked={dock === d} onClick={() => movePane(pane, d)}>
                <Icon size={14} /> {DOCK_NAMES[d]}
                {dock === d && <Check size={14} className="end" />}
              </button>
            );
          })}
          {mates.length > 1 && (
            <>
              <div className="menu-sep" />
              <button role="menuitem" disabled={index === 0} onClick={() => shiftPane(pane, -1)}>
                {column ? <ArrowUp size={14} /> : <ArrowLeft size={14} />} Move {column ? "up" : "left"}
              </button>
              <button role="menuitem" disabled={index === mates.length - 1} onClick={() => shiftPane(pane, 1)}>
                {column ? <ArrowDown size={14} /> : <ArrowRight size={14} />} Move {column ? "down" : "right"}
              </button>
            </>
          )}
          <div className="menu-sep" />
          <button role="menuitem" onClick={() => setPaneHidden(pane, true)}>
            <EyeOff size={14} /> Hide pane
          </button>
          <button role="menuitem" onClick={() => setView({ settings: true, settingsSection: "layout" })}>
            <Settings2 size={14} /> Layout settings…
          </button>
        </Menu>
      )}
    </div>
  );
}

/** A small popup menu under `anchor`; closes on Escape, a click outside or
 * a choice. */
export function Menu(props: {
  anchor: React.RefObject<HTMLElement | null>;
  onClose: () => void;
  children: ReactNode;
  align?: "left" | "right";
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);
  const close = useRef(props.onClose);
  close.current = props.onClose;
  useEffect(() => {
    const anchor = props.anchor.current?.getBoundingClientRect();
    const menu = ref.current?.getBoundingClientRect();
    if (!anchor || !menu) return;
    const left =
      props.align === "left"
        ? Math.min(anchor.left, window.innerWidth - menu.width - 8)
        : Math.max(8, anchor.right - menu.width);
    const below = anchor.bottom + 4;
    const top = below + menu.height > window.innerHeight - 8 ? Math.max(8, anchor.top - menu.height - 4) : below;
    setPosition({ top, left });
    ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [props.anchor, props.align]);
  useEffect(() => {
    const onDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!ref.current?.contains(target) && !props.anchor.current?.contains(target)) close.current();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        close.current();
        props.anchor.current?.focus();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const items = [...(ref.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
        const at = items.indexOf(document.activeElement as HTMLButtonElement);
        const next = items[(at + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length];
        next?.focus();
      }
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [props.anchor]);
  return (
    <div
      ref={ref}
      className="menu"
      role="menu"
      style={position ? { top: position.top, left: position.left } : { visibility: "hidden", top: 0, left: 0 }}
      onClick={(event) => {
        if ((event.target as HTMLElement).closest("button")) close.current();
      }}
    >
      {props.children}
    </div>
  );
}
