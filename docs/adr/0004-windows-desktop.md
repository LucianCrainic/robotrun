# ADR 0004 — The desktop app on Windows

Status: accepted. Builds on [ADR 0001](0001-core-engine.md) and
[ADR 0003](0003-sorting-overrides-recovery.md); every rule there still holds unless
this record changes it.

## 1. Context

Each desktop release should also have a file for Windows. The desktop app is a window
over a local server, which Tauri can build there.

The engine was written for Unix. It uses process groups, signals, `setsid`, `/bin/sh`,
`flock`, the password database and file modes directly. A run must outlive its window
(ADR 0003 D3 to D6) on every system, and that part has no direct counterpart on
Windows.

## 2. Decisions

### D1. Windows is supported for the desktop app only

`robotrun-core`, `robotrun-desktop` and `robotrun-web` build and are tested on Windows.
`robotrun`, the terminal app, stays on Linux and macOS, and its build says so. Windows 10
and 11 on `x86_64` are supported; ARM can follow when someone asks for it.

### D2. On Windows, RobotRun's own program leads a run

On Linux and macOS a `/bin/sh` script in its own session leads a run, as before. On
Windows the front-end starts its own `.exe` again with a hidden first argument. That
helper:

- starts Robot in a hidden console, with the console files as its output;
- puts itself in a job object that ends with it, so Robot and everything the tests
  start live exactly as long as the helper;
- looks for the file `robotrun-stop` in the run directory every 50 ms. When it is there,
  the helper presses Ctrl-C in Robot's console, and Robot stops and writes its results;
- writes `robotrun-exit` at the end, as the script does.

So "is the run alive" and "kill the run" are questions about one process. A file carries
the stop request because only a process in Robot's console can press Ctrl-C there, and
because it also works for a run that another RobotRun started. After two seconds
RobotRun ends the helper, and with it the run.

A front-end calls `execution::run_helper()` before anything else. It does nothing on
Linux and macOS.

Two alternatives were rejected: a second `.exe`, which would be one more file to build,
sign and find; and `cmd` or PowerShell scripts, which would put arguments in a script.

### D3. One module holds what differs

`robotrun-core/src/sys` has a file for Unix and one for Windows with the same functions:
locks, process identity, starting and ending a run, the account's home, the console's
encoding. Nothing else in core calls the system directly. Names and places that differ
(`bin` or `Scripts`) stay where they are used, behind `cfg!`.

Windows needs `windows-sys`, on that system only. Tokio already brings the same version,
so nothing new is downloaded or trusted.

### D4. Files for the owner only

On Windows the state file, the manifest and the lock have no mode 0600. They are in the
user's profile, which other accounts cannot read. A results folder or an `XDG_*`
directory elsewhere has the permissions of its parent.

### D5. Console text

Python writes redirected output in the system's code page on Windows, and in UTF-8 when
asked to. RobotRun reads a line as UTF-8 when it is valid UTF-8, else as the code page.
It does not set `PYTHONIOENCODING` or `PYTHONUTF8`: the tests' own programs would
inherit them, and a run must behave as it does without RobotRun.

### D6. Places

The same rule as on Linux and macOS, with `USERPROFILE` as the home:
`C:\Users\you\.config\robotrun`, `C:\Users\you\.local\state\robotrun` and
`C:\Users\you\.robotrun`. One rule for every system is easier to document and support
than `AppData`.

### D7. An installer, not signed yet

Releases have one NSIS installer. It installs for the current user, needs no
administrator, and adds WebView2 where it is missing. It is not signed, so SmartScreen
warns about it, and the documentation says how to go on.

Signing is left for when there is a certificate. Certificates are now issued on hardware
or in a cloud service, not as a file, so how the release job signs depends on which one
is bought.

## 3. Consequences

- The `.exe` is in use while a run goes on, also with the window closed. Installing or
  removing RobotRun then asks first, and stops the run if you go on. The next RobotRun
  shows that run as interrupted.
- Nothing a test starts outlives the run. On Linux a program can, with `setsid`. The job
  could allow it too, but then every program that Git's `bash` starts would leave the job
  unasked and go on after a stop. So Windows refuses to start a program that asks to
  leave (`CREATE_BREAKAWAY_FROM_JOB`), with "access denied".
- If RobotRun itself was started in a job that allows no breakaway (some terminals and
  remote tools do this), a run ends when that job does.
- A command line on Windows holds 32,767 characters, so large selections move to an
  argument file earlier.
- Names of environment variables ignore case on Windows: an override of `path` changes
  `Path`.
- The displayed command uses POSIX quoting on every system.

## 4. Tests

CI runs the tests of the engine and the desktop app on a Windows runner, against the
oldest and newest supported Robot Framework. Among them: a run goes on without its
front-end and is adopted, a stop lets Robot write its results, a Robot that ignores the
stop is ended with everything it started, and console text in the code page is read.
The fake programs of the tests are shell scripts on every system; on Windows, Git's
`bash` runs them.

The release job installs the app, opens its window, runs the demo project through it and
removes it. Both use Windows Server. Windows 10 and 11, SmartScreen and the installer's
pages need a person.
