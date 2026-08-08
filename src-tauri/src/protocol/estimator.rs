//! token 本地估算（FR-5.1 usage 缺失兜底）与随机长度 prompt 生成（FR-2 Prompt 来源④）。
//! 使用 tiktoken cl100k_base 作为三协议统一近似口径；报告侧会标注"本地估算"来源占比。

use std::sync::OnceLock;

use tiktoken_rs::{cl100k_base, CoreBPE};

fn bpe() -> &'static CoreBPE {
    static BPE: OnceLock<CoreBPE> = OnceLock::new();
    BPE.get_or_init(|| cl100k_base().expect("cl100k_base 初始化失败"))
}

/// 估算文本 token 数（近似值，三协议统一口径）
pub fn estimate_tokens(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    bpe().encode_with_special_tokens(text).len() as u64
}

/// 词表：中英混合，拼接后 token 分布接近真实 prompt
const WORDS: &[&str] = &[
    "模型", "推理", "延迟", "吞吐", "渠道", "压测", "指标", "对比", "报告", "流式",
    "响应", "网络", "缓存", "采样", "分布", "系统", "评估", "配置", "并发", "队列",
    "latency", "throughput", "stream", "token", "benchmark", "channel", "metric",
    "request", "gateway", "upstream", "protocol", "adaptive", "vector", "context",
    "分析", "监控", "曲线", "百分位", "直方图", "调度", "限速", "抖动", "重试", "熔断",
];

/// 生成 token 数落在 [min_tokens, max_tokens] 内的随机 prompt。
/// seq 参与种子使各请求内容互不相同（防上游缓存命中）；确定性（同 seq 同结果）便于测试。
pub fn make_random_prompt(min_tokens: u32, max_tokens: u32, seq: u64) -> String {
    let (lo, hi) = if min_tokens <= max_tokens {
        (min_tokens.max(1), max_tokens.max(1))
    } else {
        (max_tokens.max(1), min_tokens.max(1))
    };
    // 简单 LCG，避免引入全局随机状态；seq 混入大质数扰动
    let mut state = seq.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    // 目标值取区间内随机点
    let target = lo as u64 + (next() as u64) % (hi as u64 - lo as u64 + 1);

    let mut out = String::with_capacity(target as usize * 4);
    out.push_str(&format!("请求#{seq}："));
    let mut guard = 0u32;
    while estimate_tokens(&out) < target && guard < 200_000 {
        out.push_str(WORDS[next() % WORDS.len()]);
        out.push(' ');
        guard += 1;
    }
    out
}

/// 内置默认 prompt
pub fn builtin_prompt() -> &'static str {
    "请用大约 300 字介绍一下大语言模型的流式输出原理，并解释 TTFT 与 TPOT 两个指标的含义。"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_known_text_magnitude() {
        let n = estimate_tokens("hello world, this is a token estimate test");
        assert!((5..=20).contains(&n), "unexpected token count: {n}");
        assert_eq!(estimate_tokens(""), 0);
        assert!(estimate_tokens("大模型流式输出") > 0);
    }

    #[test]
    fn random_prompt_in_range_and_varies_by_seq() {
        let p1 = make_random_prompt(100, 150, 1);
        let p2 = make_random_prompt(100, 150, 2);
        let t1 = estimate_tokens(&p1);
        // 逐词追加，允许最后一词越界的小容差
        assert!((100..=160).contains(&t1), "tokens out of range: {t1}");
        assert_ne!(p1, p2, "不同 seq 应产出不同内容");
        // 同 seq 确定性
        assert_eq!(p1, make_random_prompt(100, 150, 1));
    }

    #[test]
    fn random_prompt_handles_reversed_bounds() {
        let p = make_random_prompt(50, 30, 9);
        let t = estimate_tokens(&p);
        assert!((30..=60).contains(&t), "tokens out of range: {t}");
    }
}
