// The settings pages. Most are the rows of the registry; the layout, the
// shortcuts and the backup page have more to show.
import { useRef, useState } from "react";
import { ArrowDown, ArrowRight, ArrowUp, Download, Eye, EyeOff, MonitorPlay, RotateCcw, Upload } from "lucide-react";
import { keyParts } from "../../keys";
import { DEFAULTS, type Dock, DOCKS, PANE_NAMES, type PaneId, PANES, type Prefs, resetLayout, resetPrefs, sanitizePrefs, setPrefs, usePrefs } from "../../prefs";
import { setView, toast, useStore } from "../../store";
import { RobotOptionsSection } from "../RobotOptions";
import { RunEnvironmentSection } from "../RunEnvironment";
import { DOCK_ICONS, DOCK_NAMES, docked, movePane, setPaneHidden, shiftPane } from "../Workspace";
import { Row, Section, Segmented, Switch } from "./controls";
import { download } from "./files";
import { isChanged, restore, type SectionId, SECTIONS, type Setting, SETTINGS } from "./registry";
import { ThemeEditor, ThemeGallery, useThemeDraft } from "./Themes";

/** One setting: its name, what it does, its control, and the way back to the
 * default once it is changed. `onOpen` stands in for the control of what
 * only its page can show. */
export function SettingRow({ id, onOpen }: { id: string; onOpen?: () => void }) {
  const setting = SETTINGS[id];
  const prefs = usePrefs();
  const configured = useStore((s) => s.configured);
  if (setting.when && !setting.when({ prefs, configured })) return null;
  const { Control } = setting;
  const hint = typeof setting.hint === "function" ? setting.hint(prefs) : setting.hint;
  const hintId = `hint-${id}`;
  return (
    <Row
      id={`setting-${id}`}
      hintId={hintId}
      label={setting.label}
      hint={hint}
      reset={isChanged(setting, prefs) ? { title: `Back to the default (${setting.standard})`, onReset: () => restore([setting]) } : null}
    >
      {Control ? (
        <Control label={setting.label} describedBy={hint ? hintId : undefined} />
      ) : (
        onOpen && (
          <button className="btn sm" aria-label={`Open ${setting.label}`} onClick={onOpen}>
            Open <ArrowRight size={13} />
          </button>
        )
      )}
    </Row>
  );
}

/** The registry's rows of a section, under their group titles. */
function SettingRows({ section }: { section: SectionId }) {
  const prefs = usePrefs();
  const configured = useStore((s) => s.configured);
  const groups = new Map<string | undefined, string[]>();
  for (const [id, setting] of Object.entries(SETTINGS)) {
    if (setting.section !== section || setting.custom || (setting.when && !setting.when({ prefs, configured }))) continue;
    groups.set(setting.group, [...(groups.get(setting.group) ?? []), id]);
  }
  return (
    <>
      {[...groups].map(([title, ids]) => (
        <Section key={title ?? ""} title={title}>
          {ids.map((id) => (
            <SettingRow key={id} id={id} />
          ))}
        </Section>
      ))}
    </>
  );
}

export function Page({ section, onLeaveEditor }: { section: SectionId; onLeaveEditor: () => void }) {
  const editing = useThemeDraft((d) => d.draft !== null);
  if (section === "appearance" && editing) return <ThemeEditor onLeave={onLeaveEditor} />;
  return (
    <div className="set-stack">
      <PageHead section={section} />
      {section === "layout" && <Panes />}
      {section === "environment" ? <RunEnvironmentSection /> : section === "robot" ? <RobotOptionsSection /> : <SettingRows section={section} />}
      {section === "appearance" && <ThemeGallery />}
      {section === "shortcuts" && <Shortcuts />}
      {section === "advanced" && <Advanced />}
    </div>
  );
}

function PageHead({ section }: { section: SectionId }) {
  const { title, about } = SECTIONS[section];
  const prefs = usePrefs();
  const settings = Object.values(SETTINGS).filter((s) => s.section === section && s.restore);
  const changed = settings.filter((s) => isChanged(s, prefs));
  return (
    <header className="page-head">
      <div>
        <h2>{title}</h2>
        <p>{about}</p>
      </div>
      {section === "monitor" && (
        <button className="btn sm" onClick={() => setView({ monitor: true, settings: false })}>
          <MonitorPlay size={13} /> Open the monitor
        </button>
      )}
      {changed.length > 0 && (
        <button
          className="btn sm"
          title={`Put back: ${changed.map((s) => s.label).join(", ")}`}
          onClick={() => {
            restore(changed);
            toast(`${title}: defaults restored`);
          }}
        >
          <RotateCcw size={13} /> Restore defaults
        </button>
      )}
    </header>
  );
}

// ---- layout ----

const PANE_DRAG = "text/x-robotrun-pane";

function Panes() {
  const prefs = usePrefs();
  const docks = docked(prefs);
  const [over, setOver] = useState<Dock | null>(null);
  const zone = (dock: Dock) => (
    <div
      className={`lz lz-${dock} ${over === dock ? "over" : ""}`}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes(PANE_DRAG)) return;
        event.preventDefault();
        setOver(dock);
      }}
      onDragLeave={() => setOver((o) => (o === dock ? null : o))}
      onDrop={(event) => {
        const pane = event.dataTransfer.getData(PANE_DRAG) as PaneId;
        setOver(null);
        if (PANES.includes(pane)) movePane(pane, dock);
      }}
    >
      <span className="lz-name">{DOCK_NAMES[dock]}</span>
      {docks[dock].map((pane) => (
        <PaneChip key={pane} pane={pane} />
      ))}
    </div>
  );
  return (
    <div id="setting-panes">
      <Section
        title="Panes"
        intro="Drag a pane to another side, or choose its side below. Panes on the same side share it."
        actions={
          <button className="btn sm" title="Panes and their sizes as shipped" onClick={resetLayout}>
            <RotateCcw size={13} /> Reset layout
          </button>
        }
      >
        <div className="layout-map">
          {zone("left")}
          <div className="lz-center">
            {zone("top")}
            <div className="lz-tabs">Details · Console · Results · History</div>
            {zone("bottom")}
          </div>
          {zone("right")}
        </div>
        {PANES.map((pane) => {
          const hidden = prefs.layout.hidden.includes(pane);
          const mates = docks[prefs.layout.dock[pane]];
          const at = mates.indexOf(pane);
          const name = PANE_NAMES[pane];
          return (
            <Row key={pane} label={name} hint={hidden ? "Hidden" : mates.length > 1 ? `Shares the ${prefs.layout.dock[pane]} side` : undefined}>
              {!hidden && mates.length > 1 && (
                <>
                  <button className="icon-btn" title="Move earlier on its side" aria-label={`Move the ${name} earlier`} disabled={at <= 0} onClick={() => shiftPane(pane, -1)}>
                    <ArrowUp size={14} />
                  </button>
                  <button className="icon-btn" title="Move later on its side" aria-label={`Move the ${name} later`} disabled={at === mates.length - 1} onClick={() => shiftPane(pane, 1)}>
                    <ArrowDown size={14} />
                  </button>
                </>
              )}
              {!hidden && (
                <Segmented<Dock>
                  label={`${name} side`}
                  value={prefs.layout.dock[pane]}
                  onChange={(dock) => movePane(pane, dock)}
                  options={DOCKS.map((d) => [d, DOCK_NAMES[d], DOCK_ICONS[d]] as const)}
                />
              )}
              <Switch label={`Show the ${name}`} on={!hidden} onChange={(on) => setPaneHidden(pane, !on)} />
            </Row>
          );
        })}
      </Section>
    </div>
  );
}

function PaneChip({ pane }: { pane: PaneId }) {
  return (
    <span
      className="pane-chip"
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData(PANE_DRAG, pane);
        event.dataTransfer.effectAllowed = "move";
      }}
      title="Drag to another side"
    >
      {PANE_NAMES[pane]}
      <button className="chip-x" title="Hide" aria-label={`Hide the ${PANE_NAMES[pane]}`} onClick={() => setPaneHidden(pane, true)}>
        <EyeOff size={11} />
      </button>
    </span>
  );
}

// ---- shortcuts ----

const SHORTCUTS: [string, [string, string][]][] = [
  [
    "Runs",
    [
      ["mod+enter", "Run the selected tests, or confirm the review"],
      ["mod+shift+A", "Run the whole project"],
      ["mod+.", "Stop the run"],
      ["alt+X", "Reset results (History keeps every run)"],
      ["alt+R", "Reload the test suites"],
    ],
  ],
  [
    "Window",
    [
      ["mod+K", "Search tests, or settings while they are open"],
      ["mod+shift+enter", "Switch the room for the tabs: normal, tall, full"],
      ["M", "Open or close the monitor"],
      ["F", "Full screen, in the monitor"],
      ["mod+,", "Open or close settings"],
      ["?", "Show these shortcuts"],
      ["esc", "Close a dialog, settings or the monitor"],
    ],
  ],
  [
    "Zoom (desktop app)",
    [
      ["mod+=", "Bigger"],
      ["mod+-", "Smaller"],
      ["mod+0", "Back to 100%"],
    ],
  ],
];

function Shortcuts() {
  return (
    <>
      {SHORTCUTS.map(([group, list]) => (
        <Section key={group} title={group}>
          {list.map(([keys, what]) => (
            <Row key={keys} label={what}>
              <span className="keys">
                {keyParts(keys).map((k) => (
                  <kbd key={k}>{k}</kbd>
                ))}
              </span>
            </Row>
          ))}
        </Section>
      ))}
    </>
  );
}

// ---- backup and reset ----

function Advanced() {
  const prefs = usePrefs();
  const input = useRef<HTMLInputElement>(null);
  const [confirm, setConfirm] = useState(false);
  const changed = Object.entries(SETTINGS).filter(([, setting]) => isChanged(setting, prefs)) as [string, Setting][];
  const custom = prefs.customThemes.length;
  const resetAll = (themes: boolean) => {
    if (themes) resetPrefs();
    else resetPrefs((Object.keys(DEFAULTS) as (keyof Prefs)[]).filter((key) => key !== "customThemes"));
    setConfirm(false);
    toast("Settings reset");
  };
  return (
    <>
      <Section title="Backup">
        <Row id="setting-export" label="Export settings" hint={SETTINGS.export.hint as string}>
          <button className="btn sm" onClick={() => download("robotrun-settings.json", JSON.stringify(usePrefs.getState(), null, 2) + "\n")}>
            <Download size={13} /> Export…
          </button>
        </Row>
        <Row id="setting-import" label="Import settings" hint="Load a file exported from RobotRun. It replaces your current settings.">
          <button className="btn sm" onClick={() => input.current?.click()}>
            <Upload size={13} /> Import…
          </button>
          <input
            ref={input}
            type="file"
            accept=".json,application/json"
            hidden
            onChange={async (event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (!file) return;
              try {
                const parsed = JSON.parse(await file.text()) as Partial<Prefs>;
                if (!parsed || typeof parsed !== "object" || !("mode" in parsed || "layout" in parsed)) {
                  throw new Error("This is not a RobotRun settings file.");
                }
                setPrefs(sanitizePrefs(parsed));
                toast("Settings imported");
              } catch (error) {
                toast(error instanceof Error ? error.message : String(error), true);
              }
            }}
          />
        </Row>
      </Section>
      <Section
        title={changed.length === 0 ? "Changed settings" : `Changed settings (${changed.length})`}
        intro={changed.length === 0 ? "Everything is at its default." : "What differs from RobotRun's defaults."}
      >
        {changed.length > 0 &&
          changed.map(([id, setting]) => (
            <Row key={id} label={setting.label} hint={`${SECTIONS[setting.section].title} · default: ${setting.standard}`}>
              <button className="btn sm ghost" aria-label={`Show ${setting.label}`} onClick={() => setView({ settingsSection: setting.section })}>
                <Eye size={13} /> Show
              </button>
              <button className="btn sm" aria-label={`Reset ${setting.label}`} onClick={() => restore([setting])}>
                <RotateCcw size={13} /> Reset
              </button>
            </Row>
          ))}
      </Section>
      <Section title="Reset">
        <Row
          id="setting-resetAll"
          label="Reset all settings"
          hint={confirm ? "This cannot be undone. Export your settings first to keep a copy." : "Themes, layout and every option as RobotRun was installed. Tests, runs and test suites are not touched."}
        >
          {confirm ? (
            <>
              <button className="btn sm" autoFocus onClick={() => setConfirm(false)}>
                Cancel
              </button>
              {custom > 0 && (
                <button className="btn sm danger-outline" onClick={() => resetAll(true)}>
                  Reset and delete my themes
                </button>
              )}
              <button className="btn sm danger" onClick={() => resetAll(false)}>
                {custom > 0 ? "Reset, keep my themes" : "Reset"}
              </button>
            </>
          ) : (
            <button className="btn sm danger-outline" onClick={() => setConfirm(true)}>
              <RotateCcw size={13} /> Reset…
            </button>
          )}
        </Row>
      </Section>
      <p className="set-note">
        Settings are kept in <span className="mono">web-settings.json</span> in RobotRun's configuration folder. The desktop app and
        every browser window share them.
      </p>
    </>
  );
}
