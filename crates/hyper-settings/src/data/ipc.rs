// hyper-shell, no QML counterpart: HyperWM's settings reports over its request socket (the API contracts' section
// C.1): `j/configsources` (a `SourcesReport`), `j/configfiles` (a `FilesReport`) and `j/configerrors` (the lines
// `file:line: message`), read synchronously with a short timeout, so that the store has HyperWM's rows when a page
// is built. The settings app never evaluates `hyperwm.lua` itself: it is code with side effects.
//
// Owner: settings-core.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use hypertk::luaconf::report::{FilesReport, SourcesReport};

/// What HyperWM reports about its settings files after a generation.
#[derive(Clone, Debug, PartialEq)]
pub struct HyperwmReports {
    /// Where every option and list entry comes from (`j/configsources`).
    pub sources: SourcesReport,
    /// The planned files, their status, safe mode and autoreload (`j/configfiles`).
    pub files: FilesReport,
    /// `j/configerrors`: one line per error, `file:line: message`.
    pub errors: Vec<String>,
}

/// A client of HyperWM's request socket.
#[derive(Clone, Debug)]
pub struct ReportClient {
    socket: PathBuf,
    timeout: Duration,
}

impl ReportClient {
    /// A client of the request socket at `socket` waiting at most `timeout` per request.
    pub fn new(socket: PathBuf, timeout: Duration) -> ReportClient {
        ReportClient { socket, timeout }
    }

    /// One request: connect, send, read the reply to the end.
    pub fn request(&self, command: &str) -> std::io::Result<String> {
        let mut stream = UnixStream::connect(&self.socket)?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;
        stream.write_all(command.as_bytes())?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply)?;
        Ok(String::from_utf8_lossy(&reply).into_owned())
    }

    /// The three reports; `Err` with a sentence when HyperWM does not answer or answers something else (an older
    /// HyperWM without them).
    pub fn fetch(&self) -> Result<HyperwmReports, String> {
        let sources = self
            .request("j/configsources")
            .map_err(|error| format!("j/configsources: {error}"))?;
        let sources: SourcesReport = serde_json::from_str(&sources)
            .map_err(|error| format!("j/configsources: not a sources report: {error}"))?;
        let files = self
            .request("j/configfiles")
            .map_err(|error| format!("j/configfiles: {error}"))?;
        let files: FilesReport = serde_json::from_str(&files)
            .map_err(|error| format!("j/configfiles: not a files report: {error}"))?;
        let errors = self
            .request("j/configerrors")
            .map(|reply| error_lines(&reply))
            .unwrap_or_default();
        Ok(HyperwmReports {
            sources,
            files,
            errors,
        })
    }
}

/// The lines of a `j/configerrors` reply (a JSON array of strings; plain text one line per error).
pub fn error_lines(reply: &str) -> Vec<String> {
    match serde_json::from_str::<Vec<String>>(reply) {
        Ok(lines) => lines,
        Err(_) => reply
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_replies_split_into_lines() {
        assert_eq!(
            error_lines("[\"a.lua:1: x\", \"b.lua:2: y\"]"),
            vec!["a.lua:1: x".to_owned(), "b.lua:2: y".to_owned()]
        );
        assert_eq!(
            error_lines("a\n\n b \n"),
            vec!["a".to_owned(), "b".to_owned()]
        );
        assert!(error_lines("[\n]\n").is_empty());
    }
}
