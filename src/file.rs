//! Files to upload.

use std::path::{Path, PathBuf};

use bytes::Bytes;

use crate::Result;
use crate::internal::JsonMap;

#[derive(Clone, Debug)]
pub(crate) enum Source {
    Bytes(Bytes),
    Path(PathBuf),
}

/// A file to upload with a message.
///
/// ```no_run
/// use discord::File;
///
/// # fn main() -> discord::Result<()> {
/// let from_disk = File::new("cat.png")?;
/// let from_memory = File::from_bytes("hello", "hello.txt").spoiler(true);
/// # Ok(()) }
/// ```
///
/// A file made from a path is streamed from disk when it is sent, so large uploads do not have to
/// fit in memory.
#[derive(Clone, Debug)]
pub struct File {
    pub(crate) fp: Source,
    filename: String,
    /// Whether the file is marked as a spoiler.
    pub spoiler: bool,
    /// The alternative text shown to screen readers.
    pub description: Option<String>,
}

fn strip_spoiler(filename: &str) -> (String, bool) {
    let stripped = filename.trim_start_matches("SPOILER_");
    (stripped.to_owned(), stripped.len() != filename.len())
}

impl File {
    /// Opens a file on disk. Fails straight away if it does not exist, as in discord.py.
    pub fn new(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        std::fs::File::open(path)?;
        let name = path.file_name().map_or_else(|| "untitled".into(), |n| n.to_string_lossy());
        let (filename, spoiler) = strip_spoiler(&name);
        Ok(Self { fp: Source::Path(path.to_owned()), filename, spoiler, description: None })
    }

    /// Uses data that is already in memory.
    pub fn from_bytes(data: impl Into<Bytes>, filename: impl AsRef<str>) -> Self {
        let (filename, spoiler) = strip_spoiler(filename.as_ref());
        Self { fp: Source::Bytes(data.into()), filename, spoiler, description: None }
    }

    /// Marks the file as a spoiler.
    #[must_use]
    pub fn spoiler(mut self, spoiler: bool) -> Self {
        self.spoiler = spoiler;
        self
    }

    /// Sets the alternative text.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The name Discord will show, including the `SPOILER_` prefix if there is one.
    pub fn filename(&self) -> String {
        if self.spoiler { format!("SPOILER_{}", self.filename) } else { self.filename.clone() }
    }

    /// Renames the file. A `SPOILER_` prefix turns the spoiler on.
    pub fn set_filename(&mut self, filename: impl AsRef<str>) {
        (self.filename, self.spoiler) = strip_spoiler(filename.as_ref());
    }

    /// The `attachment://` address for referring to this file in an embed or component.
    pub fn uri(&self) -> String {
        format!("attachment://{}", self.filename())
    }

    pub(crate) fn to_payload(&self, index: usize) -> JsonMap {
        let mut payload = JsonMap::new();
        payload.put("id", index).put("filename", self.filename()).opt("description", &self.description);
        payload
    }

    /// Reads the whole file into memory.
    pub(crate) async fn read(&self) -> Result<Bytes> {
        match &self.fp {
            Source::Bytes(bytes) => Ok(bytes.clone()),
            Source::Path(path) => Ok(tokio::fs::read(path).await?.into()),
        }
    }

    /// A fresh multipart part, so that a request can be retried.
    pub(crate) async fn part(&self) -> Result<reqwest::multipart::Part> {
        let part = match &self.fp {
            Source::Bytes(bytes) => {
                reqwest::multipart::Part::stream_with_length(bytes.clone(), bytes.len() as u64)
            }
            Source::Path(path) => {
                let file = tokio::fs::File::open(path).await?;
                let length = file.metadata().await?.len();
                reqwest::multipart::Part::stream_with_length(file, length)
            }
        };
        Ok(part.file_name(self.filename()).mime_str("application/octet-stream")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoiler_prefix_and_flag_are_the_same_thing() {
        let mut file = File::from_bytes("x", "SPOILER_SPOILER_a.png");
        assert!(file.spoiler);
        assert_eq!(file.filename(), "SPOILER_a.png");
        assert_eq!(file.uri(), "attachment://SPOILER_a.png");
        file.set_filename("b.png");
        assert_eq!((file.filename().as_str(), file.spoiler), ("b.png", false));
    }

    #[test]
    fn payload_and_missing_file() {
        let file = File::from_bytes("x", "a.png").description("alt");
        let json = serde_json::to_value(file.to_payload(2)).unwrap();
        assert_eq!(json, serde_json::json!({"id": 2, "filename": "a.png", "description": "alt"}));
        assert!(File::new("does/not/exist.png").is_err());
    }

    #[test]
    fn spoiler_flag_wins_over_the_name() {
        let name = |file: File| (file.filename(), file.spoiler);
        let hidden = || File::from_bytes("x", "SPOILER_.gitignore");
        assert_eq!(name(hidden()), ("SPOILER_.gitignore".into(), true));
        assert_eq!(name(hidden().spoiler(false)), (".gitignore".into(), false));
        assert_eq!(
            name(File::from_bytes("x", ".gitignore").spoiler(true)),
            ("SPOILER_.gitignore".into(), true)
        );
    }
}
