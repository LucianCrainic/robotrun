// Messages between the UI and the server (see ../src/view.rs, ../src/wire.rs).

export interface TestView {
  id: string;
  name: string;
  suite: string;
  path: string;
  line: number;
  endLine: number;
  tags: string[];
  doc: string;
  setup: string | null;
  teardown: string | null;
  timeout: string | null;
  template: string | null;
}

export interface SuiteView {
  name: string;
  longName: string;
  path: string;
  tests: number[];
}

export type NodeKind = "directory" | "suite" | "test";

export interface NodeView {
  key: string;
  label: string;
  depth: number;
  kind: NodeKind;
  tests: number[];
  codeEnd: number;
  titleStart: number;
}

export interface ProjectView {
  root: string;
  name: string;
  tests: TestView[];
  suites: SuiteView[];
  nodes: NodeView[];
  tags: [string, number][];
  warnings: string[];
  discoveryMs: number;
}

export type Scope = "selected" | "matching" | "selectedMatching" | "project";
export type Verdict = "running" | "cancelled" | "error" | "idle" | "failed" | "passed";
export type ResultStatus = "pass" | "fail" | "skip";

export interface Sections {
  tree: { generation: number; visible: number[]; expanded: number[]; matching: number[] };
  selection: { selected: number[]; selectedMatching: number; scope: Scope; scopeLabel: string };
  filter: {
    search: string;
    suite: string;
    directory: string;
    expression: string;
    error: string | null;
    editing: boolean;
  };
  /** `codes[i]`: `P`, `F`, `S` or `.` for project test `i`. */
  statuses: { codes: string; running: number | null };
  /** The tests the active or last run planned, in project order. */
  plan: { planned: number[] };
  results: Record<string, TestResultView>;
  /** When each test of the live run finished: `[test, code, unix ms]`. */
  timeline: { run: number; from: number; events: TimelineEvent[] };
  run: {
    phase: "idle" | "launching" | "running";
    active: boolean;
    verdict: Verdict;
    liveVerdict: Verdict;
    passed: number;
    failed: number;
    skipped: number;
    planned: number;
    elapsedMs: number;
    startedAtMs: number | null;
    /** Wall-clock start of the test now running. */
    runningSinceMs: number | null;
    exitCode: number | null;
    resultError: string | null;
    label: string;
    /** Automatic reruns of failures (0: off), and which rerun this run is (0: none). */
    rerunFailed: number;
    rerunAttempt: number;
    viewingActive: boolean;
    viewedId: string | null;
    resultsReset: boolean;
    refreshing: boolean;
    command: string | null;
    artifacts: { id: string; dir: string; log: boolean; report: boolean } | null;
  };
  dialogs: {
    review: Review | null;
    cancelPrompt: { quit: boolean } | null;
    pendingDelete: string[] | null;
  };
  history: { entries: HistoryEntry[] };
  environments: {
    list: EnvironmentView[];
    current:
      | { kind: "resolving" }
      | { kind: "environment"; interpreter: string; name: string | null; robot: string | null; python: string | null; reason: string }
      | { kind: "command"; program: string; python: boolean; reason: string };
    warning: string | null;
    scanning: boolean;
  };
}

export interface TestResultView {
  status: ResultStatus;
  message: string;
  elapsedMs: number | null;
  start: string | null;
}

export type TimelineEvent = [test: number, code: "P" | "F" | "S", at: number];

/** Per-test result changes since the previous state message. */
export interface ResultsPatch {
  set: Record<string, TestResultView>;
  remove: number[];
}

export type Review =
  | {
      ok: true;
      target: string | null;
      kind: "run" | "merge";
      sources: string[];
      tests: number;
      scope: Scope;
      scopeLabel: string;
      filterExpression: string;
      selectedSuites: string[];
      command: string;
      cwd: string;
      outputDir: string;
      virtualEnv: string | null;
    }
  | { ok: false; target: string | null; error: string };

export interface Counts {
  passed: number;
  failed: number;
  skipped: number;
}

export interface HistoryEntry {
  id: string;
  dir: string;
  startedMs: number | null;
  counts: Counts | null;
  verdict: string | null;
  scope: string | null;
  elapsedMs: number | null;
  exitCode: number | null;
  planned: number | null;
  command: string | null;
  environment: { name: string; python: string | null; robot: string | null } | null;
  pinned: boolean;
  mergedFrom: string[];
  missingSources: string[];
  broken: string | null;
  loaded: "no" | "loading" | "ready" | "failed";
  loadError: string | null;
  hasLog: boolean;
  hasReport: boolean;
}

export interface EnvironmentView {
  name: string;
  source: string;
  root: string;
  interpreter: string;
  probe: "pending" | "ready" | "failed";
  python: string | null;
  robot: string | null;
  error: string | null;
  active: boolean;
}

export interface SourceView {
  test: number;
  startLine: number;
  lines: { text: string; tokens: [number, number, string][] }[];
}

export interface ProfileView {
  name: string;
  root: string;
  python: string | null;
  pythonLabel: string | null;
  problem: string | null;
  open: boolean;
}

export interface SuiteEnvironment {
  name: string;
  source: string;
  interpreter: string;
}

export type ServerMessage =
  | {
      type: "project";
      version: number;
      project: ProjectView;
      /** A test suite is open; else the project is an empty placeholder. */
      configured: boolean;
      /** The server can show a native file and folder chooser. */
      canPick: boolean;
    }
  | { type: "picked"; purpose: string; path: string | null }
  | { type: "state"; seq: number; full?: boolean; sections: Partial<Sections> & { resultsPatch?: ResultsPatch } }
  | { type: "log"; epoch: number; from: number; lines: [boolean, string][]; pending: [boolean, string] | null }
  | { type: "toast"; text: string; error: boolean }
  | { type: "source"; source: SourceView | null }
  | { type: "profiles"; profiles: { last: string | null; list: ProfileView[] } | null; error?: string }
  | { type: "suiteEnvironments"; path: string; list: SuiteEnvironment[] }
  | { type: "opening"; name: string }
  | { type: "settings"; settings: unknown; from?: string | null; error?: string }
  | { type: "runStarted" }
  | { type: "runEnded" }
  | { type: "showOutput" }
  | { type: "promptEnvironment" }
  | { type: "resync" };

/** A core `Command` (camelCase `kind`, see wire.rs). */
export type Command =
  | { kind: "toggleExpanded"; key: string }
  | { kind: "setExpanded"; key: string; expanded: boolean }
  | { kind: "expandAll" }
  | { kind: "collapseAll" }
  | { kind: "toggleSelection"; key: string }
  | { kind: "selectAllMatching" }
  | { kind: "clearSelection" }
  | { kind: "cycleScope"; forward: boolean }
  | { kind: "beginFilterEdit" }
  | { kind: "setFilterField"; field: "search" | "suite" | "directory" | "expression"; value: string }
  | { kind: "addTag"; tag: string }
  | { kind: "appendOperator"; operator: "AND" | "OR" | "NOT" | "(" | ")" }
  | { kind: "removeLastTerm" }
  | { kind: "clearFilter" }
  | { kind: "applyFilterEdit" }
  | { kind: "cancelFilterEdit" }
  | { kind: "reviewSelection" }
  | { kind: "reviewNode"; key: string }
  | { kind: "reviewResult"; index: number }
  | { kind: "reviewFailed" }
  | { kind: "reviewProject" }
  | { kind: "reviewLastRun" }
  | { kind: "closeReview" }
  | { kind: "confirmRun" }
  | { kind: "setRerunFailed"; attempts: number }
  | { kind: "requestCancel" }
  | { kind: "confirmCancel" }
  | { kind: "dismissCancel" }
  | { kind: "refresh" }
  | { kind: "refreshEnvironments" }
  | { kind: "selectEnvironment"; interpreter: string }
  | { kind: "selectRobotCommand" }
  | { kind: "refreshHistory" }
  | { kind: "viewRun"; id: string }
  | { kind: "focusRun"; id: string }
  | { kind: "resetResults" }
  | { kind: "mergeRuns"; ids: string[] }
  | { kind: "togglePin"; id: string }
  | { kind: "deleteRuns"; ids: string[] }
  | { kind: "confirmDelete" }
  | { kind: "dismissDelete" };

export type ClientMessage =
  | { type: "command"; command: Command }
  | { type: "source"; test: number }
  | { type: "openProject"; path: string; python?: string | null }
  | { type: "setScope"; scope: Scope }
  | { type: "profiles" }
  | { type: "saveProfile"; editing: string | null; profile: { name: string; root: string; python?: string } }
  | { type: "removeProfile"; name: string }
  | { type: "discoverEnvironments"; path: string }
  | { type: "pickPath"; purpose: string; directory: boolean; title: string; start?: string | null }
  | { type: "settings" }
  | { type: "saveSettings"; settings: unknown; from: string };
