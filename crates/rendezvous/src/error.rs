#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("a {0}-byte frame is over the limit")]
    TooLarge(usize),
    #[error("cannot encode the message: {0}")]
    Encode(postcard::Error),
    #[error("cannot decode the message: {0}")]
    Decode(postcard::Error),
    #[error("the peer closed the connection")]
    Closed,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
