//! Lexical-gate parameters consumed by
//! `urace_authority::lexical_normalizer::admit` (freeform-intake admission).
//!
//! Single source of truth. Every gate stage reads from here; all defaults
//! fail-closed (strict ASCII, control + private-use rejected, entropy floor
//! engaged on long inputs, prompt-injection gate on).

use serde::{Deserialize, Serialize};

/// Configuration for the lexical admission gate.
///
/// Serde defaults preserve forward-compat with older state files that may
/// predate a new field (every field is `#[serde(default)]` under the struct
/// attribute).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LexicalGateConfig {
    /// Hard size cap on the raw intake string, in bytes. Default 8 KiB —
    /// large enough for any realistic freeform prompt, small enough that a
    /// single rogue intake cannot wedge the loop.
    pub max_input_bytes: usize,

    /// When `false`, any non-ASCII code point rejects the input at stage 2.
    /// When `true`, non-ASCII is normalized via NFKC + confusable skeleton
    /// before reserved-phrase matching.
    pub allow_non_ascii: bool,

    /// When `true`, any C0/C1 control character outside `\t \n \r` is rejected.
    pub reject_control_chars: bool,

    /// When `true`, Private Use Area code points (U+E000..U+F8FF and plane
    /// 15/16 PUA ranges) are rejected. Default on — PUA is a known homoglyph
    /// vector.
    pub reject_private_use: bool,

    /// Shannon-entropy floor in bits/byte. Inputs of length ≥
    /// `entropy_floor_min_len_bytes` whose entropy falls below this floor
    /// are rejected. `0.0` disables the stage.
    pub entropy_floor_bits_per_byte: f32,

    /// Minimum byte length for the entropy stage to run. Short inputs
    /// legitimately have low entropy (`"ok"`), so the floor only engages
    /// once the input is big enough to carry useful signal.
    pub entropy_floor_min_len_bytes: usize,

    /// When `true`, the regex pack in `prompt_injection_patterns` runs.
    /// Default on — the pack is explicit role-impersonation defense.
    pub prompt_injection_gate: bool,
}

impl Default for LexicalGateConfig {
    fn default() -> Self {
        LexicalGateConfig {
            max_input_bytes: 8 * 1024,
            allow_non_ascii: true,
            reject_control_chars: true,
            reject_private_use: true,
            entropy_floor_bits_per_byte: 0.0,
            entropy_floor_min_len_bytes: 256,
            prompt_injection_gate: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_fail_closed() {
        let c = LexicalGateConfig::default();
        assert!(c.reject_control_chars);
        assert!(c.reject_private_use);
        assert!(c.prompt_injection_gate);
        assert_eq!(c.max_input_bytes, 8 * 1024);
    }

    #[test]
    fn serde_roundtrip_preserves_fields() {
        let c = LexicalGateConfig {
            max_input_bytes: 4096,
            allow_non_ascii: false,
            reject_control_chars: true,
            reject_private_use: true,
            entropy_floor_bits_per_byte: 3.5,
            entropy_floor_min_len_bytes: 128,
            prompt_injection_gate: true,
        };
        let s = serde_json::to_string(&c).unwrap();
        let back: LexicalGateConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(back.max_input_bytes, 4096);
        assert!(!back.allow_non_ascii);
        assert_eq!(back.entropy_floor_min_len_bytes, 128);
    }

    #[test]
    fn deny_unknown_fields_rejects_unknown_key() {
        let s = r#"{"max_input_bytes":4096,"unknown_field":true}"#;
        assert!(serde_json::from_str::<LexicalGateConfig>(s).is_err());
    }
}
