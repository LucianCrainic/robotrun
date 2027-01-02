//! Messages from the browser. Each maps to exactly one core `Command`
//! (front-ends send commands and nothing else, ADR 0001), plus a few host
//! requests that are not session state (source text, opening a project).
use robotrun_core::{
    overrides::{OverrideScope, Overrides},
    protocol::{Command, FilterField, Operator},
};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMessage {
    Command {
        command: WireCommand,
    },
    /// Answered by a `source` message.
    Source {
        test: usize,
    },
    /// Switch to another project folder (refused during a run); `python`
    /// is an interpreter or a virtual environment folder.
    OpenProject {
        path: String,
        #[serde(default)]
        python: Option<String>,
    },
    /// Answered by a `profiles` message.
    Profiles,
    /// Answered by `profileSaved` with the same `request`, and its `error`
    /// when the suite was not saved.
    SaveProfile {
        #[serde(default)]
        request: String,
        #[serde(default)]
        editing: Option<String>,
        profile: crate::profiles::Profile,
    },
    RemoveProfile {
        name: String,
    },
    /// A native chooser for a suite folder, a virtual environment or an
    /// interpreter; answered by `picked` with the same `purpose`.
    PickPath {
        purpose: String,
        #[serde(default)]
        directory: bool,
        #[serde(default)]
        title: String,
        #[serde(default)]
        start: Option<String>,
    },
    /// Environments found for a suite folder; answered by `suiteEnvironments`.
    DiscoverEnvironments {
        path: String,
    },
    /// Pick a scope directly; the host cycles the session to it.
    SetScope {
        scope: String,
    },
    /// The environment the next run's process gets; answered by a
    /// `runEnvironment` message (sensitive values masked).
    RunEnvironment,
    /// Answered by a `settings` message.
    Settings,
    /// Store the UI's preferences and pass them to every other browser;
    /// `from` lets the sender skip its own echo.
    SaveSettings {
        settings: serde_json::Value,
        #[serde(default)]
        from: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WireCommand {
    ToggleExpanded {
        key: String,
    },
    SetExpanded {
        key: String,
        expanded: bool,
    },
    ExpandAll,
    CollapseAll,
    ToggleSelection {
        key: String,
    },
    SelectAllMatching,
    ClearSelection,
    CycleScope {
        forward: bool,
    },
    BeginFilterEdit,
    SetFilterField {
        field: String,
        value: String,
    },
    AddTag {
        tag: String,
    },
    AppendOperator {
        operator: String,
    },
    RemoveLastTerm,
    ClearFilter,
    ApplyFilterEdit,
    CancelFilterEdit,
    ReviewSelection,
    ReviewNode {
        key: String,
    },
    ReviewResult {
        index: usize,
    },
    ReviewFailed,
    ReviewProject,
    ReviewLastRun,
    CloseReview,
    ConfirmRun,
    SetRerunFailed {
        attempts: u32,
    },
    /// `null`: the configuration's folder again.
    SetResultsDir {
        dir: Option<String>,
    },
    /// Masked values (`overrides::MASK`) keep what the layer has: the host
    /// restores them before the session sees the layer.
    SetOverrides {
        scope: OverrideScope,
        overrides: Box<Overrides>,
    },
    ResetOverrides {
        scope: Option<OverrideScope>,
    },
    /// Watch another run of the project in progress (ADR 0003 D5).
    AttachRun {
        id: String,
    },
    RequestCancel,
    ConfirmCancel,
    DismissCancel,
    Refresh,
    RefreshEnvironments,
    SelectEnvironment {
        interpreter: PathBuf,
    },
    SelectRobotCommand,
    RefreshHistory,
    ViewRun {
        id: String,
    },
    FocusRun {
        id: String,
    },
    ResetResults,
    MergeRuns {
        ids: Vec<String>,
    },
    TogglePin {
        id: String,
    },
    DeleteRuns {
        ids: Vec<String>,
    },
    ConfirmDelete,
    DismissDelete,
}

impl WireCommand {
    pub fn into_command(self) -> Result<Command, String> {
        use WireCommand as W;
        Ok(match self {
            W::ToggleExpanded { key } => Command::ToggleExpanded { key },
            W::SetExpanded { key, expanded } => Command::SetExpanded { key, expanded },
            W::ExpandAll => Command::ExpandAll,
            W::CollapseAll => Command::CollapseAll,
            W::ToggleSelection { key } => Command::ToggleSelection { key },
            W::SelectAllMatching => Command::SelectAllMatching,
            W::ClearSelection => Command::ClearSelection,
            W::CycleScope { forward } => Command::CycleScope { forward },
            W::BeginFilterEdit => Command::BeginFilterEdit,
            W::SetFilterField { field, value } => Command::SetFilterField {
                field: match field.as_str() {
                    "search" => FilterField::Search,
                    "suite" => FilterField::Suite,
                    "directory" => FilterField::Directory,
                    "expression" => FilterField::Expression,
                    other => return Err(format!("unknown filter field {other:?}")),
                },
                value,
            },
            W::AddTag { tag } => Command::AddTag { tag },
            W::AppendOperator { operator } => Command::AppendOperator(match operator.as_str() {
                "AND" => Operator::And,
                "OR" => Operator::Or,
                "NOT" => Operator::Not,
                "(" => Operator::Open,
                ")" => Operator::Close,
                other => return Err(format!("unknown operator {other:?}")),
            }),
            W::RemoveLastTerm => Command::RemoveLastTerm,
            W::ClearFilter => Command::ClearFilter,
            W::ApplyFilterEdit => Command::ApplyFilterEdit,
            W::CancelFilterEdit => Command::CancelFilterEdit,
            W::ReviewSelection => Command::ReviewSelection,
            W::ReviewNode { key } => Command::ReviewNode { key },
            W::ReviewResult { index } => Command::ReviewResult { index },
            W::ReviewFailed => Command::ReviewFailed,
            W::ReviewProject => Command::ReviewProject,
            W::ReviewLastRun => Command::ReviewLastRun,
            W::CloseReview => Command::CloseReview,
            W::ConfirmRun => Command::ConfirmRun,
            W::SetRerunFailed { attempts } => Command::SetRerunFailed { attempts },
            W::SetResultsDir { dir } => Command::SetResultsDir { dir },
            W::SetOverrides { scope, overrides } => Command::SetOverrides { scope, overrides },
            W::ResetOverrides { scope } => Command::ResetOverrides { scope },
            W::AttachRun { id } => Command::AttachRun { id },
            W::RequestCancel => Command::RequestCancel,
            W::ConfirmCancel => Command::ConfirmCancel,
            W::DismissCancel => Command::DismissCancel,
            W::Refresh => Command::Refresh,
            W::RefreshEnvironments => Command::RefreshEnvironments,
            W::SelectEnvironment { interpreter } => Command::SelectEnvironment { interpreter },
            W::SelectRobotCommand => Command::SelectRobotCommand,
            W::RefreshHistory => Command::RefreshHistory,
            W::ViewRun { id } => Command::ViewRun { id },
            W::FocusRun { id } => Command::FocusRun { id },
            W::ResetResults => Command::ResetResults,
            W::MergeRuns { ids } => Command::MergeRuns { ids },
            W::TogglePin { id } => Command::TogglePin { id },
            W::DeleteRuns { ids } => Command::DeleteRuns { ids },
            W::ConfirmDelete => Command::ConfirmDelete,
            W::DismissDelete => Command::DismissDelete,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_decode_from_tagged_json() {
        let message: ClientMessage = serde_json::from_str(
            r#"{"type":"command","command":{"kind":"setFilterField","field":"expression","value":"smoke AND NOT slow"}}"#,
        )
        .unwrap();
        let ClientMessage::Command { command } = message else {
            panic!("not a command")
        };
        assert_eq!(
            command.into_command().unwrap(),
            Command::SetFilterField {
                field: FilterField::Expression,
                value: "smoke AND NOT slow".into()
            }
        );
    }

    #[test]
    fn unknown_fields_and_operators_are_errors_not_panics() {
        let bad = WireCommand::SetFilterField {
            field: "bogus".into(),
            value: String::new(),
        };
        assert!(bad.into_command().is_err());
        let bad = WireCommand::AppendOperator {
            operator: "XOR".into(),
        };
        assert!(bad.into_command().is_err());
    }

    #[test]
    fn overrides_decode_with_camel_case_fields() {
        let message: ClientMessage = serde_json::from_str(
            r#"{"type":"command","command":{"kind":"setOverrides","scope":"run","overrides":{"env":{"A":"1"},"unsetEnv":["B"],"splitLog":true,"extraArgs":["--nostatusrc"]}}}"#,
        )
        .unwrap();
        let ClientMessage::Command { command } = message else {
            panic!("not a command")
        };
        let Command::SetOverrides { scope, overrides } = command.into_command().unwrap() else {
            panic!("not SetOverrides")
        };
        assert_eq!(scope, OverrideScope::Run);
        assert_eq!(overrides.env["A"], "1");
        assert!(overrides.unset_env.contains("B"));
        assert_eq!(overrides.split_log, Some(true));
        let reset: WireCommand =
            serde_json::from_str(r#"{"kind":"resetOverrides","scope":null}"#).unwrap();
        assert_eq!(
            reset.into_command().unwrap(),
            Command::ResetOverrides { scope: None }
        );
    }

    #[test]
    fn attaching_to_a_run_decodes() {
        let attach: WireCommand =
            serde_json::from_str(r#"{"kind":"attachRun","id":"run-20260101-000000-0001"}"#)
                .unwrap();
        assert_eq!(
            attach.into_command().unwrap(),
            Command::AttachRun {
                id: "run-20260101-000000-0001".into()
            }
        );
    }
}
