//! The same frames on tokio streams.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::WireError;
use crate::message::Message;
use crate::wire::{body_len, decode, encode};

/// # Errors
///
/// Fails on an unencodable message or a write error.
pub async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &Message,
) -> Result<(), WireError> {
    writer.write_all(&encode(message)?).await?;
    Ok(writer.flush().await?)
}

/// # Errors
///
/// Fails with [`WireError::Closed`] at a clean end of stream, and on oversized or malformed
/// frames.
pub async fn receive(reader: &mut (impl AsyncRead + Unpin)) -> Result<Message, WireError> {
    let mut prefix = [0u8; size_of::<u32>()];
    match reader.read_exact(&mut prefix).await {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(WireError::Closed);
        }
        Err(error) => return Err(error.into()),
    }
    let mut body = vec![0u8; body_len(prefix)?];
    reader.read_exact(&mut body).await?;
    decode(&body)
}
