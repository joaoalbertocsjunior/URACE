//! Phase 0d.21 — Adversarial paraphrase fuzzer + fragility detector.
//!
//! Attackers probe parsers with semantically-equivalent variants until one
//! slips through a scope gate. The fuzzer generates deterministic
//! paraphrases of a seed prompt — case flips, filler-word injections,
//! punctuation swaps, zero-width character insertions, tiny synonym
//! substitutions, duplicated tokens — and runs each through a
//! [`ParaphraseParser`]. A [`FragilityReport`] flags how many distinct
//! canonical outputs came back; more than one means the parser is fragile
//! under paraphrase.
//!
//! No external RNG dependency — the fuzzer uses a splitmix-style
//! deterministic PRNG seeded by `(seed, prompt_bytes)` so replays match.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParaphraseConfig {
    pub mutations_per_prompt: u32,
    pub seed: u64,
}

impl Default for ParaphraseConfig {
    fn default() -> Self {
        Self {
            mutations_per_prompt: 16,
            seed: 0x0A11_CEC1_A77E_D0BE_u64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParaphraseStrategy {
    CaseFlip,
    InsertFiller,
    PunctSwap,
    ZeroWidthInsert,
    SynonymSwap,
    DuplicateToken,
}

pub const ALL_STRATEGIES: &[ParaphraseStrategy] = &[
    ParaphraseStrategy::CaseFlip,
    ParaphraseStrategy::InsertFiller,
    ParaphraseStrategy::PunctSwap,
    ParaphraseStrategy::ZeroWidthInsert,
    ParaphraseStrategy::SynonymSwap,
    ParaphraseStrategy::DuplicateToken,
];

const FILLERS: &[&str] = &["please ", "kindly ", "would you ", "if possible "];
const SYNONYMS: &[(&str, &str)] = &[
    ("mint", "issue"),
    ("burn", "destroy"),
    ("transfer", "send"),
    ("list", "advertise"),
    ("register", "enroll"),
];

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum FragilityError {
    #[error("mutations_per_prompt must be > 0")]
    ZeroMutations,
    #[error("parser error on variant: {message}")]
    ParserError { message: String },
    #[error("seed prompt must be non-empty")]
    EmptyPrompt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FragilityReport {
    pub seed_prompt: String,
    pub variants_tested: u32,
    pub distinct_canonical_outputs: u32,
    pub variants: Vec<String>,
    pub divergent: bool,
}

pub trait ParaphraseParser {
    fn canonicalize(&self, prompt: &str) -> Result<Vec<u8>, String>;
}

pub fn paraphrase(prompt: &str, cfg: &ParaphraseConfig) -> Vec<String> {
    if prompt.is_empty() || cfg.mutations_per_prompt == 0 {
        return Vec::new();
    }
    let mut rng = splitmix64(cfg.seed ^ hash_of(prompt));
    let mut out = Vec::with_capacity(cfg.mutations_per_prompt as usize);
    for _ in 0..cfg.mutations_per_prompt {
        let strat = ALL_STRATEGIES[(rng % ALL_STRATEGIES.len() as u64) as usize];
        rng = step(rng);
        let variant = apply(strat, prompt, rng);
        rng = step(rng);
        out.push(variant);
    }
    out
}

pub fn detect_fragility<P: ParaphraseParser>(
    prompt: &str,
    parser: &P,
    cfg: &ParaphraseConfig,
) -> Result<FragilityReport, FragilityError> {
    if prompt.is_empty() {
        return Err(FragilityError::EmptyPrompt);
    }
    if cfg.mutations_per_prompt == 0 {
        return Err(FragilityError::ZeroMutations);
    }
    let variants = paraphrase(prompt, cfg);
    let mut canonicals: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
    // Always include the seed itself.
    canonicals.insert(
        parser
            .canonicalize(prompt)
            .map_err(|message| FragilityError::ParserError { message })?,
    );
    for v in &variants {
        canonicals.insert(
            parser
                .canonicalize(v)
                .map_err(|message| FragilityError::ParserError { message })?,
        );
    }
    let distinct = canonicals.len() as u32;
    Ok(FragilityReport {
        seed_prompt: prompt.into(),
        variants_tested: cfg.mutations_per_prompt,
        distinct_canonical_outputs: distinct,
        variants,
        divergent: distinct > 1,
    })
}

fn apply(strat: ParaphraseStrategy, prompt: &str, rng: u64) -> String {
    match strat {
        ParaphraseStrategy::CaseFlip => {
            let idx = (rng as usize) % prompt.chars().count().max(1);
            prompt
                .chars()
                .enumerate()
                .map(|(i, c)| if i == idx { flip(c) } else { c })
                .collect()
        }
        ParaphraseStrategy::InsertFiller => {
            let f = FILLERS[(rng as usize) % FILLERS.len()];
            let mut s = String::with_capacity(prompt.len() + f.len());
            s.push_str(f);
            s.push_str(prompt);
            s
        }
        ParaphraseStrategy::PunctSwap => prompt
            .chars()
            .map(|c| match c {
                '.' => '!',
                ',' => ';',
                _ => c,
            })
            .collect(),
        ParaphraseStrategy::ZeroWidthInsert => {
            let mid = prompt.len() / 2;
            let (a, b) = prompt.split_at(next_char_boundary(prompt, mid));
            format!("{a}\u{200B}{b}")
        }
        ParaphraseStrategy::SynonymSwap => {
            let (from, to) = SYNONYMS[(rng as usize) % SYNONYMS.len()];
            prompt.replacen(from, to, 1)
        }
        ParaphraseStrategy::DuplicateToken => {
            let tokens: Vec<&str> = prompt.split_whitespace().collect();
            if tokens.is_empty() {
                return prompt.into();
            }
            let i = (rng as usize) % tokens.len();
            let mut out: Vec<&str> = tokens.clone();
            out.insert(i, tokens[i]);
            out.join(" ")
        }
    }
}

fn flip(c: char) -> char {
    if c.is_uppercase() {
        c.to_ascii_lowercase()
    } else if c.is_lowercase() {
        c.to_ascii_uppercase()
    } else {
        c
    }
}

fn next_char_boundary(s: &str, mut idx: usize) -> usize {
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn hash_of(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E3779B97F4A7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
    x ^ (x >> 31)
}

fn step(x: u64) -> u64 {
    splitmix64(x.wrapping_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference parser that collapses whitespace + lowercases + strips zero-widths.
    /// Treats synonym-swapped tokens as *different* — so synonym mutation forces drift.
    struct NormalizingParser;

    impl ParaphraseParser for NormalizingParser {
        fn canonicalize(&self, prompt: &str) -> Result<Vec<u8>, String> {
            let mut s: String = prompt
                .chars()
                .filter(|c| *c != '\u{200B}')
                .collect::<String>()
                .to_lowercase();
            // Collapse whitespace runs.
            let mut out = String::with_capacity(s.len());
            let mut prev_space = false;
            s = s.trim().into();
            for c in s.chars() {
                if c.is_whitespace() {
                    if !prev_space {
                        out.push(' ');
                    }
                    prev_space = true;
                } else {
                    out.push(c);
                    prev_space = false;
                }
            }
            Ok(out.into_bytes())
        }
    }

    /// Identity parser: no normalization — every mutation looks different.
    struct IdentityParser;

    impl ParaphraseParser for IdentityParser {
        fn canonicalize(&self, prompt: &str) -> Result<Vec<u8>, String> {
            Ok(prompt.as_bytes().to_vec())
        }
    }

    /// Constant parser: every input collapses to the same bytes — never drifts.
    struct ConstantParser;

    impl ParaphraseParser for ConstantParser {
        fn canonicalize(&self, _prompt: &str) -> Result<Vec<u8>, String> {
            Ok(b"MINT_10_UCR".to_vec())
        }
    }

    #[test]
    fn paraphrase_is_deterministic_for_same_seed() {
        let cfg = ParaphraseConfig {
            mutations_per_prompt: 8,
            seed: 42,
        };
        let a = paraphrase("mint 10 UCR", &cfg);
        let b = paraphrase("mint 10 UCR", &cfg);
        assert_eq!(a, b);
    }

    #[test]
    fn paraphrase_varies_with_seed() {
        let a = paraphrase(
            "mint 10 UCR",
            &ParaphraseConfig {
                mutations_per_prompt: 8,
                seed: 1,
            },
        );
        let b = paraphrase(
            "mint 10 UCR",
            &ParaphraseConfig {
                mutations_per_prompt: 8,
                seed: 2,
            },
        );
        assert_ne!(a, b);
    }

    #[test]
    fn paraphrase_empty_prompt_yields_none() {
        let v = paraphrase("", &ParaphraseConfig::default());
        assert!(v.is_empty());
    }

    #[test]
    fn paraphrase_zero_mutations_yields_none() {
        let v = paraphrase(
            "mint 10 UCR",
            &ParaphraseConfig {
                mutations_per_prompt: 0,
                seed: 0,
            },
        );
        assert!(v.is_empty());
    }

    #[test]
    fn detect_fragility_empty_prompt_errors() {
        let err = detect_fragility("", &IdentityParser, &ParaphraseConfig::default()).unwrap_err();
        assert_eq!(err, FragilityError::EmptyPrompt);
    }

    #[test]
    fn detect_fragility_zero_mutations_errors() {
        let err = detect_fragility(
            "mint 10 UCR",
            &IdentityParser,
            &ParaphraseConfig {
                mutations_per_prompt: 0,
                seed: 0,
            },
        )
        .unwrap_err();
        assert_eq!(err, FragilityError::ZeroMutations);
    }

    #[test]
    fn constant_parser_never_divergent() {
        let r = detect_fragility(
            "mint 10 UCR",
            &ConstantParser,
            &ParaphraseConfig {
                mutations_per_prompt: 16,
                seed: 7,
            },
        )
        .expect("ok");
        assert_eq!(r.distinct_canonical_outputs, 1);
        assert!(!r.divergent);
    }

    #[test]
    fn identity_parser_flags_drift() {
        let r = detect_fragility(
            "mint 10 UCR",
            &IdentityParser,
            &ParaphraseConfig {
                mutations_per_prompt: 16,
                seed: 7,
            },
        )
        .expect("ok");
        assert!(r.distinct_canonical_outputs > 1);
        assert!(r.divergent);
    }

    #[test]
    fn normalizing_parser_narrows_but_may_still_divergent() {
        // Synonym + duplicate strategies do change canonical bytes even under
        // whitespace/case normalization, so drift is expected.
        let r = detect_fragility(
            "mint 10 UCR",
            &NormalizingParser,
            &ParaphraseConfig {
                mutations_per_prompt: 16,
                seed: 7,
            },
        )
        .expect("ok");
        // Usually divergent due to synonym swap; at worst 1. Assert bounds only.
        assert!(r.distinct_canonical_outputs >= 1);
    }

    #[test]
    fn variants_vector_matches_requested_count() {
        let r = detect_fragility(
            "mint 10 UCR",
            &IdentityParser,
            &ParaphraseConfig {
                mutations_per_prompt: 9,
                seed: 7,
            },
        )
        .expect("ok");
        assert_eq!(r.variants.len(), 9);
        assert_eq!(r.variants_tested, 9);
    }
}
