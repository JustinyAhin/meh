use crate::gateway::{
    GatewayError,
    base::work::{Failed, Then},
};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Trouble {
    #[error("{0} isn't signed in. Sign in under Settings > Extensions")]
    SignedOut(&'static str),
    #[error("couldn't reach {0}")]
    Unreachable(&'static str),
    #[error("{0} is rate limiting meh, so this may be out of date")]
    Limited(&'static str),
    #[error("{0} is rate limiting meh, so this may be out of date")]
    LimitedUntil(&'static str, u64),
    #[error(
        "GitHub only answers so many questions an hour without a sign-in, so this waits until it \
         answers again. Signing in to GitHub raises that"
    )]
    LimitedAnonymously(Option<u64>),
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, Trouble>;

impl From<Trouble> for GatewayError {
    fn from(trouble: Trouble) -> Self {
        Self::Worker(trouble.to_string().into())
    }
}

impl From<Trouble> for Failed {
    fn from(trouble: Trouble) -> Self {
        let until_ms = match trouble {
            Trouble::LimitedUntil(_, until_ms) => Some(until_ms),
            Trouble::LimitedAnonymously(until_ms) => until_ms,
            _ => None,
        };
        let failed = Self::from(GatewayError::from(trouble));
        Self {
            then: until_ms.map_or(failed.then, Then::NotBefore),
            ..failed
        }
    }
}
