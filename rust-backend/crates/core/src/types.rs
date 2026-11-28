//! 通用类型：分页、ID 生成、额度换算、时间。
//!
//! **约定**（贯穿全项目）：所有时间戳对外与对数据库都是 `i64`（Unix 秒）。
//! 原因：原项目 API 返回的就是 Unix 秒数字，前端 `new Date(ts * 1000)` 直接使用；
//! 若内部改 `DateTime<Utc>`，每个 DTO 都要转换，且迁移旧库时还要处理 datetime → 时间戳格式差异。

use serde::{Deserialize, Serialize};

/// 统一分页请求。`page` 从 1 开始（与原项目 `p` 参数一致）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PageReq {
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_page_size")]
    pub page_size: u32,
}

fn default_page() -> u32 {
    1
}
fn default_page_size() -> u32 {
    20
}

impl Default for PageReq {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 20,
        }
    }
}

impl PageReq {
    pub fn new(page: u32, page_size: u32) -> Self {
        Self {
            page: page.max(1),
            page_size: page_size.clamp(1, 100),
        }
    }
    pub fn offset(&self) -> i64 {
        ((self.page.max(1) - 1) as i64) * self.page_size.clamp(1, 100) as i64
    }
    pub fn limit(&self) -> i64 {
        self.page_size.clamp(1, 100) as i64
    }
}

/// 统一分页响应。原项目管理面返回 `{success, message, data: {items, total, page, page_size}}`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, total: i64, req: PageReq) -> Self {
        Self {
            items,
            total,
            page: req.page,
            page_size: req.page_size,
        }
    }
    pub fn empty(req: PageReq) -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            page: req.page,
            page_size: req.page_size,
        }
    }
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            total: self.total,
            page: self.page,
            page_size: self.page_size,
        }
    }
}

/// 布尔字段的「数据库用整数、JSON 用布尔」桥接。
///
/// ## 为什么不用 `bool`
///
/// `sqlx::Any` 对 `bool` 的类型兼容检查是严格匹配，而 SQLite 的布尔列底层是
/// `INTEGER`，解码时报 `Rust type bool is not compatible with SQL type BIGINT`。
/// MySQL（TINYINT）与 PostgreSQL（BOOLEAN）行为又各不相同。
/// 因此实体字段统一用 `i64` 存储，序列化时转成 JSON 布尔——对外 API 形状不变。
pub mod boolserde {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bool(*v != 0)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum B {
            Bool(bool),
            Int(i64),
        }
        Ok(match B::deserialize(d)? {
            B::Bool(b) => b as i64,
            B::Int(i) => i,
        })
    }

    /// 便捷：整数 → 布尔
    #[inline]
    pub fn b(v: i64) -> bool {
        v != 0
    }

    /// 便捷：布尔 → 整数
    #[inline]
    pub fn i(v: bool) -> i64 {
        if v {
            1
        } else {
            0
        }
    }
}

/// 当前 Unix 秒。
#[inline]
pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

/// 额度换算：quota → 美元。
#[inline]
pub fn quota_to_usd(quota: i64, quota_per_unit: f64) -> f64 {
    if quota_per_unit <= 0.0 {
        return 0.0;
    }
    quota as f64 / quota_per_unit
}

/// 额度换算：美元 → quota（向上取整，避免因浮点误差少扣）。
#[inline]
pub fn usd_to_quota(usd: f64, quota_per_unit: f64) -> i64 {
    if usd <= 0.0 {
        return 0;
    }
    (usd * quota_per_unit).ceil() as i64
}

/// 生成用户可见的令牌 Key（`sk-` 前缀 + 48 位随机字母数字），与原项目长度一致。
pub fn generate_token_key() -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::thread_rng();
    let body: String = (0..48)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect();
    format!("sk-{body}")
}

/// 生成兑换码（与原项目一致的可读格式：分段大写字母数字）。
pub fn generate_redemption_key() -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..4)
        .map(|_| {
            (0..8)
                .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// 生成邀请码（8 位）。
pub fn generate_aff_code() -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}

/// SHA-256 十六进制摘要，用于缓存键与幂等键。
pub fn sha256_hex(input: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(input);
    hex_encode(&h.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// 常量时间比较，用于令牌/签名比对，避免时序侧信道。
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 掩码敏感信息：保留首尾各 4 位。
pub fn mask_secret(s: &str) -> String {
    let n = s.chars().count();
    if n <= 8 {
        return "*".repeat(n.max(4));
    }
    let head: String = s.chars().take(4).collect();
    let tail: String = s.chars().skip(n - 4).collect();
    format!("{head}{}{tail}", "*".repeat((n - 8).min(12)))
}

/// 大数字缩写（前端额度展示同款规则，后端导出 CSV 时复用）。
pub fn humanize_number(n: f64) -> String {
    const UNITS: [(f64, &str); 4] = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
    for (div, suffix) in UNITS {
        if n.abs() >= div {
            return format!("{:.2}{suffix}", n / div);
        }
    }
    format!("{n:.0}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_clamps() {
        let p = PageReq::new(0, 999);
        assert_eq!(p.page, 1);
        assert_eq!(p.page_size, 100);
        assert_eq!(p.offset(), 0);
        assert_eq!(p.limit(), 100);
    }

    #[test]
    fn quota_conversion_roundtrip() {
        let q = usd_to_quota(1.0, DEFAULT_QUOTA_PER_UNIT);
        assert_eq!(q, 500_000);
        assert!((quota_to_usd(q, DEFAULT_QUOTA_PER_UNIT) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn usd_rounds_up() {
        // 0.0000011 美元 * 500000 = 0.55 → 必须向上取整为 1，不能静默变成 0
        assert_eq!(usd_to_quota(0.0000011, 500_000.0), 1);
    }

    #[test]
    fn token_key_shape() {
        let k = generate_token_key();
        assert!(k.starts_with("sk-"));
        assert_eq!(k.len(), 51);
    }

    #[test]
    fn ct_eq_works() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn mask_keeps_edges() {
        // 19 字符：保留前 4 + 后 4，中间 11 个星号
        assert_eq!(mask_secret("sk-1234567890abcdef"), "sk-1***********cdef");
        assert_eq!(mask_secret("short"), "*****");
    }

    use crate::constant::DEFAULT_QUOTA_PER_UNIT;
}
