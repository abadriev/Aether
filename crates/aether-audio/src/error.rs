use aether_domain::CoreError;
use thiserror::Error;

pub type AudioResult<T> = Result<T, AudioError>;

#[derive(Debug, Clone, Error)]
pub enum AudioError {
    #[error("i/o error: {0}")]
    Io(String),
    #[error("unsupported format or codec: {0}")]
    Unsupported(String),
    #[error("decode error: {0}")]
    Decode(String),
    #[error("seek error: {0}")]
    Seek(String),
    #[error("output device error: {0}")]
    Output(String),
    #[error("dsp error: {0}")]
    Dsp(String),
    #[error("cancelled")]
    Cancelled,
}

impl From<AudioError> for CoreError {
    fn from(err: AudioError) -> Self {
        match err {
            AudioError::Io(m) => CoreError::Io(m),
            AudioError::Unsupported(m) => CoreError::Unsupported(m),
            AudioError::Cancelled => CoreError::Cancelled,
            other => CoreError::Audio(other.to_string()),
        }
    }
}
