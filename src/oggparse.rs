//! Takes Opus packets out of the Ogg stream that FFmpeg writes.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read};

use crate::errors::{Error, Result};

pub(crate) struct OggStream<R> {
    pub(crate) stream: R,
    packets: VecDeque<Vec<u8>>,
    /// The start of a packet that goes on in the next page.
    partial: Vec<u8>,
}

impl<R: Read> OggStream<R> {
    pub(crate) fn new(stream: R) -> Self {
        OggStream { stream, packets: VecDeque::new(), partial: Vec::new() }
    }

    /// The next packet, or `None` at the end of the stream.
    pub(crate) fn next_packet(&mut self) -> Result<Option<Vec<u8>>> {
        loop {
            if let Some(packet) = self.packets.pop_front() {
                return Ok(Some(packet));
            }
            if !self.read_page()? {
                return Ok(None);
            }
        }
    }

    fn read_page(&mut self) -> Result<bool> {
        let mut magic = [0; 4];
        match self.stream.read_exact(&mut magic) {
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(false),
            result => result?,
        }
        if &magic != b"OggS" {
            return Err(Error::msg("invalid header magic"));
        }
        let bad = |_| Error::msg("bad data stream");
        let mut header = [0; 23];
        self.stream.read_exact(&mut header).map_err(bad)?;
        let mut segments = vec![0; usize::from(header[22])];
        self.stream.read_exact(&mut segments).map_err(bad)?;
        for length in segments {
            let start = self.partial.len();
            self.partial.resize(start + usize::from(length), 0);
            self.stream.read_exact(&mut self.partial[start..]).map_err(bad)?;
            if length < 255 {
                self.packets.push_back(std::mem::take(&mut self.partial));
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn page(segments: &[u8], data: &[u8]) -> Vec<u8> {
        let mut page = b"OggS".to_vec();
        page.extend([0; 22]);
        page.push(segments.len() as u8);
        page.extend(segments);
        page.extend(data);
        page
    }

    #[test]
    fn packets_across_pages() {
        let mut data = page(&[3, 255], &[&[1; 3][..], &[2; 255]].concat());
        data.extend(page(&[1, 2], &[2, 3, 3]));
        let mut stream = OggStream::new(&data[..]);
        assert_eq!(stream.next_packet().unwrap().unwrap(), [1; 3]);
        assert_eq!(stream.next_packet().unwrap().unwrap(), [2; 256]);
        assert_eq!(stream.next_packet().unwrap().unwrap(), [3; 2]);
        assert!(stream.next_packet().unwrap().is_none());
    }

    #[test]
    fn broken_streams() {
        let error = |data: &[u8]| OggStream::new(data).next_packet().unwrap_err().to_string();
        assert_eq!(error(b"nope"), "invalid header magic");
        assert_eq!(error(&page(&[9], &[1; 3])), "bad data stream");
    }
}
