//! CSAPS Section 4.9 Selective WDBX Write Gate (R6).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WriteGateConfig {
    pub alpha_novelty: f32,
    pub alpha_importance: f32,
    pub alpha_risk: f32,
    pub alpha_prediction_error: f32,
    pub alpha_failure: f32,
    pub alpha_redundancy: f32,
    pub threshold: f32,
}

impl Default for WriteGateConfig {
    fn default() -> Self {
        Self {
            alpha_novelty: 1.4,
            alpha_importance: 1.8,
            alpha_risk: 1.5,
            alpha_prediction_error: 1.2,
            alpha_failure: 2.0,
            alpha_redundancy: 1.6,
            threshold: 0.55,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WriteGateSignals {
    pub novelty: f32,
    pub expected_importance: f32,
    pub risk: f32,
    pub prediction_error: f32,
    pub failure_significance: f32,
    pub redundancy: f32,
    pub mandatory_retention: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteGateDecision {
    pub accepted: bool,
    pub p_write: f32,
    pub mandatory: bool,
    pub reason: String,
}

pub fn evaluate_write_gate(cfg: &WriteGateConfig, sig: &WriteGateSignals) -> WriteGateDecision {
    let z = cfg.alpha_novelty * sig.novelty.clamp(0.0, 1.0)
        + cfg.alpha_importance * sig.expected_importance.clamp(0.0, 1.0)
        + cfg.alpha_risk * sig.risk.clamp(0.0, 1.0)
        + cfg.alpha_prediction_error * sig.prediction_error.clamp(0.0, 1.0)
        + cfg.alpha_failure * sig.failure_significance.clamp(0.0, 1.0)
        - cfg.alpha_redundancy * sig.redundancy.clamp(0.0, 1.0);
    let p_write = 1.0 / (1.0 + (-z).exp());
    if sig.mandatory_retention {
        return WriteGateDecision {
            accepted: true,
            p_write,
            mandatory: true,
            reason: "mandatory safety/audit/failure/explicit retention policy".into(),
        };
    }
    let accepted = p_write > cfg.threshold;
    let reason = if accepted {
        format!("p_write={p_write:.3} > threshold={:.3}", cfg.threshold)
    } else {
        format!(
            "suppressed: p_write={p_write:.3} <= threshold={:.3}",
            cfg.threshold
        )
    };
    WriteGateDecision {
        accepted,
        p_write,
        mandatory: false,
        reason,
    }
}
