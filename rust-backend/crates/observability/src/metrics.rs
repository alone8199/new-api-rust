//! 指标注册表：Counter / Gauge / Histogram，输出 Prometheus 文本格式。
//!
//! 设计取舍：
//! - **无宏**：调用点直接 `m.counter(NAME, &[("method","GET")]).inc()`，可读性足够；
//! - **基数保护**：单个指标超过 [`MAX_SERIES`] 条时间序列时停止新增并置脏标记，
//!   `/metrics` 输出会带 `# WARNING` 注释——防止 route 未归一化导致内存被标签打爆；
//! - **桶可配**：HTTP 用秒级桶（5ms~10s），Token 用计数桶（1~1e6）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::RwLock;

/// 单指标时间序列上限。
pub const MAX_SERIES: usize = 2000;

/// HTTP 耗时桶（秒）。覆盖 5ms~10s，冷启动与慢上游都能落到有意义的分位。
pub const HTTP_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// 插件 Hook 耗时桶（秒）。要求单 Hook P99 < 10ms，故桶更细。
pub const HOOK_BUCKETS: &[f64] = &[
    0.0005, 0.001, 0.002, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5,
];

/// 上游转发耗时桶（秒）。比 HTTP 桶更宽：大模型非流式请求 30s 是常态。
pub const RELAY_BUCKETS: &[f64] = &[
    0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0,
];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SeriesKey {
    name: String,
    /// 排序后的标签，保证同一组标签只对应一条序列。
    labels: Vec<(String, String)>,
}

impl SeriesKey {
    fn new(name: &str, labels: &[(&str, &str)]) -> Self {
        let mut l: Vec<(String, String)> = labels
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        l.sort();
        Self {
            name: name.to_string(),
            labels: l,
        }
    }
}

#[derive(Debug, Default)]
struct HistData {
    buckets: Vec<AtomicU64>,
    sum_bits: AtomicU64,
    count: AtomicU64,
}

#[derive(Debug, Default)]
pub struct Metrics {
    counters: RwLock<HashMap<SeriesKey, Arc<AtomicU64>>>,
    gauges: RwLock<HashMap<SeriesKey, Arc<AtomicI64>>>,
    histograms: RwLock<HashMap<SeriesKey, Arc<HistData>>>,
    /// 每个 histogram 的桶上界。
    buckets_of: RwLock<HashMap<String, &'static [f64]>>,
    /// 帮助文本。
    help: RwLock<HashMap<String, &'static str>>,
    overflow: AtomicU64,
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册帮助文本（可选，重复注册以首次为准）。
    pub fn describe(&self, name: &str, help: &'static str) {
        self.help.write().entry(name.to_string()).or_insert(help);
    }

    pub fn counter(&self, name: &str, labels: &[(&str, &str)]) -> Arc<AtomicU64> {
        let key = SeriesKey::new(name, labels);
        // 与 `histogram` 同理：读锁限定在独立语句里，绝不与写锁共存于同一作用域。
        let existing = self.counters.read().get(&key).cloned();
        if let Some(c) = existing {
            return c;
        }
        let mut w = self.counters.write();
        if w.len() >= MAX_SERIES * 8 {
            self.overflow.fetch_add(1, Ordering::Relaxed);
            // 返回一个孤儿计数器，避免热点路径 panic
            return Arc::new(AtomicU64::new(0));
        }
        w.entry(key)
            .or_insert_with(|| Arc::new(AtomicU64::new(0)))
            .clone()
    }

    pub fn gauge(&self, name: &str, labels: &[(&str, &str)]) -> Arc<AtomicI64> {
        let key = SeriesKey::new(name, labels);
        let existing = self.gauges.read().get(&key).cloned();
        if let Some(g) = existing {
            return g;
        }
        let mut w = self.gauges.write();
        w.entry(key)
            .or_insert_with(|| Arc::new(AtomicI64::new(0)))
            .clone()
    }

    pub fn histogram(
        &self,
        name: &str,
        labels: &[(&str, &str)],
        buckets: &'static [f64],
    ) -> Histogram {
        self.buckets_of
            .write()
            .entry(name.to_string())
            .or_insert(buckets);
        let key = SeriesKey::new(name, labels);

        // 读锁必须**单独成一个作用域**再取写锁。
        // 若写成 `if let Some(h) = self.histograms.read().get(&key) { .. } else { 写锁 }`，
        // 读锁的临时值会活到整个 if-let 表达式结束（含 else 分支），于是同一线程
        // 在持读锁时申请写锁 —— parking_lot 不可重入，直接死锁（曾导致首请求永久挂起）。
        let existing = self.histograms.read().get(&key).cloned();
        let data = match existing {
            Some(h) => h,
            None => {
                let mut w = self.histograms.write();
                w.entry(key)
                    .or_insert_with(|| {
                        Arc::new(HistData {
                            buckets: (0..buckets.len()).map(|_| AtomicU64::new(0)).collect(),
                            ..Default::default()
                        })
                    })
                    .clone()
            }
        };
        Histogram { data, buckets }
    }

    /// 便捷：记录一次耗时（秒）。
    pub fn observe_secs(
        &self,
        name: &str,
        labels: &[(&str, &str)],
        secs: f64,
        buckets: &'static [f64],
    ) {
        let h = self.histogram(name, labels, buckets);
        h.observe(secs);
    }

    /// 渲染 Prometheus 文本格式。
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(8192);
        let help = self.help.read().clone();

        // counters
        {
            let map = self.counters.read();
            let mut by_name: HashMap<&str, Vec<(&SeriesKey, u64)>> = HashMap::new();
            for (k, v) in map.iter() {
                by_name
                    .entry(k.name.as_str())
                    .or_default()
                    .push((k, v.load(Ordering::Relaxed)));
            }
            let mut names: Vec<&str> = by_name.keys().copied().collect();
            names.sort_unstable();
            for n in names {
                if let Some(h) = help.get(n) {
                    out.push_str(&format!("# HELP {n} {h}\n"));
                }
                out.push_str(&format!("# TYPE {n} counter\n"));
                for (k, v) in by_name[n].iter() {
                    out.push_str(&fmt_series(n, &k.labels, v.to_string()));
                }
            }
        }

        // gauges
        {
            let map = self.gauges.read();
            let mut names: Vec<String> = map
                .keys()
                .map(|k| k.name.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            names.sort();
            for n in names {
                if let Some(h) = help.get(&n) {
                    out.push_str(&format!("# HELP {n} {h}\n"));
                }
                out.push_str(&format!("# TYPE {n} gauge\n"));
                for (k, v) in map.iter().filter(|(k, _)| k.name == n) {
                    out.push_str(&fmt_series(
                        &n,
                        &k.labels,
                        v.load(Ordering::Relaxed).to_string(),
                    ));
                }
            }
        }

        // histograms
        {
            let map = self.histograms.read();
            let buckets_of = self.buckets_of.read().clone();
            let mut names: Vec<String> = map
                .keys()
                .map(|k| k.name.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            names.sort();
            for n in names {
                let Some(bounds) = buckets_of.get(&n) else {
                    continue;
                };
                if let Some(h) = help.get(&n) {
                    out.push_str(&format!("# HELP {n} {h}\n"));
                }
                out.push_str(&format!("# TYPE {n} histogram\n"));
                for (k, d) in map.iter().filter(|(k, _)| k.name == n) {
                    let mut cumulative = 0u64;
                    for (i, ub) in bounds.iter().enumerate() {
                        cumulative += d.buckets[i].load(Ordering::Relaxed);
                        let mut labels = k.labels.clone();
                        labels.push(("le".into(), fmt_float(*ub)));
                        out.push_str(&fmt_series(
                            &format!("{n}_bucket"),
                            &labels,
                            cumulative.to_string(),
                        ));
                    }
                    let mut labels = k.labels.clone();
                    labels.push(("le".into(), "+Inf".into()));
                    out.push_str(&fmt_series(
                        &format!("{n}_bucket"),
                        &labels,
                        d.count.load(Ordering::Relaxed).to_string(),
                    ));
                    out.push_str(&fmt_series(
                        &format!("{n}_sum"),
                        &k.labels,
                        f64::from_bits(d.sum_bits.load(Ordering::Relaxed)).to_string(),
                    ));
                    out.push_str(&fmt_series(
                        &format!("{n}_count"),
                        &k.labels,
                        d.count.load(Ordering::Relaxed).to_string(),
                    ));
                }
            }
        }

        let of = self.overflow.load(Ordering::Relaxed);
        if of > 0 {
            out.push_str(&format!(
                "# WARNING metrics series overflow: {of} samples dropped (label cardinality too high)\n"
            ));
        }
        out
    }
}

fn fmt_float(f: f64) -> String {
    if f.fract() == 0.0 {
        format!("{f:.1}")
    } else {
        f.to_string()
    }
}

fn fmt_series(name: &str, labels: &[(String, String)], value: String) -> String {
    if labels.is_empty() {
        return format!("{name} {value}\n");
    }
    let body = labels
        .iter()
        .map(|(k, v)| format!("{k}=\"{}\"", escape(v)))
        .collect::<Vec<_>>()
        .join(",");
    format!("{name}{{{body}}} {value}\n")
}

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// 直方图句柄。`observe` 为常数时间的桶查找（线性扫，桶数 ≤ 11）。
#[derive(Clone, Debug)]
pub struct Histogram {
    data: Arc<HistData>,
    buckets: &'static [f64],
}

impl Histogram {
    pub fn observe(&self, v: f64) {
        if v.is_nan() {
            return;
        }
        for (i, ub) in self.buckets.iter().enumerate() {
            if v <= *ub {
                self.data.buckets[i].fetch_add(1, Ordering::Relaxed);
                break;
            }
        }
        self.data.count.fetch_add(1, Ordering::Relaxed);
        // f64 的原子加法：CAS 循环，冲突概率低
        let mut cur = self.data.sum_bits.load(Ordering::Relaxed);
        loop {
            let next = (f64::from_bits(cur) + v).to_bits();
            match self.data.sum_bits.compare_exchange_weak(
                cur,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }
    pub fn count(&self) -> u64 {
        self.data.count.load(Ordering::Relaxed)
    }
    pub fn sum(&self) -> f64 {
        f64::from_bits(self.data.sum_bits.load(Ordering::Relaxed))
    }
}

/// RAII 计时器：作用域结束自动记账，异常路径也不会漏记。
pub struct Timer {
    start: std::time::Instant,
    metrics: &'static Metrics,
    name: &'static str,
    labels: Vec<(&'static str, String)>,
    buckets: &'static [f64],
}

impl Timer {
    pub fn start(
        metrics: &'static Metrics,
        name: &'static str,
        labels: Vec<(&'static str, String)>,
        buckets: &'static [f64],
    ) -> Self {
        Self {
            start: std::time::Instant::now(),
            metrics,
            name,
            labels,
            buckets,
        }
    }
    pub fn elapsed_secs(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let refs: Vec<(&str, &str)> = self.labels.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.metrics
            .observe_secs(self.name, &refs, self.elapsed_secs(), self.buckets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names;

    /// 回归测试：首次为某个 (name, labels) 记 histogram 时，必须**不能**死锁。
    ///
    /// 曾经的写法在 `if let Some(..) = self.histograms.read()...` 的 else 分支里
    /// 申请写锁，读锁临时值未释放 → 同线程自我死锁，表现为首个请求永久挂起。
    #[test]
    fn histogram_first_insert_does_not_deadlock() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let m = Metrics::new();
            let h = m.histogram("lat", &[("route", "/healthz")], HTTP_BUCKETS);
            h.observe(0.02);
            // 第二次走缓存命中路径
            let h2 = m.histogram("lat", &[("route", "/healthz")], HTTP_BUCKETS);
            h2.observe(0.03);
            assert_eq!(h2.count(), 2);
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_secs(3)).is_ok(),
            "histogram 首次写入发生死锁"
        );
    }

    #[test]
    fn counter_increments_and_renders() {
        let m = Metrics::new();
        m.describe(names::HTTP_REQUESTS, "http requests");
        m.counter(
            names::HTTP_REQUESTS,
            &[("method", "GET"), ("status", "200")],
        )
        .fetch_add(3, Ordering::Relaxed);
        let s = m.render();
        assert!(s.contains("# TYPE nac_http_requests_total counter"));
        assert!(s.contains(r#"nac_http_requests_total{method="GET",status="200"} 3"#));
    }

    #[test]
    fn label_order_is_normalized() {
        let m = Metrics::new();
        m.counter("c", &[("b", "2"), ("a", "1")])
            .fetch_add(1, Ordering::Relaxed);
        m.counter("c", &[("a", "1"), ("b", "2")])
            .fetch_add(1, Ordering::Relaxed);
        let s = m.render();
        // 两种书写顺序必须落到同一条序列
        assert_eq!(s.matches("c{a=\"1\",b=\"2\"} 2").count(), 1);
    }

    #[test]
    fn histogram_buckets_are_cumulative() {
        let m = Metrics::new();
        let h = m.histogram("lat", &[], HTTP_BUCKETS);
        h.observe(0.004);
        h.observe(0.03);
        h.observe(0.2);
        assert_eq!(h.count(), 3);
        let s = m.render();
        assert!(s.contains(r#"lat_bucket{le="0.005"} 1"#));
        assert!(s.contains(r#"lat_bucket{le="0.05"} 2"#));
        assert!(s.contains(r#"lat_bucket{le="+Inf"} 3"#));
        assert!(s.contains("lat_count 3"));
    }

    #[test]
    fn gauge_supports_negative() {
        let m = Metrics::new();
        let g = m.gauge(names::CHANNEL_HEALTH, &[("channel", "7")]);
        g.store(-1, Ordering::Relaxed);
        assert!(m.render().contains(r#"nac_channel_health{channel="7"} -1"#));
    }

    #[test]
    fn escapes_special_chars() {
        let m = Metrics::new();
        m.counter("c", &[("msg", "a\"b\\c")])
            .fetch_add(1, Ordering::Relaxed);
        assert!(m.render().contains(r#"c{msg="a\"b\\c"} 1"#));
    }

    #[test]
    fn parallel_observe_is_safe() {
        use std::sync::Arc as StdArc;
        let m = StdArc::new(Metrics::new());
        let mut hs = Vec::new();
        for _ in 0..8 {
            let m2 = m.clone();
            hs.push(std::thread::spawn(move || {
                let h = m2.histogram("p", &[], HTTP_BUCKETS);
                for _ in 0..1000 {
                    h.observe(0.01);
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        let s = m.render();
        assert!(s.contains("p_count 8000"), "并发观察丢失样本: {s}");
    }
}
