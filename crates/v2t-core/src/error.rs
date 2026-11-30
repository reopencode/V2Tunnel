#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unsupported link scheme: {0}")]
    UnsupportedScheme(String),
    #[error("invalid link: {0}")]
    InvalidLink(String),
    #[error("unsupported feature: {0}")]
    Unsupported(String),
    #[error("invalid settings: {0}")]
    InvalidSettings(String),
}

pub type Result<T> = std::result::Result<T, Error>;
