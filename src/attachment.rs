//! Files in messages.

use std::fmt;
use std::path::Path;

use base64::Engine;
use bytes::Bytes;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::Result;
use crate::asset::Http;
use crate::file::File;
use crate::flags::AttachmentFlags;
use crate::internal;

fn waveform<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Bytes>, D::Error> {
    let text = Option::<String>::deserialize(d)?;
    Ok(text.and_then(|text| base64::prelude::BASE64_STANDARD.decode(text).ok()).map(Bytes::from))
}

/// A file in a [`Message`](crate::Message).
///
/// Printing it gives its URL. Two attachments are equal if they have the same ID.
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct Attachment {
    /// The attachment's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The size in bytes.
    #[serde(default)]
    pub size: u64,
    /// The height in pixels, for images and videos.
    #[serde(default)]
    pub height: Option<u32>,
    /// The width in pixels, for images and videos.
    #[serde(default)]
    pub width: Option<u32>,
    /// The name of the file.
    #[serde(default)]
    pub filename: String,
    /// The URL of the file. It stops working a while after the message is deleted.
    #[serde(default)]
    pub url: String,
    /// A cached copy of an image or video, which can live a little longer after the message is
    /// deleted. It may have a lower quality, and it does not work for other kinds of files.
    #[serde(default)]
    pub proxy_url: String,
    /// The [media type](https://en.wikipedia.org/wiki/Media_type) of the file.
    #[serde(default)]
    pub content_type: Option<String>,
    /// The alternative text.
    #[serde(default)]
    pub description: Option<String>,
    /// Whether the attachment belongs to an ephemeral message, and so disappears after a while.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub ephemeral: bool,
    /// How many seconds a voice message lasts.
    #[serde(default, rename = "duration_secs")]
    pub duration: Option<f64>,
    /// The waveform of a voice message: one byte for each sample.
    #[serde(default, deserialize_with = "waveform")]
    pub waveform: Option<Bytes>,
    /// The original name of the file, if it has characters that `filename` cannot have.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(skip)]
    pub(crate) http: Http,
}
handle!(@id Attachment);

impl Attachment {
    /// The flags on the attachment.
    pub fn flags(&self) -> AttachmentFlags {
        AttachmentFlags::from_value(self.flags)
    }

    /// Whether the attachment is hidden until it is clicked.
    pub fn is_spoiler(&self) -> bool {
        self.filename.starts_with("SPOILER_") || self.flags().spoiler
    }

    /// Whether the attachment is a voice message.
    pub fn is_voice_message(&self) -> bool {
        self.duration.is_some() && self.waveform.is_some()
    }

    fn address(&self, use_cached: Option<bool>) -> &str {
        if use_cached == Some(true) { &self.proxy_url } else { &self.url }
    }

    /// Saves the file to disk and returns the number of bytes.
    ///
    /// ```no_run
    /// # async fn f(attachment: discord::Attachment) -> discord::Result<()> {
    /// attachment.save("picture.png").use_cached(true).await?;
    /// # Ok(()) }
    /// ```
    pub fn save(&self, path: impl AsRef<Path>) -> SaveAttachment {
        SaveAttachment::new(self.clone(), path.as_ref().to_owned())
    }

    /// Downloads the file.
    pub fn read(&self) -> ReadAttachment {
        ReadAttachment::new(self.clone())
    }

    /// Downloads the file so that it can be sent again.
    pub fn to_file(&self) -> AttachmentToFile {
        AttachmentToFile::new(self.clone())
    }

    /// The JSON form of the attachment.
    pub fn to_dict(&self) -> Value {
        let mut result = json!({
            "filename": self.filename,
            "id": self.id.to_string(),
            "proxy_url": self.proxy_url,
            "size": self.size,
            "url": self.url,
            "spoiler": self.is_spoiler(),
        });
        if let Some(height) = self.height.filter(|height| *height != 0) {
            result["height"] = height.into();
        }
        if let Some(width) = self.width.filter(|width| *width != 0) {
            result["width"] = width.into();
        }
        if let Some(content_type) = &self.content_type {
            result["content_type"] = content_type.as_str().into();
        }
        if let Some(description) = &self.description {
            result["description"] = description.as_str().into();
        }
        result
    }
}

impl fmt::Display for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}
impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Attachment id={} filename={:?} url={:?}>", self.id, self.filename, self.url)
    }
}

builder! {
    /// The request made by [`Attachment::save`].
    pub struct SaveAttachment => usize {
        [attachment: Attachment, path: std::path::PathBuf],
        /// Downloads from `proxy_url`, which can still work shortly after the message was deleted.
        use_cached: [set] bool,
    }
}
impl SaveAttachment {
    async fn run(self) -> Result<usize> {
        let data = self.attachment.read().use_cached(self.use_cached.unwrap_or(false)).await?;
        crate::asset::save(&data, self.path).await
    }
}

builder! {
    /// The request made by [`Attachment::read`].
    pub struct ReadAttachment => Bytes {
        [attachment: Attachment],
        /// Downloads from `proxy_url`, which can still work shortly after the message was deleted.
        use_cached: [set] bool,
    }
}
impl ReadAttachment {
    async fn run(self) -> Result<Bytes> {
        let url = self.attachment.address(self.use_cached);
        self.attachment.http.get()?.get_from_cdn(url).await
    }
}

builder! {
    /// The request made by [`Attachment::to_file`].
    pub struct AttachmentToFile => File {
        [attachment: Attachment],
        /// Names the file. By default it keeps its name.
        filename: [into] String,
        /// Sets the alternative text. By default it is kept; `None` removes it.
        description: [nullable] String,
        /// Downloads from `proxy_url`, which can still work shortly after the message was deleted.
        use_cached: [set] bool,
        /// Marks the file as a spoiler.
        spoiler: [set] bool,
    }
}
impl AttachmentToFile {
    async fn run(self) -> Result<File> {
        let Self { attachment, filename, description, use_cached, spoiler } = self;
        let data = attachment.read().use_cached(use_cached.unwrap_or(false)).await?;
        let filename = filename.unwrap_or_else(|| attachment.filename.clone());
        let mut file = File::from_bytes(data, filename).spoiler(spoiler.unwrap_or(false));
        file.description = description.unwrap_or(attachment.description);
        Ok(file)
    }
}

/// What `attachments` of a message edit accepts: something that is already there, or a new file.
#[derive(Clone, Debug)]
pub enum AttachmentOrFile {
    /// An attachment to keep.
    Attachment(Attachment),
    /// A file to upload.
    File(File),
}
impl From<Attachment> for AttachmentOrFile {
    fn from(attachment: Attachment) -> Self {
        Self::Attachment(attachment)
    }
}
impl From<&Attachment> for AttachmentOrFile {
    fn from(attachment: &Attachment) -> Self {
        Self::Attachment(attachment.clone())
    }
}
impl From<File> for AttachmentOrFile {
    fn from(file: File) -> Self {
        Self::File(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_parse_every_field() {
        let attachment: Attachment = serde_json::from_str(
            r#"{"id": "5", "size": 10, "height": 2, "width": 0, "filename": "SPOILER_a.ogg", "url": "https://u",
            "proxy_url": "https://p", "content_type": "audio/ogg", "description": "", "duration_secs": 1.5,
            "waveform": "AAEC", "title": "ä", "flags": 4, "new_field": {}}"#,
        )
        .unwrap();
        assert_eq!(attachment.waveform.as_deref(), Some(&[0, 1, 2][..]));
        assert!(attachment.is_voice_message() && attachment.is_spoiler() && attachment.flags().remix);
        assert_eq!(attachment.to_string(), "https://u");
        assert_eq!(attachment.address(Some(true)), "https://p");
        assert_eq!(
            attachment.to_dict(),
            json!({"id": "5", "size": 10, "height": 2, "filename": "SPOILER_a.ogg", "url": "https://u",
                "proxy_url": "https://p", "content_type": "audio/ogg", "description": "", "spoiler": true})
        );
    }
}
