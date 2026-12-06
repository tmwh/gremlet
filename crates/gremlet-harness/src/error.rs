/// What an adapter call can fail with. A harness that fails during a run does not return an
/// error: the run ends with an [`EndReason`](crate::EndReason).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    #[error("harness not installed: {0}")]
    NotInstalled(String),
    #[error("harness protocol: {0}")]
    Protocol(String),
    /// The harness answered that it will not resume the session it was started with. Its files
    /// are in place and it is running or was run; the refusal is the harness's own, so trying
    /// again changes nothing. A refusal that only shows once the process is up ends the run
    /// with `EndReason::HarnessError` and the code `RESUME_REFUSED` instead.
    #[error("the harness refused to resume the session: {0}")]
    ResumeRefused(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) trait IoContext<T> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn context(self, what: impl FnOnce() -> String) -> Result<T> {
        self.map_err(|source| Error::Io {
            context: what(),
            source,
        })
    }
}
