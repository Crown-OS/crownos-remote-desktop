//! Length-prefixed postcard frames over any byte stream.

use std::io::{Read, Write};

use crate::error::WireError;
use crate::message::Message;

/// A rendezvous message is a few hundred bytes; anything near this is not one.
pub const MAX_FRAME_LEN: usize = 16 * 1024;
const LEN_PREFIX: usize = size_of::<u32>();

/// The frame for `message`: its length, then its postcard body.
///
/// # Errors
///
/// Fails when the message does not serialize or exceeds [`MAX_FRAME_LEN`].
pub fn encode(message: &Message) -> Result<Vec<u8>, WireError> {
    let body = postcard::to_stdvec(message).map_err(WireError::Encode)?;
    let len = u32::try_from(body.len())
        .ok()
        .filter(|_| body.len() <= MAX_FRAME_LEN)
        .ok_or(WireError::TooLarge(body.len()))?;
    let mut frame = Vec::with_capacity(LEN_PREFIX + body.len());
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// The message in one frame body (without its length prefix).
///
/// # Errors
///
/// Fails when the bytes are not a message.
pub fn decode(body: &[u8]) -> Result<Message, WireError> {
    postcard::from_bytes(body).map_err(WireError::Decode)
}

/// The body length a prefix announces, if it is one this side will read.
///
/// # Errors
///
/// Fails with [`WireError::TooLarge`] past [`MAX_FRAME_LEN`].
pub fn body_len(prefix: [u8; LEN_PREFIX]) -> Result<usize, WireError> {
    let len = usize::try_from(u32::from_le_bytes(prefix)).unwrap_or(usize::MAX);
    (len <= MAX_FRAME_LEN)
        .then_some(len)
        .ok_or(WireError::TooLarge(len))
}

/// # Errors
///
/// Fails on an unencodable message or a write error.
pub fn write_message(writer: &mut impl Write, message: &Message) -> Result<(), WireError> {
    writer.write_all(&encode(message)?)?;
    Ok(writer.flush()?)
}

/// # Errors
///
/// Fails with [`WireError::Closed`] at a clean end of stream, and on oversized or malformed
/// frames.
pub fn read_message(reader: &mut impl Read) -> Result<Message, WireError> {
    let mut prefix = [0u8; LEN_PREFIX];
    match reader.read_exact(&mut prefix) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(WireError::Closed);
        }
        Err(error) => return Err(error.into()),
    }
    let mut body = vec![0u8; body_len(prefix)?];
    reader.read_exact(&mut body)?;
    decode(&body)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::message::*;

    fn hello(name: &str) -> Message {
        Message::Hello(Hello {
            version: PROTOCOL_VERSION,
            display_name: name.to_owned(),
            device_key: Some(DeviceKey([7; 32])),
            media_port: 4000,
            capabilities: Capabilities {
                decode: vec![Codec::Hevc, Codec::H264],
                encode: vec![Codec::Av1],
                modes: vec![Mode::OwnWorkspace, Mode::Seamless],
            },
        })
    }

    fn every_message() -> Vec<Message> {
        let viewport = Viewport {
            width: 2560,
            height: 1440,
            refresh_mhz: 120_000,
            scale_120: 180,
        };
        vec![
            hello("Ada's laptop"),
            Message::Request(Request {
                mode: Mode::Seamless,
                viewport,
                edge: Some(Edge::Left),
                app: None,
            }),
            Message::Request(Request {
                mode: Mode::Window,
                viewport,
                edge: None,
                app: AppId::new("org.gnome.Nautilus.desktop"),
            }),
            Message::Title("Downloads – Files".to_owned()),
            Message::Decision(Decision::Accepted {
                session: SessionId([1; 16]),
                mode: Mode::OwnWorkspace,
                media_port: 4001,
            }),
            Message::Decision(Decision::Declined(DeclineReason::Locked)),
            Message::Ready,
            Message::Resize(viewport),
            Message::Leave,
        ]
    }

    #[test]
    fn every_message_survives_the_wire() {
        let mut stream = Vec::new();
        for message in every_message() {
            write_message(&mut stream, &message).expect("every message encodes");
        }
        let mut cursor = Cursor::new(stream);
        for expected in every_message() {
            let decoded = read_message(&mut cursor).expect("every message decodes");
            assert_eq!(decoded, expected);
        }
        assert!(matches!(read_message(&mut cursor), Err(WireError::Closed)));
    }

    #[test]
    fn an_oversized_frame_is_refused_before_it_is_read() {
        let huge = hello(&"x".repeat(MAX_FRAME_LEN + 1));
        assert!(matches!(encode(&huge), Err(WireError::TooLarge(_))));
        let prefix = u32::try_from(MAX_FRAME_LEN + 1)
            .unwrap_or(u32::MAX)
            .to_le_bytes();
        assert!(matches!(body_len(prefix), Err(WireError::TooLarge(_))));
    }

    #[test]
    fn a_truncated_frame_is_an_io_error() {
        let frame = encode(&Message::Leave).expect("Leave encodes");
        let cut = frame
            .get(..frame.len().saturating_sub(1))
            .unwrap_or_default();
        assert!(matches!(
            read_message(&mut Cursor::new(cut.to_vec())),
            Err(WireError::Io(_))
        ));
    }

    #[test]
    fn a_hello_is_judged_by_version_and_name() {
        let Message::Hello(mut hello) = hello("desk") else {
            unreachable!()
        };
        assert!(hello.is_acceptable());
        hello.display_name = "a\u{7}b".to_owned();
        assert!(!hello.is_acceptable());
        hello.display_name = "desk".to_owned();
        hello.version = ProtocolVersion(1);
        assert!(!hello.is_acceptable());
    }

    #[test]
    fn app_ids_are_desktop_entry_ids_not_commands() {
        assert_eq!(
            AppId::new("org.gnome.Nautilus.desktop").map(|id| id.as_str().to_owned()),
            Some("org.gnome.Nautilus".to_owned())
        );
        for command in ["", "rm -rf ~", "../evil", "a..b", "sh;id", "/usr/bin/foot"] {
            assert_eq!(AppId::new(command), None, "{command}");
        }
    }

    #[test]
    fn titles_are_bounded_and_printable() {
        assert_eq!(shown_title("a\u{1b}[2Jb"), "a[2Jb");
        let long = "é".repeat(MAX_TITLE_LEN);
        let shown = shown_title(&long);
        assert!(shown.len() <= MAX_TITLE_LEN);
        assert!(shown.chars().all(|c| c == 'é'));
    }
}
