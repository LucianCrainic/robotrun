// The controls of the settings pane. Numbers are typed (or stepped), fonts
// picked by name, choices shown side by side: what a control changes to is
// always readable before it changes.
import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { type LucideIcon, Minus, Plus, RotateCcw } from "lucide-react";
import { Select } from "../Menu";

export function Section(props: { id?: string; title?: string; intro?: ReactNode; children?: ReactNode; actions?: ReactNode }) {
  return (
    <section className="set-section" id={props.id}>
      {(props.title || props.actions) && (
        <header>
          <div>
            {props.title && <h3>{props.title}</h3>}
            {props.intro && <p>{props.intro}</p>}
          </div>
          {props.actions && <div className="actions">{props.actions}</div>}
        </header>
      )}
      {props.children && <div className="set-card">{props.children}</div>}
    </section>
  );
}

export function Row(props: {
  label: string;
  /** What it is called elsewhere: `--loglevel`. */
  tag?: string;
  hint?: ReactNode;
  children?: ReactNode;
  id?: string;
  hintId?: string;
  /** Set when the value is not the default: offers the way back. */
  reset?: { title: string; onReset: () => void } | null;
}) {
  return (
    <div className="set-row" id={props.id}>
      <div className="text">
        <div className="label">
          {props.label}
          {props.tag && <code>{props.tag}</code>}
          {props.reset && (
            <button className="row-reset" title={props.reset.title} aria-label={`${props.label}: ${props.reset.title}`} onClick={props.reset.onReset}>
              <RotateCcw size={11} /> Reset
            </button>
          )}
        </div>
        {props.hint && (
          <div className="hint" id={props.hintId}>
            {props.hint}
          </div>
        )}
      </div>
      {props.children && <div className="control">{props.children}</div>}
    </div>
  );
}

export function Switch(props: { on: boolean; onChange: (on: boolean) => void; label: string; describedBy?: string }) {
  return (
    <button
      role="switch"
      aria-checked={props.on}
      aria-label={props.label}
      aria-describedby={props.describedBy}
      className={`switch ${props.on ? "on" : ""}`}
      onClick={() => props.onChange(!props.on)}
    >
      <span />
    </button>
  );
}

export type Options<T extends string> = readonly (readonly [T, string, LucideIcon?])[];

/** A radio group: Tab reaches the chosen option, the arrows move the choice. */
export function Segmented<T extends string>(props: {
  value: T;
  options: Options<T>;
  onChange: (value: T) => void;
  label: string;
  describedBy?: string;
}) {
  const group = useRef<HTMLDivElement>(null);
  const move = (step: number) => {
    const at = props.options.findIndex(([value]) => value === props.value);
    const next = (at + step + props.options.length) % props.options.length;
    props.onChange(props.options[next][0]);
    group.current?.querySelectorAll("button")[next]?.focus();
  };
  return (
    <div
      ref={group}
      className="segmented"
      role="radiogroup"
      aria-label={props.label}
      aria-describedby={props.describedBy}
      onKeyDown={(event) => {
        const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
        if (!step) return;
        event.preventDefault();
        move(step);
      }}
    >
      {props.options.map(([value, label, Icon]) => (
        <button
          key={value}
          role="radio"
          aria-checked={props.value === value}
          tabIndex={props.value === value ? 0 : -1}
          className={props.value === value ? "on" : ""}
          onClick={() => props.onChange(value)}
        >
          {Icon && <Icon size={13} />}
          {label}
        </button>
      ))}
    </div>
  );
}

/** A line of text that applies when it is left, or on Enter. */
export function TextField(props: {
  value: string;
  label: string;
  onCommit: (value: string) => void;
  describedBy?: string;
  placeholder?: string;
  numeric?: boolean;
  mono?: boolean;
}) {
  const [value, setValue] = useState(props.value);
  useEffect(() => setValue(props.value), [props.value]);
  return (
    <label className="field text-field">
      <input
        className={props.mono ? "mono" : undefined}
        value={value}
        inputMode={props.numeric ? "numeric" : undefined}
        aria-label={props.label}
        aria-describedby={props.describedBy}
        placeholder={props.placeholder}
        title={value || undefined}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => setValue(event.target.value)}
        onBlur={() => value !== props.value && props.onCommit(value)}
        onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
      />
    </label>
  );
}

/** `14`, ` 14px ` or `120 %` as a number; null for anything else. */
function parseNumber(text: string): number | null {
  const match = /^\s*(\d{1,6})\s*[a-z%]*\s*$/i.exec(text);
  return match ? Number(match[1]) : null;
}

/** A whole number typed into a box (`14`, or `14px`), with buttons and the
 * up and down keys to step it. A valid number applies as it is typed; one out
 * of range says so and moves to the nearest allowed when the box is left. */
export function NumberField(props: {
  value: number;
  min: number;
  max: number;
  step?: number;
  unit: string;
  onChange: (value: number) => void;
  label: string;
  describedBy?: string;
}) {
  const { value, min, max, step = 1, unit, onChange } = props;
  const errorId = useId();
  const [text, setText] = useState(String(value));
  const before = useRef(value);
  const number = parseNumber(text);
  const valid = number !== null && number >= min && number <= max;
  const clamp = (n: number) => Math.min(max, Math.max(min, n));

  // Changed from elsewhere (reset, a shortcut, another window): show it.
  useEffect(() => {
    if (number !== value) setText(String(value));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [value]);

  const apply = (next: number) => {
    setText(String(next));
    if (next !== value) onChange(next);
  };
  const stepBy = (direction: 1 | -1) => apply(clamp((number ?? value) + direction * step));
  const settle = () => apply(number === null ? value : clamp(number));

  return (
    <div className="number-wrap">
      {!valid && (
        <span className="number-error" id={errorId} role="alert">
          {min} to {max}
        </span>
      )}
      <div className={`number-field ${valid ? "" : "invalid"}`}>
        <button type="button" tabIndex={-1} aria-label={`Decrease ${props.label.toLowerCase()}`} disabled={value <= min} onClick={() => stepBy(-1)}>
          <Minus size={13} />
        </button>
        <label>
          <input
            role="spinbutton"
            inputMode="numeric"
            autoComplete="off"
            style={{ width: `${Math.max(String(max).length, text.length) + 0.5}ch` }}
            value={text}
            aria-label={props.label}
            aria-valuenow={value}
            aria-valuetext={`${value} ${unit}`}
            aria-valuemin={min}
            aria-valuemax={max}
            aria-invalid={!valid}
            aria-describedby={valid ? props.describedBy : errorId}
            onFocus={(event) => {
              before.current = value;
              event.target.select();
            }}
            onChange={(event) => {
              setText(event.target.value);
              const n = parseNumber(event.target.value);
              if (n !== null && n >= min && n <= max && n !== value) onChange(n);
            }}
            onBlur={settle}
            onKeyDown={(event) => {
              if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                event.preventDefault();
                stepBy(event.key === "ArrowUp" ? 1 : -1);
              } else if (event.key === "Enter") {
                settle();
                event.currentTarget.select();
              } else if (event.key === "Escape" && (value !== before.current || !valid)) {
                // Back to the number there was; a second Escape closes the pane.
                event.preventDefault();
                apply(before.current);
                const input = event.currentTarget;
                requestAnimationFrame(() => input.select());
              }
            }}
          />
          <span className="unit">{unit}</span>
        </label>
        <button type="button" tabIndex={-1} aria-label={`Increase ${props.label.toLowerCase()}`} disabled={value >= max} onClick={() => stepBy(1)}>
          <Plus size={13} />
        </button>
      </div>
    </div>
  );
}

/** Whether a font family is installed: text set in it, falling back to a
 * generic family, then differs in width from the generic family alone. */
export function hasFont(name: string): boolean {
  const ctx = document.createElement("canvas").getContext("2d");
  if (!ctx) return true;
  const width = (font: string) => {
    ctx.font = `72px ${font}`;
    return ctx.measureText("mmmMMwiIl10O@&%").width;
  };
  return ["monospace", "serif", "sans-serif"].some((generic) => width(`"${name}", ${generic}`) !== width(generic));
}

const OTHER = "\0other";

/** A font by name: the default, the well-known ones this computer has, or any
 * other typed in. */
export function FontField(props: { value: string; known: readonly string[]; onChange: (name: string) => void; label: string; describedBy?: string }) {
  const installed = useMemo(() => props.known.filter(hasFont), [props.known]);
  const listed = props.value === "" || installed.includes(props.value);
  const [other, setOther] = useState(!listed);
  const missing = useMemo(() => props.value !== "" && !hasFont(props.value), [props.value]);
  const typing = other || !listed;
  // Reset, or a choice made in another window, leaves the typed name behind.
  useEffect(() => {
    if (props.value === "") setOther(false);
  }, [props.value]);
  return (
    <div className="font-field">
      <Select
        label={props.label}
        describedBy={props.describedBy}
        value={typing ? OTHER : props.value}
        onChange={(value) => {
          setOther(value === OTHER);
          if (value !== OTHER) props.onChange(value);
        }}
        options={[["", "Default"], ...installed.map((name) => [name, name] as const), [OTHER, "Other…"]]}
      />
      {typing && (
        <FontName value={props.value} label={`${props.label} name`} missing={missing} onCommit={props.onChange} />
      )}
    </div>
  );
}

function FontName(props: { value: string; label: string; missing: boolean; onCommit: (name: string) => void }) {
  const [text, setText] = useState(props.value);
  useEffect(() => setText(props.value), [props.value]);
  const commit = () => text.trim() !== props.value && props.onCommit(text.trim());
  return (
    <>
      <label className={`field ${props.missing ? "invalid" : ""}`}>
        <input
          autoFocus={props.value === ""}
          value={text}
          placeholder="Font name, then Enter"
          aria-label={props.label}
          aria-invalid={props.missing}
          spellCheck={false}
          onChange={(event) => setText(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => event.key === "Enter" && commit()}
        />
      </label>
      {props.missing && (
        <span className="field-error" role="status">
          Not installed on this computer: the default font shows
        </span>
      )}
    </>
  );
}
