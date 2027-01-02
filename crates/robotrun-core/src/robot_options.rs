//! Every command-line option of `robot`, once: what it is called, what it
//! does, what it takes, and whether RobotRun lets you set it. The checks of
//! `robot.extra_args`, the overrides (`overrides::settings`) and both apps'
//! settings come from this table; `tests/robot_options.rs` compares it with
//! `robot --help`.
//!
//! An option that could change which tests run, or where their results go,
//! behind the reviewed plan is `Managed`: it is listed with the reason, and
//! cannot be set.
use anyhow::{Result, bail};
use serde::Serialize;
use std::path::Path;

/// One option of `robot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RobotOption {
    /// How `Overrides` and the apps name it. The options that had a field of
    /// their own before this table keep that field's name.
    pub key: &'static str,
    /// The long option without its dashes.
    pub name: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub group: Group,
    pub kind: Kind,
}

/// What an option takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", content = "detail", rename_all = "camelCase")]
pub enum Kind {
    /// On or off.
    Flag,
    Text,
    Number,
    /// One of these; `check_value` says what else is accepted.
    Choice(&'static [&'static str]),
    /// Can be given many times.
    List,
    /// RobotRun sets it, or refuses it: why, and what to use instead.
    Managed(&'static str),
}

/// Options that belong together, for the headings of a long list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Variables,
    Execution,
    Selection,
    Suite,
    Files,
    Log,
    Console,
    Other,
}
impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::Variables => "Variables and libraries",
            Self::Execution => "Execution",
            Self::Selection => "Which tests run",
            Self::Suite => "Suite details",
            Self::Files => "Result files",
            Self::Log => "Log and report",
            Self::Console => "Console",
            Self::Other => "Other",
        }
    }
}

const fn option(
    group: Group,
    name: &'static str,
    kind: Kind,
    label: &'static str,
    help: &'static str,
) -> RobotOption {
    keyed(name, group, name, kind, label, help)
}
const fn keyed(
    key: &'static str,
    group: Group,
    name: &'static str,
    kind: Kind,
    label: &'static str,
    help: &'static str,
) -> RobotOption {
    RobotOption {
        key,
        name,
        label,
        help,
        group,
        kind,
    }
}

/// The key of "Other Robot options": arguments typed as they are.
pub const EXTRA_ARGS: &str = "extraArgs";
/// The option the results folder is passed as (`Command::SetResultsDir`).
pub const OUTPUT_DIR: &str = "outputdir";

const SELECT: &str = "Pick tests in the explorer: RobotRun passes exactly those.";
const FILE_NAME: &str =
    "RobotRun reads the results back under this name. Change the results folder instead.";

/// In the order the apps show them.
// A row per option reads as the table it is.
#[rustfmt::skip]
pub const OPTIONS: &[RobotOption] = {
    use Group::*;
    use Kind::*;
    &[
        // Variables and libraries
        keyed("variables", Variables, "variable", List, "Robot variables", "Sets a variable of the tests, as NAME:VALUE."),
        option(Variables, "variablefile", List, "Variable files", "Python or YAML files to read variables from. Arguments go after a colon: vars.py:staging."),
        option(Variables, "pythonpath", List, "Python paths", "More places to look for libraries and resources. Absolute, or relative to the project."),
        option(Variables, "language", List, "Languages", "Languages the test files are written in: a name, a code such as fi, or a language file. RobotRun itself lists only tests under English section headers."),
        // Execution
        option(Execution, "dryrun", Flag, "Dry run", "Checks the tests without running library keywords. Tests with no mistakes show as passed."),
        option(Execution, "exitonfailure", Flag, "Stop at the first failure", "Tests that have not run yet are then marked as failed."),
        option(Execution, "exitonerror", Flag, "Stop on errors", "Stops when a test file or a library cannot be read, instead of going on without it."),
        option(Execution, "skipteardownonexit", Flag, "Skip teardowns when stopped", "Leaves out the teardowns when the run stops early."),
        option(Execution, "skip", List, "Skip tags", "Tests with these tags are skipped, and shown as skipped. Patterns work."),
        option(Execution, "skiponfailure", List, "Skip on failure tags", "Tests with these tags are marked as skipped, not failed, when they fail."),
        option(Execution, "randomize", Text, "Random order", "Runs in a random order: all, suites, tests or none. Add a number to repeat an order: all:1234."),
        option(Execution, "rpa", Flag, "Task mode", "Calls tests \"tasks\" in the log and the report."),
        option(Execution, "nostatusrc", Flag, "Exit code 0 on failures", "Robot ends with code 0 when tests fail. RobotRun still shows the failures."),
        keyed("listeners", Execution, "listener", List, "Listeners", "Classes or modules told about the run as it goes. Arguments go after a colon: MyListener.py:arg."),
        // Which tests run
        option(Selection, "include", List, "Include tags", "Only tests with these tags run: smoke, req-*, fooANDbar, NOTwip. The review lists exactly the tests that are left."),
        option(Selection, "exclude", List, "Exclude tags", "Tests with these tags are left out."),
        option(Selection, "test", Managed(SELECT), "Tests by name", "Selects tests by name."),
        option(Selection, "task", Managed(SELECT), "Tasks by name", "The same as --test."),
        option(Selection, "suite", Managed(SELECT), "Suites by name", "Selects suites by name."),
        option(Selection, "rerunfailed", Managed("Use Rerun failed."), "Rerun failed tests", "Selects the tests that failed in an earlier output file."),
        option(Selection, "rerunfailedsuites", Managed("Use Rerun failed, or pick the suites in the explorer."), "Rerun failed suites", "Selects the suites that failed in an earlier output file."),
        option(Selection, "parseinclude", Managed("RobotRun passes the files of the selected tests."), "Files to read", "Reads only the files that match."),
        option(Selection, "extension", Managed("RobotRun finds tests in .robot files only."), "File extensions", "Reads files with this extension."),
        option(Selection, "parser", Managed("RobotRun cannot list the tests of a custom parser, so it cannot show what would run."), "Custom parsers", "Reads test files of other formats."),
        option(Selection, "prerunmodifier", Managed("It can add, remove or rename tests after you reviewed them."), "Pre-run modifiers", "Changes the suite by code just before it runs."),
        option(Selection, "runemptysuite", Managed("RobotRun never starts a run without tests."), "Run empty suites", "Lets a run without any test succeed."),
        // Suite details
        option(Suite, "name", Managed("It would rename every test, and RobotRun finds results by these names. Set a report title instead."), "Suite name", "Names the top level suite."),
        option(Suite, "doc", Text, "Documentation", "Documentation of the top level suite, or the path of a file with it."),
        option(Suite, "metadata", List, "Metadata", "Facts about the top level suite, as NAME:VALUE: Version:1.2."),
        option(Suite, "settag", List, "Set tags", "Adds these tags to every test of the run. They do not change which tests run."),
        // Result files
        option(Files, OUTPUT_DIR, Managed("Set the results folder: every run gets a new folder in it."), "Results folder", "Where output.xml, log.html and report.html go."),
        option(Files, "output", Managed(FILE_NAME), "XML output file", "The name of output.xml."),
        option(Files, "log", Managed(FILE_NAME), "Log file", "The name of log.html."),
        option(Files, "report", Managed(FILE_NAME), "Report file", "The name of report.html."),
        option(Files, "timestampoutputs", Managed("Every run already has a folder named after its time."), "Timestamps in file names", "Adds the time to the names of the result files."),
        option(Files, "xunit", Text, "xUnit file", "Also writes the results in the xUnit format, for other tools: xunit.xml. A plain name goes to the folder of the run."),
        option(Files, "debugfile", Text, "Debug file", "Also writes what happens during the run to a text file: debug.txt. A plain name goes to the folder of the run."),
        option(Files, "legacyoutput", Flag, "Old output format", "Writes output.xml as Robot Framework 6 did, for tools that cannot read the new format."),
        // Log and report
        option(Log, "loglevel", Choice(&["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "NONE", "TRACE:INFO", "DEBUG:INFO"]), "Log level", "How much goes to the log. After a colon: the level shown when the log opens."),
        keyed("logTitle", Log, "logtitle", Text, "Log title", "The title of log.html."),
        keyed("reportTitle", Log, "reporttitle", Text, "Report title", "The title of report.html."),
        option(Log, "reportbackground", Text, "Report colors", "Background colors for passed, failed and skipped: green:red:yellow."),
        keyed("splitLog", Log, "splitlog", Flag, "Split log", "Splits the log into parts that load when opened, for large runs."),
        option(Log, "maxerrorlines", Text, "Error message lines", "The most lines of an error message in the report: 10 or more, or NONE for all. Robot's default is 40."),
        option(Log, "maxassignlength", Number, "Assigned value length", "The most characters of an assigned value in the log. 0 hides the values. Robot's default is 200."),
        option(Log, "suitestatlevel", Number, "Suite statistics levels", "How many levels of suites the statistics show."),
        option(Log, "tagstatinclude", List, "Tags in statistics", "Shows only these tags in the statistics."),
        option(Log, "tagstatexclude", List, "Tags left out of statistics", "Hides these tags in the statistics."),
        option(Log, "tagstatcombine", List, "Combined tag statistics", "Counts tags together, as TAGS:NAME: smokeANDapi:Smoke API."),
        option(Log, "tagdoc", List, "Tag documentation", "Describes a tag, as PATTERN:TEXT."),
        option(Log, "tagstatlink", List, "Tag links", "Adds a link to a tag, as PATTERN:LINK:TITLE."),
        option(Log, "expandkeywords", List, "Expand keywords", "Opens matching keywords in the log: name:PATTERN or tag:PATTERN."),
        option(Log, "removekeywords", List, "Remove keywords", "Leaves keyword data out of the log: all, passed, for, while, wuks, name:PATTERN or tag:PATTERN."),
        option(Log, "flattenkeywords", List, "Flatten keywords", "Joins the messages of nested keywords in the log: for, while, iteration, name:PATTERN or tag:PATTERN."),
        option(Log, "prerebotmodifier", List, "Result modifiers", "Changes the results by code before the log and the report are written. RobotRun shows the results of output.xml, which stay as they were."),
        // Console
        option(Console, "console", Choice(&["verbose", "dotted", "quiet", "none"]), "Console output", "RobotRun follows a run by its verbose output. With the others, results show only when the run ends."),
        option(Console, "dotted", Managed("Set the console output to dotted."), "Dotted console", "The same as --console dotted."),
        option(Console, "quiet", Managed("Set the console output to quiet."), "Quiet console", "The same as --console quiet."),
        option(Console, "consolewidth", Number, "Console width", "How many characters a console line has. Robot's default is 78."),
        option(Console, "consolecolors", Choice(&["auto", "on", "ansi", "off"]), "Console colors", "Whether Robot colors its console output."),
        option(Console, "consolelinks", Choice(&["auto", "off"]), "Console links", "Whether the paths of the result files are links. Needs Robot Framework 7.1 or later."),
        option(Console, "consolemarkers", Choice(&["auto", "on", "off"]), "Console markers", "A dot on the console as each keyword of a test ends. RobotRun turns it on."),
        // Other
        option(Other, "argumentfile", Managed("The review could not show what is in it. Set its options here instead."), "Argument files", "Reads more options from a file."),
        keyed(EXTRA_ARGS, Other, "", List, "Other Robot options", "Options typed as Robot takes them, one per entry: --loglevel=DEBUG."),
    ]
};

/// The option RobotRun knows as `key`.
pub fn by_key(key: &str) -> Option<&'static RobotOption> {
    OPTIONS.iter().find(|option| option.key == key)
}

impl RobotOption {
    /// `--loglevel`; empty for "Other Robot options".
    pub fn flag(&self) -> String {
        match self.name {
            "" => String::new(),
            name => format!("--{name}"),
        }
    }

    /// Whether it can stand in `robot.extra_args`. The options with a list of
    /// their own (`Config::variables`…) are passed from there, and RobotRun
    /// applies the tags itself.
    pub(crate) fn in_extra_args(&self) -> bool {
        !self.name.is_empty()
            && !matches!(self.kind, Kind::Managed(_))
            && !["variable", "pythonpath", "listener", "include", "exclude"].contains(&self.name)
    }

    /// Refuse a value that would break the reviewed plan or RobotRun's files.
    pub(crate) fn check_safe(&self, value: &str) -> Result<()> {
        match self.name {
            "console" if !["verbose", "dotted", "quiet", "none"].contains(&value) => bail!(
                "Custom Robot console classes are not supported because they can alter the confirmed selection. Use verbose, dotted, quiet or none"
            ),
            "xunit" => self.check_file(value, "xml"),
            "debugfile" => self.check_file(value, "txt"),
            _ => Ok(()),
        }
    }

    /// Robot replaces the file it is told to write: not one of the run's own,
    /// nor a test file. `extension` is what Robot adds to a name without one.
    fn check_file(&self, value: &str, extension: &str) -> Result<()> {
        if value.eq_ignore_ascii_case("none") {
            return Ok(());
        }
        let path = Path::new(value).with_extension(
            (Path::new(value).extension())
                .map_or(extension.into(), |own| own.to_string_lossy().into_owned()),
        );
        let name = (path.file_name())
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let own = [
            "output.xml",
            "log.html",
            "report.html",
            "selection.args",
            "console-stdout.txt",
            "console-stderr.txt",
        ];
        if name.is_empty() || value.ends_with(std::path::is_separator) {
            bail!("{} needs a file name, not {value:?}", self.flag());
        }
        if own.contains(&name.as_str()) || name.starts_with("robotrun-") {
            bail!(
                "{} cannot be {value:?}: the run already has a file with that name",
                self.flag()
            );
        }
        if name.ends_with(".robot") || name.ends_with(".resource") {
            bail!(
                "{} cannot be {value:?}: it would replace a test file",
                self.flag()
            );
        }
        Ok(())
    }

    /// Refuse a value typed in the settings that Robot would refuse, before a
    /// run starts, naming the option.
    pub(crate) fn check_value(&self, value: &str) -> Result<()> {
        if value.trim().is_empty() || value.chars().any(char::is_control) {
            bail!("{} takes a non-empty line of text", self.flag());
        }
        let number = |text: &str| text.trim().parse::<i64>().is_ok();
        let valid = match self.name {
            "loglevel" => {
                const LEVELS: [&str; 6] = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "NONE"];
                let known =
                    |part: &str| LEVELS.contains(&part.trim().to_ascii_uppercase().as_str());
                if value.split(':').count() > 2 || !value.split(':').all(known) {
                    bail!(
                        "Invalid log level {value:?}; use {} or LEVEL:DEFAULT",
                        LEVELS.join(", ")
                    );
                }
                true
            }
            "randomize" => {
                let (what, seed) = value.split_once(':').unwrap_or((value, "0"));
                ["all", "suites", "tests", "none"].contains(&what.to_ascii_lowercase().as_str())
                    && number(seed)
            }
            "maxerrorlines" => {
                value.eq_ignore_ascii_case("none")
                    || value.trim().parse::<i64>().is_ok_and(|lines| lines >= 10)
            }
            _ => match self.kind {
                Kind::Number => number(value),
                Kind::Choice(choices) => choices.iter().any(|c| c.eq_ignore_ascii_case(value)),
                _ => true,
            },
        };
        if !valid {
            bail!("Invalid value {value:?} for {}. {}", self.flag(), self.help);
        }
        self.check_safe(value)
    }

    /// The arguments that pass `value`.
    pub(crate) fn args(&self, value: &str) -> Vec<String> {
        // On its own, a value such as `-1` reads as an option.
        if value.starts_with('-') {
            vec![format!("{}={value}", self.flag())]
        } else {
            vec![self.flag(), value.to_owned()]
        }
    }
}
