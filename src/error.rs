//! The one error type used by the library.
//!
//! Every message is a full sentence a player can read: these strings are
//! shown to the AI assistant (and the user) as-is, never as a `Debug` dump.

use std::path::Path;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(
        "Could not find a KovaaK's install (looked in: {}). \
         Set the KOVAAKS_PATH environment variable to the FPSAimTrainer folder.",
        tried.join(", ")
    )]
    InstallNotFound { tried: Vec<String> },

    #[error("The folder from {var} does not exist: {path}.")]
    EnvPathMissing { var: String, path: String },

    #[error("Nothing found for {0}.")]
    NotFound(String),

    #[error(
        "\"{query}\" matches more than one item, so please be more specific. Candidates: {}.",
        candidates.join(", ")
    )]
    Ambiguous {
        query: String,
        candidates: Vec<String>,
    },

    #[error("Could not read {path}: {message}.")]
    Parse { path: String, message: String },

    #[error("Invalid input: {0}.")]
    Validation(String),

    #[error("Writing is disabled. Set KOVAAKS_MCP_WRITE=1 to allow creating new files.")]
    WritesDisabled,

    #[error("Refusing to use an unsafe path: {0}.")]
    UnsafePath(String),

    #[error("{0} already exists, and existing files are never overwritten.")]
    AlreadyExists(String),

    #[error("File problem with {path}: {source}.")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

impl Error {
    /// Wraps an `std::io::Error` together with the path it happened on, so
    /// the message can say *which* file failed.
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        Error::Io {
            path: path.display().to_string(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_sentence() {
        let all = vec![
            Error::InstallNotFound {
                tried: vec!["C:\\a".into(), "C:\\b".into()],
            },
            Error::EnvPathMissing {
                var: "KOVAAKS_PATH".into(),
                path: "C:\\nope".into(),
            },
            Error::NotFound("scenario \"x\"".into()),
            Error::Ambiguous {
                query: "x".into(),
                candidates: vec!["x1".into(), "x2".into()],
            },
            Error::Parse {
                path: "a.sce".into(),
                message: "bad line".into(),
            },
            Error::Validation("name is empty".into()),
            Error::WritesDisabled,
            Error::UnsafePath("..\\evil".into()),
            Error::AlreadyExists("a.sce".into()),
            Error::io(
                Path::new("a.sce"),
                std::io::Error::new(std::io::ErrorKind::NotFound, "missing"),
            ),
        ];
        for err in all {
            let text = err.to_string();
            assert!(text.ends_with('.'), "not a sentence: {text}");
            assert!(!text.contains('{'), "debug artefact: {text}");
            assert!(!text.contains("Error {"), "debug artefact: {text}");
        }
    }

    #[test]
    fn install_not_found_mentions_env_var() {
        let text = Error::InstallNotFound { tried: vec![] }.to_string();
        assert!(text.contains("KOVAAKS_PATH"), "{text}");
    }
}
