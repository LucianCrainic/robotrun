import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  FileCode,
  Folder,
  ListChecks,
  ListTree,
  SearchX,
  X,
} from "lucide-react";
import type { NodeView, Scope } from "../protocol";
import { rowHeight, usePrefs } from "../prefs";
import { command, focusNode, groupRole, reviewRun, send, testRole, useStore } from "../store";
import { PaneGrip } from "./Workspace";

const SCOPES: { value: Scope; label: string }[] = [
  { value: "selectedMatching", label: "Selected matching tests" },
  { value: "selected", label: "Explicit selection" },
  { value: "matching", label: "All matching tests" },
  { value: "project", label: "Whole project" },
];

/** How long the tree stays where the user scrolled it before it follows the
 * running test again. */
const FOLLOW_PAUSE_MS = 2000;

export function Explorer() {
  const project = useStore((s) => s.project)!;
  const s = useStore((s) => s.s)!;
  const focused = useStore((s) => s.focused);
  const reveal = useStore((s) => s.reveal);
  const scroller = useRef<HTMLDivElement>(null);
  const visible = s.tree.visible;
  const expanded = useMemo(() => new Set(s.tree.expanded), [s.tree.expanded]);
  const selected = useMemo(() => new Set(s.selection.selected), [s.selection.selected]);
  const flashes = useFlashes();
  const height = usePrefs(rowHeight);
  const followRunning = usePrefs((p) => p.followRunning);

  const virtual = useVirtualizer({
    count: visible.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => height,
    overscan: 12,
  });
  useEffect(() => virtual.measure(), [height]); // eslint-disable-line react-hooks/exhaustive-deps

  const focusedRow = useMemo(
    () => (focused ? visible.findIndex((n) => project.nodes[n].key === focused) : -1),
    [focused, visible, project.nodes],
  );
  useEffect(() => {
    if (focusedRow >= 0) virtual.scrollToIndex(focusedRow, { align: "center" });
    // Only when asked to reveal, not on every focus change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reveal]);

  // During a run, follow the running test (Settings → Explorer & map), but
  // not against a user who is scrolling: each update would pull the tree back
  // and mount a screenful of rows that the next wheel tick throws away.
  const running = s.statuses.running;
  const scrolledAt = useRef(-Infinity);
  const userScrolled = () => {
    scrolledAt.current = performance.now();
  };
  useEffect(() => {
    if (!followRunning || running === null || !s.run.active) return;
    if (performance.now() - scrolledAt.current < FOLLOW_PAUSE_MS) return;
    const row = visible.findIndex((n) => project.nodes[n].kind === "test" && project.nodes[n].tests[0] === running);
    if (row >= 0) virtual.scrollToIndex(row, { align: "auto" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running, followRunning]);

  const checkState = (node: NodeView) => {
    let count = 0;
    for (const test of node.tests) if (selected.has(test)) count++;
    return count === 0 ? "none" : count === node.tests.length ? "all" : "partial";
  };

  const onKey = (event: React.KeyboardEvent) => {
    if (visible.length === 0) return;
    userScrolled();
    const row = Math.max(0, focusedRow);
    const node = project.nodes[visible[row]];
    const move = (to: number) => {
      const next = Math.min(visible.length - 1, Math.max(0, to));
      focusNode(project.nodes[visible[next]].key);
      virtual.scrollToIndex(next, { align: "auto" });
    };
    switch (event.key) {
      case "ArrowDown":
        move(focusedRow < 0 ? 0 : row + 1);
        break;
      case "ArrowUp":
        move(row - 1);
        break;
      case "PageDown":
        move(row + 15);
        break;
      case "PageUp":
        move(row - 15);
        break;
      case "Home":
        move(0);
        break;
      case "End":
        move(visible.length - 1);
        break;
      case "ArrowRight":
        if (node.kind !== "test" && !expanded.has(visible[row])) {
          command({ kind: "setExpanded", key: node.key, expanded: true });
        } else move(row + 1);
        break;
      case "ArrowLeft":
        if (node.kind !== "test" && expanded.has(visible[row])) {
          command({ kind: "setExpanded", key: node.key, expanded: false });
        } else {
          // To the parent group.
          for (let up = row - 1; up >= 0; up--) {
            if (project.nodes[visible[up]].depth < node.depth) return move(up);
          }
        }
        break;
      case " ":
        command({ kind: "toggleSelection", key: node.key });
        break;
      case "Enter":
        reviewRun({ kind: "reviewNode", key: node.key });
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const filtered = s.tree.matching.length !== project.tests.length;
  const scopeIndex = SCOPES.findIndex((x) => x.value === s.selection.scope);

  return (
    <div className="panel">
      <div className="panel-header">
        <ListTree size={16} />
        <span className="title">Explorer</span>
        <span className="count">
          {filtered ? `${s.tree.matching.length} / ${project.tests.length}` : project.tests.length}
        </span>
        <div className="spacer" />
        <button
          className="icon-btn"
          title="Select every matching test"
          disabled={s.tree.matching.length === 0}
          onClick={() => command({ kind: "selectAllMatching" })}
        >
          <ListChecks size={15} />
        </button>
        <button
          className="icon-btn"
          title="Clear the selection"
          disabled={selected.size === 0}
          onClick={() => command({ kind: "clearSelection" })}
        >
          <X size={15} />
        </button>
        <button className="icon-btn" title="Expand every group" onClick={() => command({ kind: "expandAll" })}>
          <ChevronsUpDown size={15} />
        </button>
        <button className="icon-btn" title="Collapse every group" onClick={() => command({ kind: "collapseAll" })}>
          <ChevronsDownUp size={15} />
        </button>
        <PaneGrip />
      </div>
      <div className="subbar">
        <span>
          {selected.size === 0
            ? "Nothing selected"
            : `${selected.size} selected · ${s.selection.selectedMatching} matching`}
        </span>
        <div className="spacer" />
        <button
          className="link"
          title="What Run selected runs — click to change"
          onClick={() => send({ type: "setScope", scope: SCOPES[(scopeIndex + 1) % SCOPES.length].value })}
        >
          Scope: {s.selection.scopeLabel}
        </button>
      </div>
      {visible.length === 0 ? (
        <div className="empty">
          <SearchX size={28} />
          <strong>No tests match</strong>
          <span>Adjust the search or tag expression.</span>
        </div>
      ) : (
        <div
          className="tree"
          ref={scroller}
          tabIndex={0}
          onKeyDown={onKey}
          onWheel={userScrolled}
          onTouchMove={userScrolled}
          // The scrollbar: held down, it is still scrolling.
          onPointerMove={(event) => event.buttons !== 0 && userScrolled()}
          onPointerDown={userScrolled}
          role="tree"
          aria-label="Tests"
        >
          <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
            {virtual.getVirtualItems().map((item) => {
              const index = visible[item.index];
              const node = project.nodes[index];
              const group = node.kind !== "test";
              const role = group ? groupRole(s, node.tests) : testRole(s, node.tests[0]);
              const check = checkState(node);
              const isOpen = expanded.has(index);
              const code = node.codeEnd > 0 ? node.label.slice(0, node.codeEnd) : null;
              const title = node.label.slice(node.titleStart);
              const flash = !group && flashes.has(node.tests[0]);
              return (
                <div
                  key={node.key}
                  role="treeitem"
                  aria-expanded={group ? isOpen : undefined}
                  aria-selected={focused === node.key}
                  className={`row role-${role} ${group ? "group" : ""} ${focused === node.key ? "focused" : ""} ${flash ? "flash" : ""}`}
                  style={{ top: item.start, paddingLeft: 6 + node.depth * 14 }}
                  onClick={() => focusNode(node.key)}
                  onDoubleClick={() =>
                    group ? command({ kind: "toggleExpanded", key: node.key }) : reviewRun({ kind: "reviewNode", key: node.key })
                  }
                  title={group ? undefined : `${project.tests[node.tests[0]].suite} · ${project.tests[node.tests[0]].name}`}
                >
                  {group ? (
                    <button
                      className="chev"
                      aria-label={`${isOpen ? "Collapse" : "Expand"} ${title || node.label}`}
                      onClick={(event) => {
                        event.stopPropagation();
                        command({ kind: "toggleExpanded", key: node.key });
                      }}
                    >
                      {isOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                    </button>
                  ) : (
                    <span className="chev none" />
                  )}
                  <button
                    className={`check ${check}`}
                    role="checkbox"
                    aria-label={`Select ${title || node.label}`}
                    aria-checked={check === "all" ? true : check === "partial" ? "mixed" : false}
                    onClick={(event) => {
                      event.stopPropagation();
                      command({ kind: "toggleSelection", key: node.key });
                    }}
                  >
                    {check === "all" && <Check size={11} strokeWidth={3} />}
                    {check === "partial" && <span className="bar" />}
                  </button>
                  <span className={`dot role-dot ${role === "running" ? "pulse" : ""}`} />
                  {node.kind === "directory" && <Folder size={14} className="glyph" />}
                  {node.kind === "suite" && <FileCode size={14} className="glyph" />}
                  {code && <span className="code">{code}</span>}
                  <span className="label">{title || node.label}</span>
                  {group && <span className="n">{node.tests.length}</span>}
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}

/** Tests whose status just changed, for a short highlight. */
function useFlashes() {
  const codes = useStore((s) => s.s?.statuses.codes ?? "");
  const previous = useRef(codes);
  const [flashing, setFlashing] = useState<Set<number>>(new Set());
  useEffect(() => {
    const before = previous.current;
    previous.current = codes;
    if (before.length !== codes.length) return;
    const changed = new Set<number>();
    for (let i = 0; i < codes.length; i++) if (codes[i] !== before[i] && codes[i] !== ".") changed.add(i);
    if (changed.size === 0 || changed.size > 200) return;
    setFlashing(changed);
    const id = setTimeout(() => setFlashing(new Set()), 900);
    return () => clearTimeout(id);
  }, [codes]);
  return flashing;
}
