// The settings page: appearance (light and dark themes, importing and
// editing themes), the pane layout, and view options for the test map, the
// console, runs and the monitor. Everything applies at once and is saved by
// the server (see prefs.ts). Open it with the title bar's gear, ⌘, or
// `#settings` in the URL.
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { create } from "zustand";
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  Check,
  ClipboardPaste,
  Copy,
  Download,
  Eye,
  EyeOff,
  FolderTree,
  Grid3x3,
  GripVertical,
  Keyboard,
  LayoutDashboard,
  MonitorPlay,
  Moon,
  Palette,
  Pencil,
  Plus,
  RotateCcw,
  SlidersHorizontal,
  Sun,
  Monitor as SystemIcon,
  Terminal,
  Trash2,
  TriangleAlert,
  Upload,
  Wrench,
  X,
} from "lucide-react";
import {
  allThemes,
  DEFAULT_LAYOUT,
  DEFAULT_TREE_SORT,
  DEFAULTS,
  type Dock,
  DOCKS,
  findTheme,
  MONITOR_CARDS,
  PANE_NAMES,
  type PaneId,
  PANES,
  type Prefs,
  type SortBy,
  resetPrefs,
  sanitizePrefs,
  setPrefs,
  type ThemePref,
  usePrefs,
  useSystemDark,
} from "../prefs";
import { setView, toast, useStore } from "../store";
import { contrast } from "../themes/color";
import { importTheme } from "../themes/importers";
import {
  BUILTIN_THEMES,
  COLOR_GROUPS,
  type ColorKey,
  newThemeId,
  type Theme,
  type ThemeKind,
  tokens,
} from "../themes/themes";
import { normalize } from "../themes/color";
import { Logo } from "./Logo";
import { RunEnvironmentSection } from "./RunEnvironment";
import { BuildBadge } from "./BuildBadge";
import { DOCK_ICONS, DOCK_NAMES, docked, movePane, setPaneHidden, shiftPane } from "./Workspace";
import { keyLabel, keyParts } from "../keys";

/** The theme being edited, shown across the whole app until saved or
 * discarded. `original` is the custom theme it replaces, if any. */
export const useThemeDraft = create<{ draft: Theme | null; original: string | null; format: string | null }>(() => ({
  draft: null,
  original: null,
  format: null,
}));

function editTheme(theme: Theme, original: string | null, format: string | null = null) {
  useThemeDraft.setState({ draft: structuredClone({ ...theme, builtin: undefined }), original, format });
}

const SECTIONS: { id: string; title: string; Icon: typeof Palette }[] = [
  { id: "appearance", title: "Appearance", Icon: Palette },
  { id: "layout", title: "Layout", Icon: LayoutDashboard },
  { id: "explorer", title: "Explorer", Icon: FolderTree },
  { id: "environment", title: "Run environment", Icon: SlidersHorizontal },
  { id: "map", title: "Test map", Icon: Grid3x3 },
  { id: "console", title: "Console & runs", Icon: Terminal },
  { id: "monitor", title: "Monitor", Icon: MonitorPlay },
  { id: "shortcuts", title: "Shortcuts", Icon: Keyboard },
  { id: "advanced", title: "Settings file", Icon: Wrench },
];

export function Settings() {
  const section = useStore((s) => s.settingsSection);
  const draft = useThemeDraft((d) => d.draft);
  const current = SECTIONS.find((x) => x.id === section) ?? SECTIONS[0];

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      const target = event.target as HTMLElement | null;
      if (target && ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)) return target.blur();
      if (document.querySelector(".scrim")) return;
      if (useThemeDraft.getState().draft) return;
      setView({ settings: false });
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      // Leaving settings discards a theme still being edited.
      useThemeDraft.setState({ draft: null, original: null, format: null });
    };
  }, []);

  return (
    <div className="settings-page">
      <header className="settings-top">
        <div className="brand">
          <div className="brand-mark">
            <Logo />
          </div>
          RobotRun
          <BuildBadge />
        </div>
        <span className="slash">/</span>
        <strong>Settings</strong>
        <div className="spacer" />
        <span className="saved-note">
          <Check size={13} /> Changes apply and save at once
        </span>
        <button className="btn sm" title="Back to the workspace (Esc)" onClick={() => setView({ settings: false })}>
          <X size={14} /> Close
        </button>
      </header>
      <div className="settings-main">
        <nav className="settings-nav" aria-label="Settings sections">
          {SECTIONS.map(({ id, title, Icon }) => (
            <button
              key={id}
              className={id === current.id ? "on" : ""}
              aria-current={id === current.id ? "page" : undefined}
              onClick={() => {
                useThemeDraft.setState({ draft: null, original: null, format: null });
                setView({ settingsSection: id });
              }}
            >
              <Icon size={15} /> {title}
            </button>
          ))}
        </nav>
        <div className="settings-content">
          {current.id === "appearance" && (draft ? <ThemeEditor /> : <Appearance />)}
          {current.id === "layout" && <LayoutSection />}
          {current.id === "explorer" && <ExplorerSection />}
          {current.id === "environment" && <RunEnvironmentSection />}
          {current.id === "map" && <MapSection />}
          {current.id === "console" && <ConsoleSection />}
          {current.id === "monitor" && <MonitorSection />}
          {current.id === "shortcuts" && <Shortcuts />}
          {current.id === "advanced" && <Advanced />}
        </div>
      </div>
    </div>
  );
}

// ---- building blocks ----

export function Section(props: { title: string; intro?: ReactNode; children: ReactNode; actions?: ReactNode }) {
  return (
    <section className="set-section">
      <header>
        <div>
          <h2>{props.title}</h2>
          {props.intro && <p>{props.intro}</p>}
        </div>
        {props.actions && <div className="actions">{props.actions}</div>}
      </header>
      {props.children}
    </section>
  );
}

export function Row(props: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="set-row">
      <div className="text">
        <div className="label">{props.label}</div>
        {props.hint && <div className="hint">{props.hint}</div>}
      </div>
      <div className="control">{props.children}</div>
    </div>
  );
}

export function Switch(props: { on: boolean; onChange: (on: boolean) => void; label: string }) {
  return (
    <button
      role="switch"
      aria-checked={props.on}
      aria-label={props.label}
      className={`switch ${props.on ? "on" : ""}`}
      onClick={() => props.onChange(!props.on)}
    >
      <span />
    </button>
  );
}

export function Segmented<T extends string>(props: {
  value: T;
  options: [T, string, typeof Sun?][];
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div className="segmented" role="radiogroup" aria-label={props.label}>
      {props.options.map(([value, label, Icon]) => (
        <button
          key={value}
          role="radio"
          aria-checked={props.value === value}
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

function download(name: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function exportTheme(theme: Theme) {
  return JSON.stringify({ name: theme.name, kind: theme.kind, colors: theme.colors }, null, 2) + "\n";
}

function fileName(name: string, extension: string) {
  return `${name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "theme"}.${extension}`;
}

// ---- appearance ----

function Appearance() {
  const prefs = usePrefs();
  const systemDark = useSystemDark();
  const shownKind: ThemeKind = prefs.mode === "system" ? (systemDark ? "dark" : "light") : prefs.mode;
  const themes = allThemes(prefs);
  const [paste, setPaste] = useState(false);
  const [dropping, setDropping] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  const readFile = async (file: File) => {
    if (file.size > 1024 * 1024) return toast(`${file.name} is too large to be a color scheme`, true);
    try {
      const imported = importTheme(await file.text(), file.name);
      startImport(imported.name, imported.kind, imported.colors, imported.format);
    } catch (error) {
      toast(error instanceof Error ? error.message : String(error), true);
    }
  };

  const choose = (theme: Theme) => {
    setPrefs({
      [theme.kind === "dark" ? "darkTheme" : "lightTheme"]: theme.id,
      // Picking a theme of the other kind shows it, unless the OS decides.
      ...(prefs.mode !== "system" && prefs.mode !== theme.kind ? { mode: theme.kind } : {}),
    });
  };

  return (
    <div
      className={`set-stack ${dropping ? "dropping" : ""}`}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("Files")) return;
        event.preventDefault();
        setDropping(true);
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node)) setDropping(false);
      }}
      onDrop={(event) => {
        event.preventDefault();
        setDropping(false);
        const file = event.dataTransfer.files[0];
        if (file) void readFile(file);
      }}
    >
      <Section title="Mode" intro="RobotRun keeps one light and one dark theme, and shows the one that fits the mode.">
        <Row label="Appearance" hint={prefs.mode === "system" ? `Following the system: ${shownKind} right now` : undefined}>
          <Segmented<ThemePref>
            label="Mode"
            value={prefs.mode}
            onChange={(mode) => setPrefs({ mode })}
            options={[
              ["system", "System", SystemIcon],
              ["light", "Light", Sun],
              ["dark", "Dark", Moon],
            ]}
          />
        </Row>
      </Section>

      <Section
        title="Themes"
        intro={
          <>
            Pick a theme for each mode, or import a color scheme: a RobotRun or VS Code theme, a Base16 scheme, or a terminal
            scheme (Alacritty, kitty, Ghostty, iTerm2, Windows Terminal, WezTerm, Xresources). You can also drop the file
            here.
          </>
        }
        actions={
          <>
            <button className="btn sm" onClick={() => input.current?.click()}>
              <Upload size={13} /> Import file…
            </button>
            <button className="btn sm" onClick={() => setPaste(true)}>
              <ClipboardPaste size={13} /> Paste…
            </button>
            <button
              className="btn sm primary"
              onClick={() => {
                const base = findTheme(shownKind === "dark" ? prefs.darkTheme : prefs.lightTheme, shownKind);
                editTheme({ ...base, id: "", name: `${base.name} (custom)` }, null);
              }}
            >
              <Plus size={13} /> New theme
            </button>
            <input
              ref={input}
              type="file"
              hidden
              onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void readFile(file);
              }}
            />
          </>
        }
      >
        {(["dark", "light"] as ThemeKind[]).map((kind) => {
          const chosen = kind === "dark" ? prefs.darkTheme : prefs.lightTheme;
          return (
            <div key={kind} className="theme-group">
              <h3>
                {kind === "dark" ? <Moon size={14} /> : <Sun size={14} />}
                {kind === "dark" ? "Dark themes" : "Light themes"}
                {shownKind === kind && <span className="chip">showing now</span>}
              </h3>
              <div className="theme-grid">
                {themes
                  .filter((t) => t.kind === kind)
                  .map((theme) => (
                    <ThemeCard key={theme.id} theme={theme} selected={theme.id === chosen} onChoose={() => choose(theme)} />
                  ))}
              </div>
            </div>
          );
        })}
      </Section>

      <Section title="Motion and text">
        <Row label="Reduce motion" hint="No pulsing, glowing or sliding: calmer for a screen that stays on all day.">
          <Switch label="Reduce motion" on={prefs.reduceMotion} onChange={(reduceMotion) => setPrefs({ reduceMotion })} />
        </Row>
        <Row label="Code text size" hint="The console and test source.">
          <div className="range">
            <input
              type="range"
              min={10}
              max={18}
              step={1}
              value={prefs.codeSize}
              aria-label="Code text size"
              onChange={(event) => setPrefs({ codeSize: Number(event.target.value) })}
            />
            <span className="mono">{prefs.codeSize}px</span>
          </div>
        </Row>
      </Section>
      {paste && <PasteSheet onClose={() => setPaste(false)} />}
      {dropping && <div className="drop-hint">Drop a color scheme to import it</div>}
    </div>
  );
}

function startImport(name: string, kind: ThemeKind, colors: Theme["colors"], format: string) {
  editTheme({ id: "", name, kind, colors }, null, format);
}

function PasteSheet({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const read = () => {
    try {
      const imported = importTheme(text);
      onClose();
      startImport(imported.name, imported.kind, imported.colors, imported.format);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);
  return (
    <div className="scrim" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div className="sheet" role="dialog" aria-modal style={{ width: "min(680px, calc(100vw - 40px))" }}>
        <header>
          <h3>Paste a color scheme</h3>
          <p>The text of a theme or scheme file; RobotRun works out the format.</p>
        </header>
        <div className="body">
          <textarea
            className="paste"
            autoFocus
            spellCheck={false}
            placeholder={'background #282828\nforeground #ebdbb2\ncolor1 #cc241d\n…'}
            value={text}
            onChange={(event) => {
              setText(event.target.value);
              setError(null);
            }}
          />
          {error && (
            <div className="chip error" style={{ height: "auto", padding: "6px 8px", whiteSpace: "normal" }}>
              <TriangleAlert size={12} /> {error}
            </div>
          )}
        </div>
        <footer>
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={!text.trim()} onClick={read}>
            Read theme
          </button>
        </footer>
      </div>
    </div>
  );
}

/** A theme drawn in its own colors: a tiny window with a tree, a heat strip
 * and a line of source. */
function ThemeSwatch({ theme }: { theme: Theme }) {
  const style = useMemo(() => tokens(theme) as React.CSSProperties, [theme]);
  return (
    <div className="swatch" style={style} aria-hidden>
      <div className="sw-side">
        <i style={{ width: "70%" }} />
        <i className="dot-row pass" />
        <i className="dot-row fail" />
        <i className="dot-row skip" />
      </div>
      <div className="sw-main">
        <div className="sw-cells">
          {"ppppfpppsppprppiiiii".split("").map((c, i) => (
            <b key={i} className={`c-${c}`} />
          ))}
        </div>
        <div className="sw-code">
          <span style={{ color: "var(--syn-keyword)" }}>Log</span>{" "}
          <span style={{ color: "var(--syn-variable)" }}>{"${x}"}</span>{" "}
          <span style={{ color: "var(--syn-comment)" }}># ok</span>
        </div>
        <div className="sw-btn" />
      </div>
    </div>
  );
}

function ThemeCard({ theme, selected, onChoose }: { theme: Theme; selected: boolean; onChoose: () => void }) {
  const remove = () => {
    setPrefs((p) => ({
      customThemes: p.customThemes.filter((t) => t.id !== theme.id),
      darkTheme: p.darkTheme === theme.id ? DEFAULTS.darkTheme : p.darkTheme,
      lightTheme: p.lightTheme === theme.id ? DEFAULTS.lightTheme : p.lightTheme,
    }));
    toast(`Deleted the theme ${theme.name}`);
  };
  return (
    <div className={`theme-card ${selected ? "on" : ""}`}>
      <button className="pick" onClick={onChoose} aria-pressed={selected} title={`Use ${theme.name}`}>
        <ThemeSwatch theme={theme} />
        <span className="name">
          {theme.name}
          {selected && <Check size={14} />}
        </span>
        {!theme.builtin && <span className="tag">Custom</span>}
      </button>
      <div className="card-tools">
        {theme.builtin ? (
          <button className="icon-btn" title="Duplicate and edit" onClick={() => editTheme({ ...theme, id: "", name: `${theme.name} (custom)` }, null)}>
            <Pencil size={13} />
          </button>
        ) : (
          <>
            <button className="icon-btn" title="Edit" onClick={() => editTheme(theme, theme.id)}>
              <Pencil size={13} />
            </button>
            <button className="icon-btn" title="Export as a file" onClick={() => download(fileName(theme.name, "json"), exportTheme(theme))}>
              <Download size={13} />
            </button>
            <button className="icon-btn danger" title="Delete" onClick={remove}>
              <Trash2 size={13} />
            </button>
          </>
        )}
      </div>
    </div>
  );
}

// ---- the theme editor ----

/** Colors checked for legibility against the surface they sit on. */
const LEGIBLE: Partial<Record<ColorKey, number>> = { text: 4.5, muted: 3, subtle: 2, pass: 3, fail: 3, skip: 3, accent: 3 };

function ThemeEditor() {
  const { draft, original, format } = useThemeDraft();
  const custom = usePrefs((p) => p.customThemes);
  if (!draft) return null;
  const set = (patch: Partial<Theme>) => useThemeDraft.setState({ draft: { ...draft, ...patch } });
  const setColor = (key: ColorKey, value: string) => set({ colors: { ...draft.colors, [key]: value } });
  const close = () => useThemeDraft.setState({ draft: null, original: null, format: null });
  const nameTaken = custom.some((t) => t.id !== original && t.name.toLowerCase() === draft.name.trim().toLowerCase());
  const save = () => {
    const name = draft.name.trim();
    const taken = new Set([...BUILTIN_THEMES, ...custom].map((t) => t.id));
    const id = original ?? newThemeId(name, taken);
    const theme: Theme = { ...draft, id, name };
    setPrefs((p) => ({
      customThemes: original ? p.customThemes.map((t) => (t.id === original ? theme : t)) : [...p.customThemes, theme],
      [theme.kind === "dark" ? "darkTheme" : "lightTheme"]: id,
      // An edit that changed the kind leaves the old kind's choice pointing elsewhere.
      ...(original && theme.kind === "dark" && p.lightTheme === original ? { lightTheme: DEFAULTS.lightTheme } : {}),
      ...(original && theme.kind === "light" && p.darkTheme === original ? { darkTheme: DEFAULTS.darkTheme } : {}),
      ...(p.mode !== "system" ? { mode: theme.kind } : {}),
    }));
    toast(original ? `Saved ${name}` : `Added the theme ${name}`);
    close();
  };

  return (
    <div className="set-stack editor">
      <div className="editor-head">
        <button className="btn sm ghost" onClick={close}>
          <ArrowLeft size={14} /> Themes
        </button>
        <div className="spacer" />
        <span className="hint">The whole window shows this theme while you edit it.</span>
      </div>
      <Section
        title={original ? "Edit theme" : format ? "Import theme" : "New theme"}
        intro={format ? `Read from a file in ${format} format. Adjust any color before saving.` : undefined}
      >
        <Row label="Name">
          <div className={`field ${nameTaken || !draft.name.trim() ? "invalid" : ""}`} style={{ width: 280 }}>
            <input value={draft.name} onChange={(event) => set({ name: event.target.value })} aria-label="Theme name" maxLength={60} />
          </div>
        </Row>
        <Row label="Kind" hint="Which mode shows it.">
          <Segmented<ThemeKind>
            label="Kind"
            value={draft.kind}
            onChange={(kind) => set({ kind })}
            options={[
              ["dark", "Dark", Moon],
              ["light", "Light", Sun],
            ]}
          />
        </Row>
      </Section>
      {COLOR_GROUPS.map((group) => (
        <Section key={group.title} title={group.title}>
          <div className="color-grid">
            {group.keys.map(([key, label, hint]) => {
              const minimum = LEGIBLE[key];
              const ratio = minimum ? contrast(draft.colors[key], draft.colors.surface) : null;
              return (
                <ColorField
                  key={key}
                  label={label}
                  hint={hint}
                  value={draft.colors[key]}
                  onChange={(value) => setColor(key, value)}
                  warning={ratio !== null && minimum && ratio < minimum ? `${ratio.toFixed(1)}:1 on the surface: hard to read` : null}
                />
              );
            })}
          </div>
        </Section>
      ))}
      <div className="editor-foot">
        <button className="btn" onClick={() => download(fileName(draft.name, "json"), exportTheme(draft))}>
          <Download size={14} /> Export
        </button>
        <button
          className="btn"
          onClick={() => void navigator.clipboard.writeText(exportTheme(draft)).then(() => toast("Theme copied as JSON"))}
        >
          <Copy size={14} /> Copy JSON
        </button>
        <div className="spacer" />
        <button className="btn" onClick={close}>
          Discard
        </button>
        <button className="btn primary" disabled={!draft.name.trim() || nameTaken} onClick={save}>
          <Check size={14} /> {original ? "Save theme" : "Add theme"}
        </button>
      </div>
    </div>
  );
}

function ColorField(props: { label: string; hint: string; value: string; onChange: (value: string) => void; warning: string | null }) {
  const [text, setText] = useState(props.value);
  useEffect(() => setText(props.value), [props.value]);
  return (
    <div className="color-field">
      <label className="well" style={{ background: props.value }} title="Pick a color">
        <input type="color" value={props.value} onChange={(event) => props.onChange(event.target.value)} aria-label={props.label} />
      </label>
      <div className="text">
        <div className="label">
          {props.label}
          {props.warning && (
            <span className="warn" title={props.warning}>
              <TriangleAlert size={12} />
            </span>
          )}
        </div>
        {props.hint && <div className="hint">{props.hint}</div>}
      </div>
      <input
        className={`hex ${normalize(text) ? "" : "invalid"}`}
        value={text}
        spellCheck={false}
        aria-label={`${props.label} hex value`}
        onChange={(event) => {
          setText(event.target.value);
          const color = normalize(event.target.value);
          if (color) props.onChange(color);
        }}
        onBlur={() => setText(props.value)}
      />
    </div>
  );
}

// ---- layout ----

function LayoutSection() {
  const prefs = usePrefs();
  const docks = docked(prefs);
  const [over, setOver] = useState<Dock | null>(null);
  const zone = (dock: Dock) => (
    <div
      className={`lz lz-${dock} ${over === dock ? "over" : ""}`}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("text/x-robotrun-pane")) return;
        event.preventDefault();
        setOver(dock);
      }}
      onDragLeave={() => setOver((o) => (o === dock ? null : o))}
      onDrop={(event) => {
        const pane = event.dataTransfer.getData("text/x-robotrun-pane") as PaneId;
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
    <div className="set-stack">
      <Section
        title="Panes"
        intro={
          <>
            Drag a pane to another side of the window here, or by the grip{" "}
            <GripVertical size={13} style={{ verticalAlign: -2 }} /> in its header in the workspace. Panes sharing a side split it.
          </>
        }
        actions={
          <button className="btn sm" onClick={() => setPrefs({ layout: DEFAULT_LAYOUT, pane: "split" })}>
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
        <div
          className="lz-hidden"
          onDragOver={(event) => {
            if (event.dataTransfer.types.includes("text/x-robotrun-pane")) event.preventDefault();
          }}
          onDrop={(event) => {
            const pane = event.dataTransfer.getData("text/x-robotrun-pane") as PaneId;
            if (PANES.includes(pane)) setPaneHidden(pane, true);
          }}
        >
          <EyeOff size={13} /> Hidden:
          {prefs.layout.hidden.length === 0 ? (
            <span className="hint">none (drop a pane here to hide it)</span>
          ) : (
            prefs.layout.hidden.map((pane) => <PaneChip key={pane} pane={pane} />)
          )}
        </div>
      </Section>
      <Section title="Each pane">
        {PANES.map((pane) => {
          const hidden = prefs.layout.hidden.includes(pane);
          const mates = docks[prefs.layout.dock[pane]];
          const at = mates.indexOf(pane);
          return (
            <Row key={pane} label={PANE_NAMES[pane]} hint={hidden ? "Hidden" : mates.length > 1 ? `Shares the ${prefs.layout.dock[pane]} side` : undefined}>
              <Segmented<Dock>
                label={`${PANE_NAMES[pane]} side`}
                value={prefs.layout.dock[pane]}
                onChange={(dock) => movePane(pane, dock)}
                options={DOCKS.map((d) => [d, DOCK_NAMES[d], DOCK_ICONS[d]])}
              />
              <button className="icon-btn" title="Earlier in its side" disabled={hidden || at <= 0} onClick={() => shiftPane(pane, -1)}>
                <ArrowUp size={14} />
              </button>
              <button className="icon-btn" title="Later in its side" disabled={hidden || at < 0 || at === mates.length - 1} onClick={() => shiftPane(pane, 1)}>
                <ArrowDown size={14} />
              </button>
              <Switch label={`Show the ${PANE_NAMES[pane].toLowerCase()}`} on={!hidden} onChange={(on) => setPaneHidden(pane, !on)} />
            </Row>
          );
        })}
      </Section>
      <Section title="Focus">
        <Row label="Tabs area" hint={`${keyLabel("mod+shift+enter")} cycles these from anywhere. Tall folds the panes above and below the tabs; Full hides every pane.`}>
          <Segmented
            label="Focus"
            value={prefs.pane}
            onChange={(pane) => setPrefs({ pane })}
            options={[
              ["split", "Normal"],
              ["tall", "Tall"],
              ["full", "Full"],
            ]}
          />
        </Row>
      </Section>
    </div>
  );
}

function PaneChip({ pane }: { pane: PaneId }) {
  const hidden = usePrefs((p) => p.layout.hidden.includes(pane));
  return (
    <span
      className={`pane-chip ${hidden ? "hidden" : ""}`}
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData("text/x-robotrun-pane", pane);
        event.dataTransfer.effectAllowed = "move";
      }}
      title="Drag to another side"
    >
      {PANE_NAMES[pane]}
      <button
        className="chip-x"
        title={hidden ? "Show" : "Hide"}
        aria-label={hidden ? `Show the ${PANE_NAMES[pane]}` : `Hide the ${PANE_NAMES[pane]}`}
        onClick={() => setPaneHidden(pane, !hidden)}
      >
        {hidden ? <Eye size={11} /> : <EyeOff size={11} />}
      </button>
    </span>
  );
}

// ---- other sections ----

const SORT_EXAMPLES: Record<SortBy, string> = {
  natural: "T1, T2, T10, T20, T123",
  lexical: "T1, T10, T123, T2, T20",
  modified: "By the date each suite file was last changed",
};

function ExplorerSection() {
  const sort = usePrefs((p) => p.treeSort);
  const change = (partial: Partial<typeof sort>) => setPrefs((p) => ({ treeSort: { ...p.treeSort, ...partial } }));
  const isDefault =
    sort.by === DEFAULT_TREE_SORT.by &&
    sort.descending === DEFAULT_TREE_SORT.descending &&
    sort.directoriesFirst === DEFAULT_TREE_SORT.directoriesFirst;
  return (
    <div className="set-stack">
      <Section
        title="Explorer order"
        intro="How folders and suite files are sorted, at every level of the test explorer. Tests stay in the order Robot runs them. Open folders and the selection are kept when the order changes."
        actions={
          <button
            className="btn sm"
            disabled={isDefault}
            title="Back to the default order: by name (character code), A to Z, folders first"
            onClick={() => {
              setPrefs({ treeSort: { ...DEFAULT_TREE_SORT } });
              toast("Explorer order reset");
            }}
          >
            <RotateCcw size={13} /> Default order
          </button>
        }
      >
        <Row label="Sort by" hint={SORT_EXAMPLES[sort.by]}>
          <Segmented
            label="Sort by"
            value={sort.by}
            onChange={(by) => change({ by })}
            options={[
              ["natural", "Natural"],
              ["lexical", "Name"],
              ["modified", "Last modified"],
            ]}
          />
        </Row>
        <Row
          label="Direction"
          hint={sort.by === "modified" ? "Oldest first, or newest first." : "A to Z (and 0 to 9), or the reverse."}
        >
          <Segmented
            label="Direction"
            value={sort.descending ? "descending" : "ascending"}
            onChange={(value) => change({ descending: value === "descending" })}
            options={
              sort.by === "modified"
                ? [
                    ["ascending", "Oldest first", ArrowUp],
                    ["descending", "Newest first", ArrowDown],
                  ]
                : [
                    ["ascending", "Ascending", ArrowUp],
                    ["descending", "Descending", ArrowDown],
                  ]
            }
          />
        </Row>
        <Row label="Folders first" hint="Folders above suite files at each level, whatever the order. Off, they mix by the same order.">
          <Switch label="Folders first" on={sort.directoriesFirst} onChange={(directoriesFirst) => change({ directoriesFirst })} />
        </Row>
      </Section>
    </div>
  );
}

function MapSection() {
  const prefs = usePrefs();
  return (
    <div className="set-stack">
      <Section title="Test map" intro="The heat map on the dashboard and the monitor: one cell per test, coloured by its result.">
        <Row label="Group tests" hint="By suite file, or the whole suite in execution order.">
          <Segmented
            label="Group tests"
            value={prefs.mapView}
            onChange={(mapView) => setPrefs({ mapView })}
            options={[
              ["family", "By family"],
              ["whole", "Whole suite"],
            ]}
          />
        </Row>
        <Row label="Failed suites first" hint="Suite files with failures move to the top of the map.">
          <Switch label="Failed suites first" on={prefs.mapFailedFirst} onChange={(mapFailedFirst) => setPrefs({ mapFailedFirst })} />
        </Row>
      </Section>
    </div>
  );
}

function ConsoleSection() {
  const prefs = usePrefs();
  return (
    <div className="set-stack">
      <Section title="Console">
        <Row label="Wrap long lines" hint="Otherwise long lines scroll sideways, as in a terminal.">
          <Switch label="Wrap long lines" on={prefs.consoleWrap} onChange={(consoleWrap) => setPrefs({ consoleWrap })} />
        </Row>
        <Row label="Text size" hint="Also used for test source.">
          <div className="range">
            <input
              type="range"
              min={10}
              max={18}
              value={prefs.codeSize}
              aria-label="Console text size"
              onChange={(event) => setPrefs({ codeSize: Number(event.target.value) })}
            />
            <span className="mono">{prefs.codeSize}px</span>
          </div>
        </Row>
      </Section>
      <Section title="When a run starts and ends">
        <Row label="Show the console when a run starts">
          <Switch label="Show the console when a run starts" on={prefs.autoConsole} onChange={(autoConsole) => setPrefs({ autoConsole })} />
        </Row>
        <Row label="Show the results when a run ends" hint="Only if the console is still showing.">
          <Switch label="Show the results when a run ends" on={prefs.autoResults} onChange={(autoResults) => setPrefs({ autoResults })} />
        </Row>
      </Section>
    </div>
  );
}

function MonitorSection() {
  const prefs = usePrefs();
  return (
    <div className="set-stack">
      <Section
        title="Monitor"
        intro="The full-screen live dashboard for long runs. Open it with M, or #monitor in the URL on a second screen."
        actions={
          <button className="btn sm primary" onClick={() => setView({ monitor: true })}>
            <MonitorPlay size={13} /> Open the monitor
          </button>
        }
      >
        {MONITOR_CARDS.map(([card, label]) => (
          <Row key={card} label={`Show “${label}”`}>
            <Switch
              label={`Show ${label}`}
              on={prefs.monitorCards[card]}
              onChange={(on) => setPrefs((p) => ({ monitorCards: { ...p.monitorCards, [card]: on } }))}
            />
          </Row>
        ))}
        <Row label="Keep the screen awake" hint="While the monitor is open, where the browser allows it.">
          <Switch label="Keep the screen awake" on={prefs.monitorWakeLock} onChange={(monitorWakeLock) => setPrefs({ monitorWakeLock })} />
        </Row>
      </Section>
    </div>
  );
}

const SHORTCUTS: [string, string][] = [
  ["mod+enter", "Review and run the selection; confirm a run"],
  ["mod+shift+A", "Review a run of the whole project"],
  ["mod+.", "Stop the run"],
  ["alt+R", "Reload the test suites"],
  ["mod+K", "Search tests"],
  ["mod+shift+enter", "Cycle focus: normal, tall, full"],
  ["M", "Monitor mode"],
  ["F", "Full screen (in the monitor)"],
  ["mod+,", "Settings"],
  ["?", "This list of shortcuts"],
  ["esc", "Close a dialog, the monitor or settings"],
];

function Shortcuts() {
  return (
    <div className="set-stack">
      <Section title="Keyboard shortcuts">
        <div className="shortcut-list">
          {SHORTCUTS.map(([keys, what]) => (
            <div key={keys} className="shortcut">
              <span>{what}</span>
              <span className="keys">
                {keyParts(keys).map((k) => (
                  <kbd key={k}>{k}</kbd>
                ))}
              </span>
            </div>
          ))}
        </div>
      </Section>
    </div>
  );
}

function Advanced() {
  const input = useRef<HTMLInputElement>(null);
  const [confirm, setConfirm] = useState(false);
  return (
    <div className="set-stack">
      <Section
        title="Settings file"
        intro={
          <>
            RobotRun keeps these settings in <span className="mono">web-settings.json</span> in its configuration folder
            (<span className="mono">~/.config/robotrun</span> on Linux and macOS), so the desktop app and every browser share
            them, and an open window follows changes made in another.
          </>
        }
      >
        <Row label="Export settings" hint="Everything on this page, custom themes included, as one file.">
          <button className="btn sm" onClick={() => download("robotrun-settings.json", JSON.stringify(usePrefs.getState(), null, 2) + "\n")}>
            <Download size={13} /> Export…
          </button>
        </Row>
        <Row label="Import settings" hint="Replaces the current settings with a file exported here.">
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
        <Row label="Reset everything" hint="Back to the default themes, layout and options. Custom themes are deleted.">
          {confirm ? (
            <>
              <button className="btn sm" onClick={() => setConfirm(false)}>
                Keep
              </button>
              <button
                className="btn sm danger"
                onClick={() => {
                  resetPrefs();
                  setConfirm(false);
                  toast("Settings reset");
                }}
              >
                Reset and delete custom themes
              </button>
            </>
          ) : (
            <button className="btn sm danger-outline" onClick={() => setConfirm(true)}>
              <RotateCcw size={13} /> Reset…
            </button>
          )}
        </Row>
      </Section>
    </div>
  );
}
