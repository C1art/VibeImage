use std::fmt;

use codec::CodecError;

#[derive(Debug)]
pub enum DocumentError {
    NotAProject,
    /// Written by a newer version of the app.
    TooNew(u32),
    Damaged(String),
    Image(CodecError),
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAProject => f.write_str("this isn't a VibeImage project"),
            Self::TooNew(_) => {
                f.write_str("this project was made with a newer version of VibeImage")
            }
            Self::Damaged(reason) => write!(f, "the project is damaged ({reason})"),
            Self::Image(error) => write!(f, "an image in the project can't be used: {error}"),
        }
    }
}

impl std::error::Error for DocumentError {}

impl From<CodecError> for DocumentError {
    fn from(error: CodecError) -> Self {
        Self::Image(error)
    }
}
