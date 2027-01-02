// The "Environment variables" settings page (ADR 0003 D2), and what it shares
// with the Robot Framework options (RobotOptions.tsx): both apply to the test
// process only, in two layers: the next run (kept in memory, taken by the next run you
// start) and every run (saved with the project). Nothing here changes the
// virtual environment, a project file or RobotRun's own environment.
//
// The host masks sensitive values (names with PASSWORD, TOKEN, SECRET, KEY…):
// they arrive as MASK and can be sent back as MASK to keep them, so a secret
// is never shown again once saved.
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { Eye, EyeOff, Lock, Plus, RotateCcw, Search, Trash2, X } from "lucide-react";
import { MASK, type EnvEntryView, type OverrideScope, type Overrides, type SettingRow } from "../protocol";
import { command, send, useStore } from "../store";
import { Row, Section, Segmented, Switch } from "./settings/controls";

export const SCOPE_NAMES: Record<OverrideScope, string> = { run: "Next run", persistent: "Every run" };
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
export function update(scope: OverrideScope, layer: Overrides, edit: (next: Required<Overrides>) => void) {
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
    options: { ...(layer.options ?? {}) },
  };
  edit(next);
  command({ kind: "setOverrides", scope, overrides: next });
}

export interface LayerProps {
  scope: OverrideScope;
  layer: Overrides;
  rows: SettingRow[];
}

export function RunEnvironmentSection() {
  return <ScopedPage>{({ scope, layer }) => <EnvironmentVariables scope={scope} layer={layer} />}</ScopedPage>;
}

/** What both pages start with: the layer that is edited, and the way to
 * clear it. */
export function ScopedPage({ children }: { children: (props: LayerProps) => ReactNode }) {
  const overrides = useStore((s) => s.s?.overrides);
  const configured = useStore((s) => s.configured);
  const [scope, setScope] = useState<OverrideScope>("run");
  if (!configured || !overrides) {
    return (
      <Section>
        <Row label="No test suite is open" hint="Open one to set the environment and Robot Framework options of its runs." />
      </Section>
    );
  }
  const layer = overrides[scope];
  const { counts } = overrides;
  return (
    <>
      <Section>
        <Row
          label="Apply changes to"
          hint={
            scope === "run"
              ? "The next run you start, with its automatic reruns. Then they are cleared."
              : "Every run of this test suite, here and in the terminal UI, until you clear them."
          }
        >
          <Segmented
            label="Apply changes to"
            value={scope}
            onChange={setScope}
            options={[
              ["run", `Next run${counts.run ? ` · ${counts.run}` : ""}`],
              ["persistent", `Every run${counts.persistent ? ` · ${counts.persistent}` : ""}`],
            ]}
          />
        </Row>
        {counts.run + counts.persistent > 0 && (
          <Row label="Clear changes" hint="Environment variables and Robot Framework options. Runs then use your configuration as it is.">
            {counts.run > 0 && (
              <button className="btn sm" onClick={() => command({ kind: "resetOverrides", scope: "run" })}>
                <RotateCcw size={13} /> Next run
              </button>
            )}
            {counts.persistent > 0 && (
              <button className="btn sm" onClick={() => command({ kind: "resetOverrides", scope: "persistent" })}>
                <RotateCcw size={13} /> Every run
              </button>
            )}
            {counts.run > 0 && counts.persistent > 0 && (
              <button className="btn sm danger-outline" onClick={() => command({ kind: "resetOverrides", scope: null })}>
                Both
              </button>
            )}
          </Row>
        )}
      </Section>
      <p className="set-note">
        These go to the test process only: never to your shell, the virtual environment or project files. Next run wins over every
        run, which wins over the <span className="mono">[robot]</span> configuration.
        {overrides.active && " The run in progress already took its next-run changes."}
      </p>
      {children({ scope, layer, rows: overrides.settings })}
    </>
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
      id="setting-envVariables"
      title="Environment variables"
      intro={`What the next run gets. Changes here are for the ${SCOPE_NAMES[scope].toLowerCase()}. RobotRun sets VIRTUAL_ENV, ROBOT_OPTIONS and part of PATH itself.`}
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

export function KeyValues(props: { entries: Record<string, string>; onChange: (entries: Record<string, string>) => void }) {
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
