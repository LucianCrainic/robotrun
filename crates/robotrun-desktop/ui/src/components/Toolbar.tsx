import { useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ListChecks, Play, PlayCircle, RefreshCw, RotateCcw, Search, Square, Tag, TriangleAlert, Undo2, X } from "lucide-react";
import { command, reviewRun, useStore } from "../store";
import { Menu } from "./Workspace";
import { keyLabel } from "../keys";
import { canResetResults } from "../derive";

const OPERATORS = ["AND", "OR", "NOT", "(", ")"] as const;

/** The word being typed at the end of a tag expression. */
function lastWord(expression: string) {
  const match = /([^\s()]*)$/.exec(expression);
  return match ? match[1] : "";
}

export function Toolbar() {
  const s = useStore((s) => s.s)!;
  const project = useStore((s) => s.project)!;
  const focused = useStore((s) => s.focused);
  const filter = s.filter;

  // Inputs keep their own text while typed; the session's value wins otherwise.
  const [search, setSearch] = useState(filter.search);
  const [tags, setTags] = useState(filter.expression);
  const [tagsFocus, setTagsFocus] = useState(false);
  const [searchFocus, setSearchFocus] = useState(false);
  const [suggest, setSuggest] = useState(0);
  const tagInput = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!searchFocus) setSearch(filter.search);
  }, [filter.search, searchFocus]);
  useEffect(() => {
    if (!tagsFocus || !filter.editing) setTags(filter.expression);
  }, [filter.expression, filter.editing, tagsFocus]);

  const word = lastWord(tags);
  const suggestions = useMemo(() => {
    const lower = word.toLowerCase();
    if (OPERATORS.includes(word.toUpperCase() as (typeof OPERATORS)[number])) return [];
    return project.tags.filter(([tag]) => tag.toLowerCase().includes(lower)).slice(0, 40);
  }, [project.tags, word]);

  const editTags = (value: string) => {
    if (!filter.editing) command({ kind: "beginFilterEdit" });
    setTags(value);
    setSuggest(0);
    command({ kind: "setFilterField", field: "expression", value });
  };
  const insertTag = (tag: string) => {
    const quoted = /\s/.test(tag) ? tag.replace(/\s+/g, "_") : tag;
    editTags(`${tags.slice(0, tags.length - word.length)}${quoted} `);
    tagInput.current?.focus();
  };
  const appendOperator = (op: string) => {
    const base = tags.trimEnd();
    editTags(`${base}${base && op !== ")" ? " " : ""}${op}${op === "(" ? "" : " "}`);
    tagInput.current?.focus();
  };

  const run = s.run;
  const idle = !run.active;
  const hasFailures = run.failed > 0 || s.statuses.codes.includes("F");
  const selected = s.selection.selected.length;

  return (
    <div className="toolbar">
      <div className="field search-field">
        <Search size={14} />
        <input
          id="search-input"
          placeholder="Search tests"
          value={search}
          onFocus={() => setSearchFocus(true)}
          onBlur={() => setSearchFocus(false)}
          onChange={(event) => {
            setSearch(event.target.value);
            command({ kind: "setFilterField", field: "search", value: event.target.value });
          }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              setSearch("");
              command({ kind: "setFilterField", field: "search", value: "" });
            }
          }}
        />
        {search && (
          <button
            className="icon-btn"
            style={{ width: 20, height: 20 }}
            title="Clear the search"
            onClick={() => {
              setSearch("");
              command({ kind: "setFilterField", field: "search", value: "" });
            }}
          >
            <X size={12} />
          </button>
        )}
        <span className="kbd">{keyLabel("mod+K")}</span>
      </div>
      <div className="tags-field">
        <div className={`field ${filter.error && filter.editing ? "invalid" : ""}`}>
          <Tag size={14} />
          <input
            ref={tagInput}
            placeholder="Tags, e.g. smoke AND NOT slow"
            value={tags}
            spellCheck={false}
            onFocus={() => {
              setTagsFocus(true);
              if (!filter.editing) command({ kind: "beginFilterEdit" });
            }}
            onBlur={() => setTimeout(() => setTagsFocus(false), 150)}
            onChange={(event) => editTags(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setSuggest((i) => Math.min(i + 1, suggestions.length - 1));
              } else if (event.key === "ArrowUp") {
                event.preventDefault();
                setSuggest((i) => Math.max(i - 1, 0));
              } else if (event.key === "Tab" && word && suggestions[suggest]) {
                event.preventDefault();
                insertTag(suggestions[suggest][0]);
              } else if (event.key === "Enter") {
                command({ kind: "applyFilterEdit" });
                tagInput.current?.blur();
              } else if (event.key === "Escape") {
                command({ kind: "cancelFilterEdit" });
                tagInput.current?.blur();
              }
            }}
          />
        </div>
        {tagsFocus && (
          <div className="tag-suggest" onMouseDown={(event) => event.preventDefault()}>
            <div className="tag-ops">
              {OPERATORS.map((op) => (
                <button key={op} className="btn sm" onClick={() => appendOperator(op)}>
                  {op}
                </button>
              ))}
            </div>
            {suggestions.length === 0 && (
              <div style={{ padding: "6px 8px", color: "var(--muted)" }}>No matching tags</div>
            )}
            {suggestions.map(([tag, count], index) => (
              <button
                key={tag}
                className={index === suggest && word ? "on" : ""}
                onClick={() => insertTag(tag)}
              >
                <span>{tag}</span>
                <span style={{ color: "var(--subtle)" }}>{count}</span>
              </button>
            ))}
          </div>
        )}
      </div>
      <button
        className={`btn ${filter.editing ? "primary" : ""}`}
        disabled={!!filter.error || !filter.editing}
        onClick={() => command({ kind: "applyFilterEdit" })}
        title="Apply the tag expression (Enter)"
      >
        Apply
      </button>
      <button
        className="btn ghost"
        disabled={!filter.editing}
        onClick={() => command({ kind: "cancelFilterEdit" })}
        title="Restore the applied filters (Esc)"
      >
        Cancel
      </button>
      {filter.error && (
        <span className="chip error" title={filter.error} style={{ maxWidth: 280 }}>
          <TriangleAlert size={12} />
          <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>{filter.error}</span>
        </span>
      )}
      <div className="spacer" />
      <button
        className="btn primary"
        disabled={!idle}
        onClick={() => reviewRun({ kind: "reviewSelection" })}
        title={`Review and run the selected tests (${keyLabel("mod+enter")})`}
      >
        <Play size={14} />
        Run selected{selected > 0 ? ` (${selected})` : ""}
      </button>
      <button
        className="btn"
        disabled={!idle || project.tests.length === 0}
        onClick={() => reviewRun({ kind: "reviewProject" })}
        title={`Review a run of every test in the project (${keyLabel("mod+shift+A")})`}
      >
        <ListChecks size={14} />
        <span className="label">Run all</span>
      </button>
      <button
        className="btn"
        disabled={!idle || !focused}
        onClick={() => focused && reviewRun({ kind: "reviewNode", key: focused })}
        title="Run the focused test, suite or folder"
      >
        <PlayCircle size={14} />
        <span className="label">Run this</span>
      </button>
      <RerunFailed idle={idle} hasFailures={hasFailures} attempts={run.rerunFailed} />
      <button
        className={`btn ${run.active ? "danger" : ""}`}
        disabled={!run.active}
        onClick={() => command({ kind: "requestCancel" })}
        title={`Stop the active run (${keyLabel("mod+.")})`}
      >
        <Square size={13} />
        <span className="label">Stop</span>
      </button>
      <button
        className="btn ghost"
        disabled={!canResetResults(s)}
        onClick={() => command({ kind: "resetResults" })}
        title={`Reset results: clear every test's pass and fail marks; History keeps every run (${keyLabel("alt+X")})`}
      >
        <Undo2 size={13} />
        <span className="label">Reset</span>
      </button>
      <div className="divider" />
      <button
        className="icon-btn"
        disabled={run.active || run.refreshing}
        onClick={() => command({ kind: "refresh" })}
        title={`Rediscover the project (${keyLabel("alt+R")})`}
      >
        <RefreshCw size={15} className={run.refreshing ? "spin" : ""} />
      </button>
    </div>
  );
}

/** Attempts offered for automatic reruns of failures. */
const ATTEMPTS = [0, 1, 2, 3] as const;

export function attemptsLabel(attempts: number) {
  return attempts === 0 ? "Off" : attempts === 1 ? "Once" : attempts === 2 ? "Twice" : `${attempts} times`;
}

/** "Rerun failed" now, and a menu to rerun failures automatically when a run
 * ends (remembered per test suite, shared with the TUI). */
function RerunFailed(props: { idle: boolean; hasFailures: boolean; attempts: number }) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const auto = props.attempts > 0;
  return (
    <div className="split-btn">
      <button
        className={`btn ${props.hasFailures && props.idle ? "danger-outline" : ""}`}
        disabled={!props.idle}
        onClick={() => reviewRun({ kind: "reviewFailed" })}
        title="Rerun the failed tests of the shown run"
      >
        <RotateCcw size={14} />
        <span className="label">Rerun failed</span>
      </button>
      <button
        ref={anchor}
        className={`btn split-more ${auto ? "auto-on" : ""} ${open ? "on" : ""}`}
        aria-haspopup="menu"
        aria-label="Rerun failures automatically"
        title={auto ? `Failures are rerun automatically (${attemptsLabel(props.attempts).toLowerCase()})` : "Rerun failures automatically when a run ends"}
        onClick={() => setOpen(!open)}
      >
        {auto && <span className="auto-badge">auto ×{props.attempts}</span>}
        <ChevronDown size={13} />
      </button>
      {open && (
        <Menu anchor={anchor} onClose={() => setOpen(false)}>
          <div className="menu-label">Rerun failures automatically</div>
          <div className="menu-note">
            When a run ends with failures, run just the failed tests again, up to this many times. Tests that pass on a rerun
            count as passed.
          </div>
          {ATTEMPTS.map((attempts) => (
            <button
              key={attempts}
              role="menuitemradio"
              aria-checked={props.attempts === attempts}
              onClick={() => {
                command({ kind: "setRerunFailed", attempts });
                setOpen(false);
              }}
            >
              {props.attempts === attempts ? <Check size={14} /> : <span style={{ width: 14 }} />}
              {attemptsLabel(attempts)}
              {attempts > 0 && <span className="end hint">up to {attempts}×</span>}
            </button>
          ))}
        </Menu>
      )}
    </div>
  );
}
