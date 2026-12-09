//! Open Sessions: setting a Session up to run Turns, and what an interface keeps for each one it
//! has open, so that every interface follows the same rules for what the person's input does.

mod controller;
mod hosts;
mod reporting;
mod setup;
mod state;

pub use controller::{NoOtherSessions, OpenSessions, SessionController, skill_prompt};
pub use hosts::{ApprovedHosts, approved_hosts_path};
pub use reporting::{ReportingApprover, ReportingAsker};
pub use setup::{
    AskedConnection, LATEST, Place, Run, SetupError, Start, installed_skills, listed_sessions,
    load_settings, main_checkout, personal_skills, prepare, resuming, scratch_sessions_directory,
    session_store, sessions_directory, starting_scratch_session, starting_session,
};
pub use state::{Exit, Outcome, Refusal, SessionEvent, SessionState};
