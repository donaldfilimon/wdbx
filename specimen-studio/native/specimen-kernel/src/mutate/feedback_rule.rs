//! The specimen selects the feedback coin, independently of its numeric seed.
use crate::{Result, neural::Rng};
use serde_json::Value;

pub(crate) const CURRENT: &str = "coin-v2";

#[derive(Clone, Copy)]
pub(crate) enum FeedbackRule {
    Legacy,
    CoinV2,
}

impl FeedbackRule {
    pub(crate) fn read(specimen: &Value) -> Result<Self> {
        match specimen.get("feedbackRule") {
            None => Ok(Self::Legacy),
            Some(rule) if rule.as_str() == Some(CURRENT) => Ok(Self::CoinV2),
            Some(_) => Err(super::invalid("Unsupported specimen feedback rule.")),
        }
    }

    pub(super) fn succeeds(self, rng: &mut Rng) -> bool {
        // Keep exactly one ordinary state transition, even at maximum strength.
        let sample = rng.sample();
        match self {
            Self::Legacy => sample < 0.5,
            // From a 32-bit seed, the first xorshift word cannot set bit 63.
            // Bit 31 of the same word can be either value on the first draw.
            // Only feedback uses this projection. Persist the original RNG state.
            Self::CoinV2 => rng.0 & (1u64 << 31) == 0,
        }
    }
}
