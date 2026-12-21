// The "Run environment" settings section (ADR 0003 D2): environment variables
// and Robot Framework settings that RobotRun applies to the test process only,
// in two layers: the next run (kept in memory, taken by the next run you
// start) and every run (saved with the project). Nothing here changes the
// virtual environment, a project file or RobotRun's own environment.
//
// The host masks sensitive values (names with PASSWORD, TOKEN, SECRET, KEY…):
// they arrive as MASK and can be sent back as MASK to keep them, so a secret
// is never shown again once saved.
import { useEffect, useMemo, useState } from "react";
import { Eye, EyeOff, Lock, Plus, RotateCcw, Search, Trash2, X } from "lucide-react";
import { MASK, type EnvEntryView, type OverrideScope, type Overrides, type SettingRow } from "../protocol";
import { command, send, useStore } from "../store";
import { Row, Section, Segmented, Switch } from "./Settings";

const SCOPE_NAMES: Record<OverrideScope, string> = { run: "Next run", persistent: "Every run" };
const ORIGIN_NAMES: Record<EnvEntryView["origin"], string> = {
  inherited: "Inherited",
  persistent: "Every run",
  run: "Next run",
  managed: "RobotRun",
};

/** The host's heuristic (core `overrides::is_sensitive`), so a value typed
 * for a new secret is hidden as it is typed; the host masks what it sends. */
export function looksSensitive(name: string): boolean {
  const upper = name.toUpperCase();
  if (["PASSWORD", "PASSWD", "SECRET", "TOKEN", "CREDENTIAL"].some((marker) => upper.includes(marker))) return true;
  const words = name
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .map((word) => word.toUpperCase());
  const WORDS = ["PASS", "PASSPHRASE", "SECRETS", "KEY", "APIKEY", "AUTH", "COOKIE", "SESSION", "PRIVATE"];
  return words.some((word) => WORDS.includes(word));
}

/** A copy of `layer` changed by `edit`, sent as the scope's new layer. */
function update(scope: OverrideScope, layer: Overrides, edit: (next: Required<Overrides>) => void) {
  const next: Required<Overrides> = {
    env: { ...(layer.env ?? {}) },
    unsetEnv: [...(layer.unsetEnv ?? [])],
    variables: { ...(layer.variables ?? {}) },
    loglevel: layer.loglevel ?? null,
    logTitle: layer.logTitle ?? null,
    reportTitle: layer.reportTitle ?? null,
    splitLog: layer.splitLog ?? null,
    include: [...(layer.include ?? [])],
    exclude: [...(layer.exclude ?? [])],
    pythonpath: [...(layer.pythonpath ?? [])],
    listeners: [...(layer.listeners ?? [])],
    extraArgs: [...(layer.extraArgs ?? [])],
  };
  edit(next);
  command({ kind: "setOverrides", scope, overrides: next });
}

export function RunEnvironmentSection() {
  const overrides = useStore((s) => s.s?.overrides);
  const configured = useStore((s) => s.configured);
  const [scope, setScope] = useState<OverrideScope>("run");
  if (!configured || !overrides) {
    return (
      <div className="set-stack">
        <Section title="Run environment" intro="Open a test suite to set the environment and Robot Framework options of its runs.">
          <></>
        </Section>
      </div>
    );
  }
  const layer = overrides[scope];
  const { counts } = overrides;
  return (
    <div className="set-stack">
      <Section
        title="Run environment"
        intro={
          <>
            What the test process gets, on top of what RobotRun inherits and the <span className="mono">[robot]</span> configuration.
            Changes apply to the test process only: never to the virtual environment, project files or your shell. Later layers win:
            inherited, then configuration, then <b>every run</b>, then <b>next run</b>.
          </>
        }
        actions={
          <>
            <button
              className="btn sm"
              disabled={counts.run === 0}
              title="Clear the overrides of the next run"
              onClick={() => command({ kind: "resetOverrides", scope: "run" })}
            >
              <RotateCcw size={13} /> Clear next run
            </button>
            <button
              className="btn sm"
              disabled={counts.persistent === 0}
              title="Clear the overrides saved for every run of this project"
              onClick={() => command({ kind: "resetOverrides", scope: "persistent" })}
            >
              <RotateCcw size={13} /> Clear every run
            </button>
            <button
              className="btn sm danger-outline"
              disabled={counts.run + counts.persistent === 0}
              title="Clear both layers: runs use the configuration as it is"
              onClick={() => command({ kind: "resetOverrides", scope: null })}
            >
              Restore original
            </button>
          </>
        }
      >
        <Row
          label="Change"
          hint={
            scope === "run"
              ? "Kept in memory for the next run you start (and its automatic reruns), then cleared."
              : "Saved with the project and used by every run, in the GUI and the TUI, until cleared."
          }
        >
          <Segmented
            label="Overrides to change"
            value={scope}
            onChange={setScope}
            options={[
              ["run", `Next run${counts.run ? ` · ${counts.run}` : ""}`],
              ["persistent", `Every run${counts.persistent ? ` · ${counts.persistent}` : ""}`],
            ]}
          />
        </Row>
        {overrides.active && (
          <div className="hint override-note">The active run took its next-run overrides: the next run has none unless you set them again.</div>
        )}
      </Section>
      <EnvironmentVariables scope={scope} layer={layer} />
      <RobotSettings scope={scope} layer={layer} rows={overrides.settings} />
    </div>
  );
}

// ---- environment variables ----

function EnvironmentVariables(props: { scope: OverrideScope; layer: Overrides }) {
  const { scope, layer } = props;
  const entries = useStore((s) => s.runEnvironment);
  const version = useStore((s) => JSON.stringify(s.s?.overrides.persistent) + JSON.stringify(s.s?.overrides.run));
  const [query, setQuery] = useState("");
  const [onlyChanged, setOnlyChanged] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  // Asked for when shown and after each change: it reads RobotRun's own environment.
  useEffect(() => send({ type: "runEnvironment" }), [version]);
  const shown = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return (entries ?? []).filter(
      (entry) =>
        (!onlyChanged || entry.origin !== "inherited") &&
        (!needle || entry.name.toLowerCase().includes(needle) || (!entry.sensitive && (entry.value ?? "").toLowerCase().includes(needle))),
    );
  }, [entries, query, onlyChanged]);
  const setVar = (name: string, value: string | null) =>
    update(scope, layer, (next) => {
      if (value === null) {
        delete next.env[name];
        if (!next.unsetEnv.includes(name)) next.unsetEnv.push(name);
      } else {
        next.env[name] = value;
        next.unsetEnv = next.unsetEnv.filter((n) => n !== name);
      }
    });
  const resetVar = (name: string) =>
    update(scope, layer, (next) => {
      delete next.env[name];
      next.unsetEnv = next.unsetEnv.filter((n) => n !== name);
    });
  return (
    <Section
      title="Environment variables"
      intro={`The next run's environment. Set, change or unset a variable for the ${SCOPE_NAMES[scope].toLowerCase()}; RobotRun's own variables (VIRTUAL_ENV, the environment's PATH entry, ROBOT_OPTIONS) stay as RobotRun sets them.`}
    >
      <AddVariable key={scope} onAdd={(name, value) => setVar(name, value)} />
      <div className="field-row env-filter">
        <label className="field">
          <Search size={13} />
          <input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Filter by name or value" aria-label="Filter environment variables" />
          {query && (
            <button className="icon-btn" aria-label="Clear the filter" onClick={() => setQuery("")}>
              <X size={12} />
            </button>
          )}
        </label>
        <label className="inline-switch">
          <Switch label="Only overridden" on={onlyChanged} onChange={setOnlyChanged} /> Only overridden
        </label>
      </div>
      <div className="env-table" role="table" aria-label="Environment of the next run">
        {entries === null && <div className="hint">Reading the environment…</div>}
        {entries !== null && shown.length === 0 && <div className="hint">No variable matches.</div>}
        {shown.map((entry) => {
          const change = entry[scope];
          const editable = entry.origin !== "managed";
          return (
            <div key={entry.name} role="row" className={`env-row ${entry.value === null ? "unset" : ""}`}>
              <div role="cell" className="env-name mono" title={entry.name}>
                {entry.sensitive && <Lock size={11} aria-label="Sensitive: its value is hidden" />} {entry.name}
              </div>
              <div role="cell" className="env-value mono">
                {editing === entry.name ? (
                  <ValueEditor
                    initial={entry.sensitive ? "" : (entry.value ?? "")}
                    sensitive={entry.sensitive}
                    onDone={(value) => {
                      setEditing(null);
                      if (value !== null) setVar(entry.name, value);
                    }}
                  />
                ) : entry.value === null ? (
                  <span className="hint">unset</span>
                ) : (
                  <span title={entry.sensitive ? "Hidden" : entry.value}>{entry.value}</span>
                )}
                {entry.origin !== "inherited" && entry.inherited !== null && editing !== entry.name && (
                  <div className="hint" title={entry.sensitive ? "Hidden" : entry.inherited}>
                    was {entry.inherited}
                  </div>
                )}
              </div>
              <div role="cell">
                <span className={`chip origin-${entry.origin}`}>{ORIGIN_NAMES[entry.origin]}</span>
              </div>
              <div role="cell" className="env-actions">
                {editable && (
                  <>
                    <button className="btn sm ghost" onClick={() => setEditing(entry.name)} title={`Set for the ${SCOPE_NAMES[scope].toLowerCase()}`}>
                      Set
                    </button>
                    {entry.value !== null && (
                      <button className="btn sm ghost" onClick={() => setVar(entry.name, null)} title={`Unset for the ${SCOPE_NAMES[scope].toLowerCase()}`}>
                        Unset
                      </button>
                    )}
                    {change && (
                      <button
                        className="icon-btn"
                        aria-label={`Reset ${entry.name} in ${SCOPE_NAMES[scope].toLowerCase()}`}
                        title={`Remove this ${SCOPE_NAMES[scope].toLowerCase()} override`}
                        onClick={() => resetVar(entry.name)}
                      >
                        <RotateCcw size={13} />
                      </button>
                    )}
                  </>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </Section>
  );
}

function AddVariable(props: { onAdd: (name: string, value: string) => void }) {
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [reveal, setReveal] = useState(false);
  const invalid = name !== "" && (/[=\s]/.test(name) || name === "VIRTUAL_ENV" || name.endsWith("ROBOT_OPTIONS"));
  const hidden = looksSensitive(name) && !reveal;
  const add = () => {
    if (!name || invalid) return;
    props.onAdd(name, value);
    setName("");
    setValue("");
    setReveal(false);
  };
  return (
    <form
      className="field-row env-add"
      onSubmit={(event) => {
        event.preventDefault();
        add();
      }}
    >
      <label className={`field ${invalid ? "invalid" : ""}`}>
        <input className="mono" value={name} onChange={(event) => setName(event.target.value)} placeholder="NAME" aria-label="Variable name" spellCheck={false} />
      </label>
      <label className="field">
        <input
          className="mono"
          type={hidden ? "password" : "text"}
          value={value}
          onChange={(event) => setValue(event.target.value)}
          placeholder="value"
          aria-label="Variable value"
          autoComplete="off"
          spellCheck={false}
        />
        {looksSensitive(name) && (
          <button type="button" className="icon-btn" aria-label={reveal ? "Hide the value" : "Show the value"} onClick={() => setReveal(!reveal)}>
            {reveal ? <EyeOff size={13} /> : <Eye size={13} />}
          </button>
        )}
      </label>
      <button className="btn sm primary" type="submit" disabled={!name || invalid}>
        <Plus size={13} /> Set
      </button>
    </form>
  );
}

function ValueEditor(props: { initial: string; sensitive: boolean; onDone: (value: string | null) => void }) {
  const [value, setValue] = useState(props.initial);
  return (
    <form
      className="field-row"
      onSubmit={(event) => {
        event.preventDefault();
        props.onDone(value);
      }}
    >
      <label className="field">
        <input
          autoFocus
          className="mono"
          type={props.sensitive ? "password" : "text"}
          value={value}
          placeholder={props.sensitive ? "New value" : ""}
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              props.onDone(null);
            }
          }}
          aria-label="New value"
          autoComplete="off"
          spellCheck={false}
        />
      </label>
      <button className="btn sm" type="submit">
        Save
      </button>
    </form>
  );
}

// ---- Robot Framework settings ----

const LIST_KEYS = ["include", "exclude", "pythonpath", "listeners", "extraArgs"] as const;
type ListKey = (typeof LIST_KEYS)[number];
const LIST_HINTS: Record<ListKey, string> = {
  include: "Tag patterns (smoke, req-*, fooANDbar, NOTwip): only matching tests run. RobotRun resolves them, so the review lists exactly the tests that run.",
  exclude: "Tag patterns: matching tests are left out.",
  pythonpath: "Extra module search paths, absolute or relative to the project.",
  listeners: "Listener classes or modules, with arguments after ':' (MyListener.py:arg).",
  extraArgs: "More Robot options, one per entry: --consolewidth=120, --removekeywords=passed, --nostatusrc… Selection and output options stay RobotRun's.",
};
const LOG_LEVELS = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "NONE"];

function RobotSettings(props: { scope: OverrideScope; layer: Overrides; rows: SettingRow[] }) {
  const { scope, layer, rows } = props;
  const row = (key: string) => rows.find((r) => r.key === key);
  const effective = (key: string) => {
    const r = row(key);
    return r && r.effective.length ? r.effective.join(r.list ? ", " : "") : "default";
  };
  const scalar = (key: "loglevel" | "logTitle" | "reportTitle", value: string | null) =>
    update(scope, layer, (next) => {
      next[key] = value && value.trim() ? value.trim() : null;
    });
  return (
    <Section
      title="Robot Framework"
      intro={`Options for the ${SCOPE_NAMES[scope].toLowerCase()}, after those of the [robot] configuration: Robot takes the last value of a single option, and lists add up.`}
    >
      <Row label="Variables" hint={`--variable NAME:VALUE. Now: ${effective("variables")}`}>
        <span />
      </Row>
      <KeyValues
        entries={layer.variables ?? {}}
        onChange={(variables) => update(scope, layer, (next) => void (next.variables = variables))}
      />
      <Row label="Log level" hint={`--loglevel. Now: ${effective("loglevel")}`}>
        <select
          className="field"
          value={layer.loglevel ?? ""}
          aria-label="Log level"
          onChange={(event) => scalar("loglevel", event.target.value || null)}
        >
          <option value="">Not overridden</option>
          {LOG_LEVELS.map((level) => (
            <option key={level} value={level}>
              {level}
            </option>
          ))}
          {LOG_LEVELS.filter((level) => level !== "NONE").map((level) => (
            <option key={`${level}:INFO`} value={`${level}:INFO`}>
              {level} (INFO shown)
            </option>
          ))}
        </select>
      </Row>
      <Row label="Log title" hint={`--logtitle. Now: ${effective("logTitle")}`}>
        <TextSetting value={layer.logTitle ?? ""} label="Log title" onCommit={(value) => scalar("logTitle", value)} />
      </Row>
      <Row label="Report title" hint={`--reporttitle. Now: ${effective("reportTitle")}`}>
        <TextSetting value={layer.reportTitle ?? ""} label="Report title" onCommit={(value) => scalar("reportTitle", value)} />
      </Row>
      <Row label="Split log" hint={`--splitlog: the log in parts, for large runs. Now: ${effective("splitLog")}`}>
        <Segmented
          label="Split log"
          value={layer.splitLog === true ? "on" : layer.splitLog === false ? "off" : "inherit"}
          onChange={(value) =>
            update(scope, layer, (next) => {
              next.splitLog = value === "inherit" ? null : value === "on";
            })
          }
          options={[
            ["inherit", "Not overridden"],
            ["on", "On"],
            ["off", "Off"],
          ]}
        />
      </Row>
      {LIST_KEYS.map((key) => (
        <Row key={key} label={row(key)?.label ?? key} hint={LIST_HINTS[key]}>
          <ListEditor
            items={layer[key] ?? []}
            base={row(key)?.base ?? []}
            label={row(key)?.label ?? key}
            onChange={(items) => update(scope, layer, (next) => void (next[key] = items))}
          />
        </Row>
      ))}
    </Section>
  );
}

function TextSetting(props: { value: string; label: string; onCommit: (value: string) => void }) {
  const [value, setValue] = useState(props.value);
  useEffect(() => setValue(props.value), [props.value]);
  return (
    <label className="field">
      <input
        value={value}
        aria-label={props.label}
        placeholder="Not overridden"
        onChange={(event) => setValue(event.target.value)}
        onBlur={() => value !== props.value && props.onCommit(value)}
        onKeyDown={(event) => event.key === "Enter" && (event.target as HTMLInputElement).blur()}
      />
    </label>
  );
}

function ListEditor(props: { items: string[]; base: string[]; label: string; onChange: (items: string[]) => void }) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const item = draft.trim();
    if (!item) return;
    props.onChange([...props.items, item]);
    setDraft("");
  };
  return (
    <div className="list-editor">
      {props.base.map((item, index) => (
        <span key={`base-${index}`} className="chip" title="From the configuration">
          {item}
        </span>
      ))}
      {props.items.map((item, index) => (
        <span key={index} className="tag mono">
          {item}
          <button
            className="chip-x"
            aria-label={`Remove ${item}`}
            onClick={() => props.onChange(props.items.filter((_, i) => i !== index))}
          >
            <X size={11} />
          </button>
        </span>
      ))}
      <form
        className="field"
        onSubmit={(event) => {
          event.preventDefault();
          add();
        }}
      >
        <input className="mono" value={draft} onChange={(event) => setDraft(event.target.value)} placeholder="Add…" aria-label={`Add to ${props.label}`} spellCheck={false} />
      </form>
    </div>
  );
}

function KeyValues(props: { entries: Record<string, string>; onChange: (entries: Record<string, string>) => void }) {
  const names = Object.keys(props.entries);
  return (
    <div className="env-table kv">
      {names.map((name) => (
        <div key={name} className="env-row" role="row">
          <div className="env-name mono" role="cell">
            {props.entries[name] === MASK && <Lock size={11} aria-label="Sensitive: its value is hidden" />} {name}
          </div>
          <div className="env-value mono" role="cell">
            {props.entries[name]}
          </div>
          <div role="cell" />
          <div className="env-actions" role="cell">
            <button
              className="icon-btn"
              aria-label={`Remove variable ${name}`}
              onClick={() => {
                const next = { ...props.entries };
                delete next[name];
                props.onChange(next);
              }}
            >
              <Trash2 size={13} />
            </button>
          </div>
        </div>
      ))}
      <AddVariable onAdd={(name, value) => props.onChange({ ...props.entries, [name]: value })} />
    </div>
  );
}
