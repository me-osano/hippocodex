//! CLI error type and exit-code mapping (see crate docs).

#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Pdf(#[from] hippo_pdf::PdfError),
    #[error(transparent)]
    Store(#[from] hippo_store::StoreError),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error("{0}")]
    Message(String),
}

impl CliError {
    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            CliError::Pdf(_) => 3,
            CliError::Store(_) => 4,
            _ => 1,
        }
    }
}
