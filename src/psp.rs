mod auth;
mod client;
mod cob;
mod service;

pub(crate) use service::{IssuedCharge, PspService};

#[derive(Debug, thiserror::Error)]
pub(crate) enum PspError {
    #[error("missing or invalid PSP configuration: {0}")]
    Configuration(&'static str),

    #[error("PSP binding not found: {0}")]
    UnknownBinding(String),

    #[error("PSP HTTP operation failed")]
    Http(#[from] reqwest::Error),

    #[error("PSP authentication returned HTTP {0}")]
    AuthenticationStatus(u16),

    #[error("PSP returned an invalid token response")]
    InvalidTokenResponse,

    #[error("invalid PSP charge request: {0}")]
    InvalidChargeRequest(&'static str),

    #[error("could not build PSP charge request")]
    ChargeRequestBuild(#[source] reqwest::Error),

    #[error("PSP charge transport failed")]
    ChargeTransport(#[source] reqwest::Error),

    #[error("PSP charge operation returned HTTP {0}")]
    ChargeHttpStatus(u16),

    #[error("PSP returned an invalid charge response")]
    InvalidChargeResponse,
}
