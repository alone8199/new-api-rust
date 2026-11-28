//! 与数据库、外部接口共享的常量。
//!
//! **来源**：原项目 `constant/channel.go`、`common/constants.go`、`model/log.go`。
//! 数值一经发布即为契约（数据库存量数据依赖它们），禁止重排。

/// 用户角色。数值不可改：`users.role` 存量数据依赖。
pub mod role {
    pub const GUEST: i32 = 0;
    pub const COMMON: i32 = 1;
    pub const ADMIN: i32 = 10;
    pub const ROOT: i32 = 100;
}

/// 通用启用/禁用状态。
pub mod status {
    pub const ENABLED: i32 = 1;
    pub const DISABLED: i32 = 2;
}

/// 令牌状态。`0` 是 Go 零值，故意留空以区分「未初始化」。
pub mod token_status {
    pub const UNKNOWN: i32 = 0;
    pub const ENABLED: i32 = 1;
    pub const DISABLED: i32 = 2;
    pub const EXPIRED: i32 = 3;
    pub const EXHAUSTED: i32 = 4;
}

/// 渠道状态。
pub mod channel_status {
    pub const UNKNOWN: i32 = 0;
    pub const ENABLED: i32 = 1;
    pub const MANUALLY_DISABLED: i32 = 2;
    pub const AUTO_DISABLED: i32 = 3;
}

/// 日志类型。
pub mod log_type {
    pub const UNKNOWN: i32 = 0;
    pub const TOPUP: i32 = 1;
    pub const CONSUME: i32 = 2;
    pub const MANAGE: i32 = 3;
    pub const SYSTEM: i32 = 4;
    pub const ERROR: i32 = 5;
    pub const REFUND: i32 = 6;
    pub const LOGIN: i32 = 7;
}

/// 兑换码状态。
pub mod redemption_status {
    pub const UNUSED: i32 = 1;
    pub const USED: i32 = 2;
    pub const EXPIRED: i32 = 3;
}

/// 订单状态。
pub mod topup_status {
    pub const PENDING: i32 = 1;
    pub const SUCCESS: i32 = 2;
    pub const FAILED: i32 = 3;
    pub const EXPIRED: i32 = 4;
}

/// 默认额度换算：1 美元 = 500_000 quota。与原项目 `QuotaPerUnit` 默认值一致。
pub const DEFAULT_QUOTA_PER_UNIT: f64 = 500_000.0;

/// 渠道类型编号。完整 63 种，序号与原项目逐个对齐。
pub mod channel_type {
    pub const UNKNOWN: i32 = 0;
    pub const OPENAI: i32 = 1;
    pub const MIDJOURNEY: i32 = 2;
    pub const AZURE: i32 = 3;
    pub const OLLAMA: i32 = 4;
    pub const MIDJOURNEY_PLUS: i32 = 5;
    pub const OPENAI_MAX: i32 = 6;
    pub const OH_MY_GPT: i32 = 7;
    pub const CUSTOM: i32 = 8;
    pub const AILS: i32 = 9;
    pub const AI_PROXY: i32 = 10;
    pub const PALM: i32 = 11;
    pub const API2GPT: i32 = 12;
    pub const AIGC2D: i32 = 13;
    pub const ANTHROPIC: i32 = 14;
    pub const BAIDU: i32 = 15;
    pub const ZHIPU: i32 = 16;
    pub const ALI: i32 = 17;
    pub const XUNFEI: i32 = 18;
    pub const Q360: i32 = 19;
    pub const OPENROUTER: i32 = 20;
    pub const AI_PROXY_LIBRARY: i32 = 21;
    pub const FASTGPT: i32 = 22;
    pub const TENCENT: i32 = 23;
    pub const GEMINI: i32 = 24;
    pub const MOONSHOT: i32 = 25;
    pub const ZHIPU_V4: i32 = 26;
    pub const PERPLEXITY: i32 = 27;
    pub const LINGYI_WANWU: i32 = 31;
    pub const AWS: i32 = 33;
    pub const COHERE: i32 = 34;
    pub const MINIMAX: i32 = 35;
    pub const SUNO_API: i32 = 36;
    pub const DIFY: i32 = 37;
    pub const JINA: i32 = 38;
    pub const SILICON_FLOW: i32 = 40;
    pub const VERTEX_AI: i32 = 41;
    pub const MISTRAL: i32 = 42;
    pub const DEEPSEEK: i32 = 43;
    pub const MOKA_AI: i32 = 44;
    pub const VOLC_ENGINE: i32 = 45;
    pub const BAIDU_V2: i32 = 46;
    pub const XINFERENCE: i32 = 47;
    pub const XAI: i32 = 48;
    pub const COZE: i32 = 49;
    pub const KLING: i32 = 50;
    pub const JIMENG: i32 = 51;
    pub const VIDU: i32 = 52;
    pub const SUBMODEL: i32 = 53;
    pub const DOUBAO_VIDEO: i32 = 54;
    pub const SORA: i32 = 55;
    pub const REPLICATE: i32 = 56;
    pub const CODEX: i32 = 57;
    pub const ADVANCED_CUSTOM: i32 = 58;
    pub const SUB2API: i32 = 59;
    pub const NEW_API: i32 = 60;
    pub const TASK_PLUGIN: i32 = 61;
    pub const VLLM: i32 = 62;
    pub const SGLANG: i32 = 63;

    /// 面向界面展示的名称。管理端下拉框由此生成，避免前后端各写一份。
    pub fn name(t: i32) -> &'static str {
        match t {
            OPENAI => "OpenAI",
            AZURE => "Azure",
            ANTHROPIC => "Anthropic",
            GEMINI => "Google Gemini",
            VERTEX_AI => "Vertex AI",
            BAIDU | BAIDU_V2 => "百度文心",
            ALI => "阿里通义",
            ZHIPU | ZHIPU_V4 => "智谱",
            XUNFEI => "讯飞",
            TENCENT => "腾讯混元",
            MOONSHOT => "Moonshot",
            DEEPSEEK => "DeepSeek",
            OLLAMA => "Ollama",
            XAI => "xAI",
            MISTRAL => "Mistral",
            COHERE => "Cohere",
            OPENROUTER => "OpenRouter",
            SILICON_FLOW => "SiliconFlow",
            AWS => "AWS Bedrock",
            VLLM => "vLLM",
            SGLANG => "SGLang",
            CUSTOM | ADVANCED_CUSTOM => "自定义",
            _ => "其他",
        }
    }

    /// 是否走 OpenAI 协议（`/v1/chat/completions` 直通）。
    ///
    /// OpenAI 协议族的渠道可以走零拷贝转发路径；其余需要协议转换适配器。
    pub fn is_openai_compatible(t: i32) -> bool {
        matches!(
            t,
            OPENAI
                | AZURE
                | OPENAI_MAX
                | OH_MY_GPT
                | CUSTOM
                | AILS
                | AI_PROXY
                | API2GPT
                | AIGC2D
                | OPENROUTER
                | AI_PROXY_LIBRARY
                | FASTGPT
                | MOONSHOT
                | DEEPSEEK
                | SILICON_FLOW
                | XAI
                | MISTRAL
                | PERPLEXITY
                | JINA
                | SUBMODEL
                | VLLM
                | SGLANG
                | NEW_API
                | SUB2API
                | ADVANCED_CUSTOM
        )
    }
}

/// 模型计费模式。
pub mod billing_mode {
    /// 按 token 计费（默认）。
    pub const BY_TOKENS: i32 = 0;
    /// 按次计费（图片、视频、MJ 等）。
    pub const BY_TIMES: i32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_type_ids_are_stable() {
        assert_eq!(channel_type::OPENAI, 1);
        assert_eq!(channel_type::ANTHROPIC, 14);
        assert_eq!(channel_type::GEMINI, 24);
        assert_eq!(channel_type::DEEPSEEK, 43);
        assert_eq!(channel_type::SGLANG, 63);
    }

    #[test]
    fn status_values_stable() {
        assert_eq!(role::ROOT, 100);
        assert_eq!(token_status::ENABLED, 1);
        assert_eq!(channel_status::AUTO_DISABLED, 3);
        assert_eq!(log_type::CONSUME, 2);
    }

    #[test]
    fn openai_compat_classification() {
        assert!(channel_type::is_openai_compatible(channel_type::OPENAI));
        assert!(channel_type::is_openai_compatible(channel_type::DEEPSEEK));
        assert!(!channel_type::is_openai_compatible(channel_type::ANTHROPIC));
        assert!(!channel_type::is_openai_compatible(channel_type::GEMINI));
    }
}
