pub mod live;
pub mod planner;
pub mod progress;
pub mod results;
pub mod runner;
pub mod tags;
pub use planner::{ExecutionPlan, PlanKind, Scope, plan};

/// Lead a run and exit, when this process was started to do that. On Windows
/// a run is led by the front-end's own program (ADR 0004 D2), so a front-end
/// calls this before anything else. Elsewhere it does nothing.
pub fn run_helper() {
    crate::sys::run_helper();
}
