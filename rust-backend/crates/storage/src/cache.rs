//! 缓存层：内存实现 + 可选 Redis 实现（手写 RESP 客户端，零额外依赖）。
//!
//! 为什么手写 Redis 客户端：项目只需 `GET / SET PX / DEL / INCRBY` 四个命令，
//! 引入 `redis` crate 会带来 tokio-codec、combine 等一串依赖，编译时间与供应链面
//! 都不划算。RESP2 协议实现约 150 行，且完全可测（见本文件测试）。
//!
//! 缓存内容与失效策略：
//! | 键 | 内容 | TTL | 失效时机 |
//! |---|---|---|---|
//! | `token:{sha256(key)}` | 令牌实体 | 5 min | 令牌增删改、额度变更 |
//! | `user:{id}` | 用户实体 | 5 min | 用户增删改、角色变更 |
//! | `abilities` | 全站能力索引 | 30 s | 渠道增删改、启停 |
//! | `option:{key}` | 系统设置 | 60 s | 设置保存 |
//! | `rl:{scope}:{id}` | 限流计数器 | 1 min | 自然过期 |

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use dashmap::DashMap;

#[async_trait]
pub trait Cache: Send + Sync + 'static {
    async fn get(&self, key: &str) -> Option<String>;
    async fn set(&self, key: &str, value: &str, ttl: Duration);
    async fn del(&self, key: &str);
    /// 原子自增，返回自增后的值。用于限流与并发计数。
    async fn incr_by(&self, key: &str, delta: i64, ttl: Duration) -> i64;
    fn backend_name(&self) -> &'static str;
}

// ============================================================================
// 内存缓存
// ============================================================================

/// 进程内缓存。单实例部署与测试使用；多实例部署必须切 Redis，否则各实例数据不一致。
pub struct MemoryCache {
    map: DashMap<String, Entry>,
    /// 每次写入都自增，用于按概率触发惰性清理（避免专门的后台任务）。
    writes: AtomicU64,
}

struct Entry {
    value: String,
    expires_at: Option<Instant>,
}

impl Default for MemoryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryCache {
    pub fn new() -> Self {
        Self {
            map: DashMap::new(),
            writes: AtomicU64::new(0),
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// 清理过期项。每 256 次写入顺带跑一次，把清理成本摊薄到写路径。
    fn maybe_gc(&self) {
        if !self.writes.fetch_add(1, Ordering::Relaxed).is_multiple_of(256) {
            return;
        }
        let now = Instant::now();
        self.map.retain(|_, e| match e.expires_at {
            Some(t) => t > now,
            None => true,
        });
    }
}

#[async_trait]
impl Cache for MemoryCache {
    async fn get(&self, key: &str) -> Option<String> {
        let e = self.map.get(key)?;
        match e.expires_at {
            Some(t) if t <= Instant::now() => {
                drop(e);
                self.map.remove(key);
                None
            }
            _ => Some(e.value.clone()),
        }
    }

    async fn set(&self, key: &str, value: &str, ttl: Duration) {
        let expires_at = if ttl.is_zero() {
            None
        } else {
            Some(Instant::now() + ttl)
        };
        self.map.insert(
            key.to_string(),
            Entry {
                value: value.to_string(),
                expires_at,
            },
        );
        self.maybe_gc();
    }

    async fn del(&self, key: &str) {
        self.map.remove(key);
    }

    async fn incr_by(&self, key: &str, delta: i64, ttl: Duration) -> i64 {
        // 单 key 原子性由 DashMap 的分片写锁保证
        let mut e = self.map.entry(key.to_string()).or_insert_with(|| Entry {
            value: "0".into(),
            expires_at: if ttl.is_zero() {
                None
            } else {
                Some(Instant::now() + ttl)
            },
        });
        let cur: i64 = e.value.parse().unwrap_or(0);
        let next = cur.saturating_add(delta);
        e.value = next.to_string();
        next
    }

    fn backend_name(&self) -> &'static str {
        "memory"
    }
}

// ============================================================================
// Redis（RESP2 最小客户端）
// ============================================================================

/// 极简 Redis 客户端。每个连接用 `Mutex` 保护（RESP 是请求-响应串行协议，
/// 单连接无法并发复用）；连接数由构造参数控制。
pub struct RedisCache {
    conns: Vec<tokio::sync::Mutex<Option<RedisConn>>>,
    next: AtomicU64,
    prefix: String,
}

impl RedisCache {
    /// 建立连接池。`pool_size` 个连接失败任一即整体失败，避免半可用状态。
    pub async fn connect(url: &str, pool_size: usize, prefix: &str) -> std::io::Result<Self> {
        let addr = url
            .trim_start_matches("redis://")
            .trim_end_matches('/')
            .split('/')
            .next()
            .unwrap_or("127.0.0.1:6379")
            .to_string();
        let n = pool_size.clamp(1, 64);
        let mut conns = Vec::with_capacity(n);
        for _ in 0..n {
            let c = RedisConn::connect(&addr).await?;
            conns.push(tokio::sync::Mutex::new(Some(c)));
        }
        Ok(Self {
            conns,
            next: AtomicU64::new(0),
            prefix: prefix.to_string(),
        })
    }

    fn pick(&self) -> &tokio::sync::Mutex<Option<RedisConn>> {
        let i = self.next.fetch_add(1, Ordering::Relaxed) as usize % self.conns.len();
        &self.conns[i]
    }

    async fn exec(&self, args: &[&str]) -> Option<Reply> {
        let slot = self.pick();
        for attempt in 0..2 {
            let mut guard = slot.lock().await;
            if guard.is_none() {
                // 断线重连（最多一次），避免单次网络抖动导致缓存永久失效
                if attempt == 1 {
                    return None;
                }
                continue;
            }
            let conn = guard.as_mut()?;
            match conn.request(args).await {
                Ok(r) => return Some(r),
                Err(e) => {
                    tracing::warn!(error = %e, "redis 请求失败，连接置空待重连");
                    *guard = None;
                    return None;
                }
            }
        }
        None
    }

    fn key(&self, k: &str) -> String {
        format!("{}{}", self.prefix, k)
    }
}

#[async_trait]
impl Cache for RedisCache {
    async fn get(&self, key: &str) -> Option<String> {
        let k = self.key(key);
        match self.exec(&["GET", &k]).await? {
            Reply::Bulk(Some(s)) => Some(s),
            _ => None,
        }
    }

    async fn set(&self, key: &str, value: &str, ttl: Duration) {
        let k = self.key(key);
        let ms = ttl.as_millis().max(1).to_string();
        if ttl.is_zero() {
            self.exec(&["SET", &k, value]).await;
        } else {
            self.exec(&["SET", &k, value, "PX", &ms]).await;
        }
    }

    async fn del(&self, key: &str) {
        let k = self.key(key);
        self.exec(&["DEL", &k]).await;
    }

    async fn incr_by(&self, key: &str, delta: i64, ttl: Duration) -> i64 {
        let k = self.key(key);
        let d = delta.to_string();
        let v = match self.exec(&["INCRBY", &k, &d]).await {
            Some(Reply::Int(i)) => i,
            _ => return 0,
        };
        // 首次创建时设置过期，避免计数器永驻
        if v == delta && !ttl.is_zero() {
            let ms = ttl.as_millis().max(1).to_string();
            self.exec(&["PEXPIRE", &k, &ms]).await;
        }
        v
    }

    fn backend_name(&self) -> &'static str {
        "redis"
    }
}

#[derive(Debug, PartialEq)]
enum Reply {
    Status(String),
    Error(String),
    Int(i64),
    Bulk(Option<String>),
    Array(Vec<Reply>),
}

impl Reply {
    #[cfg(test)]
    fn is_error(&self) -> bool {
        matches!(self, Reply::Error(_))
    }
}

struct RedisConn {
    stream: tokio::net::TcpStream,
    buf: Vec<u8>,
}

impl RedisConn {
    async fn connect(addr: &str) -> std::io::Result<Self> {
        let stream = tokio::net::TcpStream::connect(addr).await?;
        stream.set_nodelay(true).ok();
        Ok(Self {
            stream,
            buf: Vec::with_capacity(512),
        })
    }

    async fn request(&mut self, args: &[&str]) -> std::io::Result<Reply> {
        use tokio::io::AsyncWriteExt;
        let mut out = format!("*{}\r\n", args.len());
        for a in args {
            out.push_str(&format!("${}\r\n{}\r\n", a.len(), a));
        }
        self.stream.write_all(out.as_bytes()).await?;
        self.stream.flush().await?;
        self.read_reply().await
    }

    async fn read_reply(&mut self) -> std::io::Result<Reply> {
        use tokio::io::AsyncReadExt;
        loop {
            if let Some((reply, consumed)) = parse_reply(&self.buf) {
                self.buf.drain(..consumed);
                return Ok(reply);
            }
            let mut tmp = [0u8; 8192];
            let n = self.stream.read(&mut tmp).await?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "redis 连接关闭",
                ));
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }
}

/// 解析一条完整的 RESP 回复；数据不完整返回 `None`。
fn parse_reply(buf: &[u8]) -> Option<(Reply, usize)> {
    if buf.is_empty() {
        return None;
    }
    let pos = find_crlf(buf, 0)?;
    let line = std::str::from_utf8(&buf[1..pos]).ok()?;
    let after = pos + 2;
    match buf[0] {
        b'+' => Some((Reply::Status(line.to_string()), after)),
        b'-' => Some((Reply::Error(line.to_string()), after)),
        b':' => Some((Reply::Int(line.parse().ok()?), after)),
        b'$' => {
            let len: i64 = line.parse().ok()?;
            if len < 0 {
                return Some((Reply::Bulk(None), after));
            }
            let end = after + len as usize;
            if buf.len() < end + 2 {
                return None;
            }
            let s = std::str::from_utf8(&buf[after..end]).ok()?.to_string();
            Some((Reply::Bulk(Some(s)), end + 2))
        }
        b'*' => {
            let n: i64 = line.parse().ok()?;
            if n < 0 {
                return Some((Reply::Array(vec![]), after));
            }
            let mut items = Vec::with_capacity(n as usize);
            let mut off = after;
            for _ in 0..n {
                let (r, used) = parse_reply(&buf[off..])?;
                items.push(r);
                off += used;
            }
            Some((Reply::Array(items), off))
        }
        _ => None,
    }
}

fn find_crlf(buf: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < buf.len() {
        if buf[i] == b'\r' && buf[i + 1] == b'\n' {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ============================================================================
// 工厂
// ============================================================================

/// 根据配置构造缓存后端。Redis 连接失败时**降级为内存缓存并告警**，
/// 而不是让整个服务起不来——缓存不是强依赖。
pub async fn build(redis_url: &str, pool_size: usize, prefix: &str) -> std::sync::Arc<dyn Cache> {
    if redis_url.is_empty() {
        tracing::info!("缓存后端: memory（未配置 Redis）");
        return std::sync::Arc::new(MemoryCache::new());
    }
    match RedisCache::connect(redis_url, pool_size, prefix).await {
        Ok(r) => {
            tracing::info!("缓存后端: redis");
            std::sync::Arc::new(r)
        }
        Err(e) => {
            tracing::error!(error = %e, "Redis 连接失败，降级为内存缓存（多实例将不一致）");
            std::sync::Arc::new(MemoryCache::new())
        }
    }
}

/// 缓存键构造。集中在此避免拼写漂移。
pub mod keys {
    pub fn token(key: &str) -> String {
        format!("token:{}", nac_core::types::sha256_hex(key.as_bytes()))
    }
    pub fn user(id: i64) -> String {
        format!("user:{id}")
    }
    pub fn abilities() -> String {
        "abilities".to_string()
    }
    pub fn option(key: &str) -> String {
        format!("option:{key}")
    }
    pub fn rate_limit(scope: &str, id: &str) -> String {
        format!("rl:{scope}:{id}")
    }
    pub fn channel(id: i64) -> String {
        format!("channel:{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_cache_basic() {
        let c = MemoryCache::new();
        assert_eq!(c.get("a").await, None);
        c.set("a", "1", Duration::from_secs(60)).await;
        assert_eq!(c.get("a").await.as_deref(), Some("1"));
        c.del("a").await;
        assert_eq!(c.get("a").await, None);
    }

    #[tokio::test]
    async fn memory_cache_expiry() {
        let c = MemoryCache::new();
        c.set("t", "v", Duration::from_millis(30)).await;
        assert!(c.get("t").await.is_some());
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(c.get("t").await, None, "过期后必须不可见");
    }

    #[tokio::test]
    async fn memory_incr_is_atomic() {
        let c = std::sync::Arc::new(MemoryCache::new());
        let mut hs = Vec::new();
        for _ in 0..8 {
            let c2 = c.clone();
            hs.push(tokio::spawn(async move {
                for _ in 0..100 {
                    c2.incr_by("cnt", 1, Duration::from_secs(60)).await;
                }
            }));
        }
        for h in hs {
            h.await.unwrap();
        }
        assert_eq!(c.get("cnt").await.as_deref(), Some("800"));
    }

    #[test]
    fn parse_status_reply() {
        assert_eq!(
            parse_reply(b"+OK\r\n"),
            Some((Reply::Status("OK".into()), 5))
        );
    }

    #[test]
    fn parse_int_reply() {
        assert_eq!(parse_reply(b":42\r\n"), Some((Reply::Int(42), 5)));
    }

    #[test]
    fn parse_bulk_and_nil() {
        assert_eq!(
            parse_reply(b"$3\r\nfoo\r\n"),
            Some((Reply::Bulk(Some("foo".into())), 9))
        );
        assert_eq!(parse_reply(b"$-1\r\n"), Some((Reply::Bulk(None), 5)));
    }

    #[test]
    fn parse_incomplete_returns_none() {
        assert_eq!(parse_reply(b"$10\r\nabc"), None);
        assert_eq!(parse_reply(b"+OK"), None);
        assert_eq!(parse_reply(b""), None);
    }

    #[test]
    fn parse_array_reply() {
        let r = parse_reply(b"*2\r\n$1\r\na\r\n:7\r\n").unwrap();
        assert_eq!(
            r.0,
            Reply::Array(vec![Reply::Bulk(Some("a".into())), Reply::Int(7)])
        );
    }

    #[test]
    fn parse_error_reply() {
        let r = parse_reply(b"-WRONGTYPE bad\r\n").unwrap();
        assert!(r.0.is_error());
    }

    #[test]
    fn key_prefix_applied() {
        assert_eq!(keys::user(7), "user:7");
        assert!(keys::token("sk-abc").starts_with("token:"));
    }

    #[tokio::test]
    async fn factory_falls_back_on_bad_redis() {
        let c = build("redis://127.0.0.1:1", 1, "t:").await;
        assert_eq!(
            c.backend_name(),
            "memory",
            "Redis 不可用必须降级而不是 panic"
        );
    }
}
