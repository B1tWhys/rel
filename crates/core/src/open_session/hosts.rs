//! Approved Hosts: which web hosts the model may fetch pages from, asked about once and then
//! remembered for the Session or for the whole project.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::protocol::{HostAnswer, HostApprovalRequest, Reply, ReportSender, SessionReport};
use crate::session::SessionMetadata;
use crate::tools::{FetchRequest, HostApprover, HostVerdict};

/// Returns the file listing the Approved Hosts of every Session in the project whose main
/// checkout is `project`, kept in the person's data directory `data_dir` and never in the
/// repository, so that a repository cannot approve hosts for whoever clones it.
#[must_use]
pub fn approved_hosts_path(data_dir: &Path, project: &Path) -> PathBuf {
    let key = project.to_string_lossy().replace(['/', '\\'], "-");
    data_dir.join("approved-hosts").join(key)
}

/// Returns whether the file of a project's Approved Hosts at `path` lists `host`. A file that
/// cannot be read lists nothing, so its hosts are asked about again.
fn listed(path: &Path, host: &str) -> bool {
    let hosts = fs::read_to_string(path).unwrap_or_default();
    hosts.lines().any(|line| line == host)
}

/// Adds `host` to the file of a project's Approved Hosts at `path`, creating it if needed.
fn list(path: &Path, host: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{host}")
}

/// The [`HostApprover`] that lets a host through when it is already an Approved Host, and
/// otherwise asks the person through the interface showing the Session, remembering the answer.
pub struct ApprovedHosts {
    /// Where questions are sent for the interface to show. Missing in Headless Mode, where
    /// nobody answers, so only Approved Hosts are let through.
    reports: Option<ReportSender>,
    /// The log of the Session, beside which its own Approved Hosts are kept in its Session
    /// Metadata.
    session: Option<PathBuf>,
    /// The file of the project's Approved Hosts. Missing for a Session with no project.
    project: Option<PathBuf>,
}

impl ApprovedHosts {
    /// Creates the approver for the Session stored at `session`, asking through `reports`.
    /// `project` is the file of the project's Approved Hosts, missing for a Session with no
    /// project.
    #[must_use]
    pub fn asking(reports: ReportSender, session: PathBuf, project: Option<PathBuf>) -> Self {
        Self {
            reports: Some(reports),
            session: Some(session),
            project,
        }
    }

    /// Creates the approver for a run with nobody to ask, which lets through only the hosts in
    /// the project's file `project`.
    #[must_use]
    pub fn without_asking(project: PathBuf) -> Self {
        Self {
            reports: None,
            session: None,
            project: Some(project),
        }
    }
}

impl ApprovedHosts {
    /// Returns whether `host` is already an Approved Host, for this Session or the project.
    fn approved(&self, host: &str) -> bool {
        let for_session = (self.session.as_deref())
            .and_then(|log| SessionMetadata::read(log).ok())
            .is_some_and(|metadata| metadata.approved_hosts.iter().any(|h| h == host));
        for_session
            || self
                .project
                .as_deref()
                .is_some_and(|path| listed(path, host))
    }

    /// Remembers that the person made `host` an Approved Host as `answer` says. Failing to
    /// remember only means asking again, so it is not an error.
    fn remember(&self, host: &str, answer: HostAnswer) {
        let _ = match (answer, &self.session, &self.project) {
            (HostAnswer::AllowForProject, _, Some(project)) => list(project, host),
            (HostAnswer::AllowForSession, Some(log), _) => {
                let add = |metadata: &mut SessionMetadata| {
                    metadata.approved_hosts.push(host.to_owned());
                };
                SessionMetadata::update(log, add)
            }
            _ => Ok(()),
        };
    }
}

#[async_trait]
impl HostApprover for ApprovedHosts {
    async fn approve_host(&self, request: &FetchRequest) -> HostVerdict {
        if self.approved(&request.host) {
            return HostVerdict::Allow;
        }
        let Some(reports) = &self.reports else {
            return HostVerdict::Deny;
        };
        let (reply, answer) = Reply::new();
        reports.send(SessionReport::HostApproval(HostApprovalRequest {
            url: request.url.clone(),
            host: request.host.clone(),
            can_allow_for_project: self.project.is_some(),
            reply,
        }));
        let answer = answer.await.unwrap_or(HostAnswer::Deny);
        self.remember(&request.host, answer);
        match answer {
            HostAnswer::AllowForSession | HostAnswer::AllowForProject => HostVerdict::Allow,
            HostAnswer::Deny => HostVerdict::Deny,
            HostAnswer::Defer => HostVerdict::Defer,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// The questions put to the person, in order.
    type Asked = Arc<Mutex<Vec<HostApprovalRequest>>>;

    /// Returns a sender whose every host question the person answers at once with `answer`,
    /// and the questions they answered. With no `answer`, each question is dropped unanswered.
    fn person_answering(answer: Option<HostAnswer>) -> (ReportSender, Asked) {
        let asked: Asked = Arc::default();
        let seen = asked.clone();
        let reports = ReportSender::new(move |report| {
            if let (SessionReport::HostApproval(request), Some(answer)) = (report, answer) {
                request.reply.send(answer);
                seen.lock().unwrap().push(request);
            }
        });
        (reports, asked)
    }

    /// Returns a request to fetch the front page of `host`.
    fn fetch(host: &str) -> FetchRequest {
        FetchRequest {
            url: format!("https://{host}/?q=1"),
            host: host.into(),
        }
    }

    /// A project with two Sessions, in a temporary directory.
    struct Project {
        /// The temporary directory holding everything.
        dir: tempfile::TempDir,
    }

    impl Project {
        /// Creates the project.
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
            }
        }

        /// Returns the log of the Session called `name`.
        fn session(&self, name: &str) -> PathBuf {
            self.dir.path().join(format!("{name}.jsonl"))
        }

        /// Returns the file of the project's Approved Hosts.
        fn hosts(&self) -> PathBuf {
            self.dir.path().join("approved-hosts")
        }

        /// Returns the approver for the Session called `name`, whose person answers `answer`.
        fn approver(&self, name: &str, answer: Option<HostAnswer>) -> (ApprovedHosts, Asked) {
            let (reports, asked) = person_answering(answer);
            let approver = ApprovedHosts::asking(reports, self.session(name), Some(self.hosts()));
            (approver, asked)
        }
    }

    #[tokio::test]
    async fn the_person_is_shown_the_whole_url_and_both_choices() {
        let project = Project::new();
        let (approver, asked) = project.approver("a", Some(HostAnswer::Deny));

        approver.approve_host(&fetch("docs.rs")).await;

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].url, "https://docs.rs/?q=1");
        assert_eq!(asked[0].host, "docs.rs");
        assert!(asked[0].can_allow_for_project);
    }

    #[tokio::test]
    async fn a_host_allowed_for_the_session_is_not_asked_about_again_in_it() {
        let project = Project::new();
        let (approver, asked) = project.approver("a", Some(HostAnswer::AllowForSession));

        let first = approver.approve_host(&fetch("docs.rs")).await;
        let second = approver.approve_host(&fetch("docs.rs")).await;

        assert_eq!([first, second], [HostVerdict::Allow; 2]);
        assert_eq!(asked.lock().unwrap().len(), 1);
        let metadata = SessionMetadata::read(&project.session("a")).unwrap();
        assert_eq!(metadata.approved_hosts, ["docs.rs"]);
    }

    #[tokio::test]
    async fn a_host_allowed_for_the_session_is_asked_about_in_another() {
        let project = Project::new();
        let (first, _) = project.approver("a", Some(HostAnswer::AllowForSession));
        let (other, asked) = project.approver("b", Some(HostAnswer::Deny));

        first.approve_host(&fetch("docs.rs")).await;
        let verdict = other.approve_host(&fetch("docs.rs")).await;

        assert_eq!(verdict, HostVerdict::Deny);
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_host_allowed_for_the_project_is_allowed_in_every_session_of_it() {
        let project = Project::new();
        let (first, _) = project.approver("a", Some(HostAnswer::AllowForProject));
        let (other, asked) = project.approver("b", Some(HostAnswer::Deny));

        first.approve_host(&fetch("docs.rs")).await;
        let verdict = other.approve_host(&fetch("docs.rs")).await;

        assert_eq!(verdict, HostVerdict::Allow);
        assert!(asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn approving_a_host_never_approves_its_subdomains() {
        let project = Project::new();
        let (first, _) = project.approver("a", Some(HostAnswer::AllowForProject));
        let (other, asked) = project.approver("b", Some(HostAnswer::Deny));

        first.approve_host(&fetch("docs.rs")).await;
        let verdict = other.approve_host(&fetch("evil.docs.rs")).await;

        assert_eq!(verdict, HostVerdict::Deny);
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_denied_host_is_asked_about_again() {
        let project = Project::new();
        let (approver, asked) = project.approver("a", Some(HostAnswer::Deny));

        let first = approver.approve_host(&fetch("docs.rs")).await;
        let second = approver.approve_host(&fetch("docs.rs")).await;

        assert_eq!([first, second], [HostVerdict::Deny; 2]);
        assert_eq!(asked.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_put_off_question_is_put_off_and_an_unanswered_one_refuses() {
        let project = Project::new();
        let (deferring, _) = project.approver("a", Some(HostAnswer::Defer));
        let (silent, _) = project.approver("b", None);

        let put_off = deferring.approve_host(&fetch("docs.rs")).await;
        let unanswered = silent.approve_host(&fetch("docs.rs")).await;

        assert_eq!(put_off, HostVerdict::Defer);
        assert_eq!(unanswered, HostVerdict::Deny);
    }

    #[tokio::test]
    async fn with_nobody_to_ask_only_the_projects_hosts_are_allowed() {
        let project = Project::new();
        let (first, _) = project.approver("a", Some(HostAnswer::AllowForProject));
        first.approve_host(&fetch("docs.rs")).await;
        let headless = ApprovedHosts::without_asking(project.hosts());

        let approved = headless.approve_host(&fetch("docs.rs")).await;
        let other = headless.approve_host(&fetch("crates.io")).await;

        assert_eq!(approved, HostVerdict::Allow);
        assert_eq!(other, HostVerdict::Deny);
    }

    #[tokio::test]
    async fn a_session_with_no_project_can_allow_a_host_only_for_itself() {
        let project = Project::new();
        let (reports, asked) = person_answering(Some(HostAnswer::AllowForSession));
        let scratch = ApprovedHosts::asking(reports, project.session("a"), None);

        let verdict = scratch.approve_host(&fetch("docs.rs")).await;

        assert_eq!(verdict, HostVerdict::Allow);
        assert!(!asked.lock().unwrap()[0].can_allow_for_project);
    }

    #[test]
    fn each_project_keeps_its_hosts_in_the_data_directory() {
        let data = Path::new("/data/sstack");

        let one = approved_hosts_path(data, Path::new("/code/one"));
        let two = approved_hosts_path(data, Path::new("/code/two"));

        assert!(one.starts_with(data), "{one:?}");
        assert_ne!(one, two);
    }
}
