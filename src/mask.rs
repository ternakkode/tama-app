use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use tama_agent_link::Outcome;

const MASK: &str = "[redacted]";
const DETAIL_MAX: usize = 500;

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        (?i:\bbearer\s+[A-Za-z0-9._~+/=-]+)
        | sk-ant-[A-Za-z0-9_-]+
        | \bsk-[A-Za-z0-9_-]{20,}
        | \bxai-[A-Za-z0-9_-]{8,}
        | \beyJ[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]{8,}){2}
        | \btb[a-z]_[A-Za-z0-9_-]{16,}",
    )
    .expect("the patterns are valid")
});

static ADDRESSES_AND_LONG_CODES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        [A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}
        | [A-Za-z0-9_~+/=-]{32,}",
    )
    .expect("the patterns are valid")
});

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

pub(crate) fn mask(text: &str) -> String {
    ADDRESSES_AND_LONG_CODES
        .replace_all(&TOKENS.replace_all(text, MASK), MASK)
        .chars()
        .take(DETAIL_MAX)
        .collect()
}

pub(crate) fn outcome(outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::ProviderError { error, detail } => Outcome::ProviderError {
            error,
            detail: mask(&detail),
        },
        Outcome::CouldNotStart { reason } => Outcome::CouldNotStart {
            reason: mask(&reason),
        },
        other => other,
    }
}
