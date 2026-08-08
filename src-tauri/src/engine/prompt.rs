//! Prompt 来源解析（FR-2）：内置 / 单条 / 多条随机轮换 / 随机长度填充。

use crate::models::PromptSource;
use crate::protocol::estimator;

pub struct PromptGen {
    source: PromptSource,
}

impl PromptGen {
    pub fn new(source: PromptSource) -> Self {
        Self { source }
    }

    /// 第 seq 个请求的 prompt（同 seq 确定性，便于排查与重现）
    pub fn next(&self, seq: u64) -> String {
        match &self.source {
            PromptSource::Builtin => estimator::builtin_prompt().to_string(),
            PromptSource::Single { text } => {
                if text.trim().is_empty() {
                    estimator::builtin_prompt().to_string()
                } else {
                    text.clone()
                }
            }
            PromptSource::Rotate { items } => {
                let usable: Vec<&String> = items.iter().filter(|s| !s.trim().is_empty()).collect();
                if usable.is_empty() {
                    return estimator::builtin_prompt().to_string();
                }
                // 与 seq 绑定的伪随机轮换（LCG），保证同 seq 可重现
                let idx = (seq
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407)
                    >> 33) as usize
                    % usable.len();
                usable[idx].clone()
            }
            PromptSource::RandomLength { min_tokens, max_tokens } => {
                estimator::make_random_prompt(*min_tokens, *max_tokens, seq)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_and_single() {
        let g = PromptGen::new(PromptSource::Builtin);
        assert!(!g.next(0).is_empty());
        let g = PromptGen::new(PromptSource::Single { text: "hi".into() });
        assert_eq!(g.next(3), "hi");
        // 空单条兜底内置
        let g = PromptGen::new(PromptSource::Single { text: "  ".into() });
        assert!(!g.next(0).trim().is_empty());
    }

    #[test]
    fn rotate_is_deterministic_and_covers() {
        let items = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let g = PromptGen::new(PromptSource::Rotate { items: items.clone() });
        assert_eq!(g.next(7), g.next(7));
        let mut seen = std::collections::HashSet::new();
        for seq in 0..100 {
            seen.insert(g.next(seq));
        }
        assert!(seen.len() >= 2, "100 次轮换应覆盖多条");
        // 全空列表兜底内置
        let g = PromptGen::new(PromptSource::Rotate { items: vec!["".into()] });
        assert!(!g.next(0).trim().is_empty());
    }

    #[test]
    fn random_length_varies() {
        let g = PromptGen::new(PromptSource::RandomLength { min_tokens: 30, max_tokens: 50 });
        assert_ne!(g.next(1), g.next(2));
    }
}
