// The "Robot Framework options" settings page: every option of `robot`, from
// the core's table (`robot_options.rs`), with what it does. The rows, their
// groups and their controls come from the host, so an option added there shows
// here by itself.
import { useMemo, useState } from "react";
import { Lock, Search, X } from "lucide-react";
import type { OverrideScope, Overrides, SettingRow } from "../protocol";
import { KeyValues, type LayerProps, SCOPE_NAMES, ScopedPage, update } from "./RunEnvironment";
import { ResultsFolder } from "./ResultsFolder";
import { Select } from "./Menu";
import { Row, Section, Segmented, Switch, TextField } from "./settings/controls";

export const optionId = (key: string) => `option-${key}`;

/** Whether every word of `query` is in the option's name, label or, when
 * `help` is set, its description. */
export function optionMatches(row: SettingRow, query: string, help: boolean) {
  const text = [row.label, row.option, help ? row.help : ""].join(" ").toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => text.includes(word));
}

export function RobotOptionsSection() {
  return <ScopedPage>{(props) => <Options {...props} />}</ScopedPage>;
}

function Options({ scope, layer, rows }: LayerProps) {
  const [query, setQuery] = useState("");
  const [onlyChanged, setOnlyChanged] = useState(false);
  const groups = useMemo(() => {
    const groups = new Map<string, SettingRow[]>();
    for (const row of rows) {
      if (onlyChanged && row.run.length + row.persistent.length === 0) continue;
      if (!optionMatches(row, query, true)) continue;
      groups.set(row.group, [...(groups.get(row.group) ?? []), row]);
    }
    return [...groups];
  }, [rows, query, onlyChanged]);
  return (
    <>
      <div className="field-row options-filter" id="setting-robotOptions">
        <label className="field">
          <Search size={13} />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Filter options, such as dryrun or log"
            aria-label="Filter Robot Framework options"
            spellCheck={false}
          />
          {query && (
            <button className="icon-btn" aria-label="Clear the filter" onClick={() => setQuery("")}>
              <X size={12} />
            </button>
          )}
        </label>
        <label className="inline-switch">
          <Switch label="Only changed options" on={onlyChanged} onChange={setOnlyChanged} /> Only changed
        </label>
      </div>
      {groups.length === 0 && (
        <div className="hint" role="status">
          {query ? `No option matches “${query.trim()}”.` : "No option is changed."}
        </div>
      )}
      {groups.map(([group, rows]) => (
        <Section key={group} title={group}>
          {rows.map((row) => (
            <OptionRow key={row.key} row={row} scope={scope} layer={layer} />
          ))}
        </Section>
      ))}
    </>
  );
}

/** Put `values` in `next` for an option. The options that had a field of
 * their own before the table keep it (core `Overrides::set_values`). */
function setValues(next: Required<Overrides>, key: string, values: string[]) {
  switch (key) {
    case "loglevel":
    case "logTitle":
    case "reportTitle":
      next[key] = values[0] ?? null;
      break;
    case "splitLog":
      next.splitLog = values.length ? values[0] === "on" : null;
      break;
    case "include":
    case "exclude":
    case "pythonpath":
    case "listeners":
    case "extraArgs":
      next[key] = values;
      break;
    default:
      if (values.length) next.options[key] = values;
      else delete next.options[key];
  }
}

function OptionRow({ row, scope, layer }: { row: SettingRow; scope: OverrideScope; layer: Overrides }) {
  const id = `setting-${optionId(row.key)}`;
  const hintId = `hint-${optionId(row.key)}`;
  const own = row[scope];
  const set = (values: string[]) => update(scope, layer, (next) => setValues(next, row.key, values));
  // What holds without a value here: the other layer below, then the configuration.
  const below = scope === "run" && row.persistent.length ? row.persistent : row.base;
  const from = below === row.base ? "Configuration" : SCOPE_NAMES.persistent;
  const standard = (words: string) => (below.length ? `${from}: ${words}` : "Not set");
  const props = { label: row.label, describedBy: hintId };

  const control = () => {
    if (row.key === "outputdir") return <ResultsFolder {...props} />;
    switch (row.kind.type) {
      case "managed":
        return (
          <span className="chip">
            <Lock size={11} /> Set by RobotRun
          </span>
        );
      case "flag": {
        const on = below[0] === "on";
        return (
          <Segmented
            {...props}
            value={own[0] ?? ""}
            onChange={(value) => set(value ? [value] : [])}
            options={[
              ["", on ? standard("on") : "Not set"],
              ["on", "On"],
              ["off", "Off"],
            ]}
          />
        );
      }
      case "choice": {
        const value = own[0] ?? "";
        const choices = row.kind.detail;
        const known = value && !choices.includes(value) ? [value, ...choices] : choices;
        return (
          <Select
            {...props}
            value={value}
            onChange={(value) => set(value ? [value] : [])}
            options={[["", standard(below[0])], ...known.map((choice) => [choice, choice] as const)]}
          />
        );
      }
      case "list":
        if (row.key === "variables") return null;
        return <ListEditor items={own} below={scope === "run" ? [...row.base, ...row.persistent] : row.base} label={row.label} onChange={set} />;
      default:
        return (
          <TextField
            {...props}
            value={own[0] ?? ""}
            numeric={row.kind.type === "number"}
            placeholder={standard(below[0])}
            onCommit={(value) => set(value.trim() ? [value.trim()] : [])}
          />
        );
    }
  };
  const managed = row.kind.type === "managed" ? row.kind.detail : null;
  // A single value set for the next run hides the one edited here.
  const hidden = scope === "persistent" && !row.list && row.run.length > 0;
  return (
    <>
      <Row
        id={id}
        hintId={hintId}
        label={row.label}
        tag={row.option}
        hint={
          <>
            {row.help}
            {managed && ` ${managed}`}
            {hidden && <strong> The next run uses {row.run[0]}.</strong>}
          </>
        }
        reset={own.length && !managed ? { title: `Remove what is set for the ${SCOPE_NAMES[scope].toLowerCase()}`, onReset: () => set([]) } : null}
      >
        {control()}
      </Row>
      {row.key === "variables" && (
        <KeyValues entries={layer.variables ?? {}} onChange={(variables) => update(scope, layer, (next) => void (next.variables = variables))} />
      )}
    </>
  );
}

function ListEditor(props: { items: string[]; below: string[]; label: string; onChange: (items: string[]) => void }) {
  const [draft, setDraft] = useState("");
  const add = () => {
    const item = draft.trim();
    if (!item) return;
    props.onChange([...props.items, item]);
    setDraft("");
  };
  return (
    <div className="list-editor">
      {props.below.map((item, index) => (
        <span key={`below-${index}`} className="chip" title="Already set for every run or in the configuration">
          <span className="truncate">{item}</span>
        </span>
      ))}
      {props.items.map((item, index) => (
        <span key={index} className="tag mono">
          <span className="truncate" title={item}>
            {item}
          </span>
          <button className="chip-x" aria-label={`Remove ${item}`} onClick={() => props.onChange(props.items.filter((_, i) => i !== index))}>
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
        <input
          className="mono"
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={add}
          placeholder="Add…"
          aria-label={`Add to ${props.label}`}
          spellCheck={false}
        />
      </form>
    </div>
  );
}
