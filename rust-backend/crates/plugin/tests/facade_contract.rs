//! `host.*` 门面契约测试：mock 桥 + 真实 QuickJS 运行时，表驱动跑遍
//! 全部命名空间函数，断言每个函数打出的 method / path / body。
//!
//! 这里测的是「插件作者的契约」：facade 里任何一个函数改了端点或参数，
//! 本测试都会红 —— 防止文档、前端与运行时三处漂移。
//! 权限映射的静态规则在 `manager.rs` 单测里，端到端行为在
//! `crates/api/tests/plugin_api.rs`（真实服务器 + 真实处理器）里。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use nac_plugin::manifest::{Manifest, Permission};
use nac_plugin::runtime::{HostBridge, HttpRequest, HttpResponse, PluginInstance};
use serde_json::{json, Value};

// ---------------------------------------------------------------- mock 桥

struct MockBridge {
    /// 依次记录 (method, path, body) —— 顺序断言 + 回放断言都用它。
    calls: Mutex<Vec<(String, String, String)>>,
    kv: Mutex<HashMap<String, String>>,
    /// 特例响应：path 前缀 → (status, body)。未命中走默认回声。
    responses: Mutex<HashMap<String, (u16, String)>>,
    /// 置位后 `api_call` 一律失败，用于测 JS 侧错误传播。
    fail_api: AtomicBool,
}

impl MockBridge {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            kv: Mutex::new(HashMap::new()),
            responses: Mutex::new(HashMap::new()),
            fail_api: AtomicBool::new(false),
        }
    }

    fn api_calls(&self) -> Vec<(String, String, String)> {
        self.calls.lock().clone()
    }

    fn stub(&self, path_prefix: &str, status: u16, body: &str) {
        self.responses
            .lock()
            .insert(path_prefix.to_string(), (status, body.to_string()));
    }
}

fn echo_body(method: &str, path: &str, body: &str) -> String {
    json!({ "method": method, "path": path, "body_raw": body }).to_string()
}

impl HostBridge for MockBridge {
    fn log(&self, _level: &str, _message: &str) {}

    fn config_get(&self, key: &str) -> Option<String> {
        if key == "site_name" {
            Some("nac-test".into())
        } else {
            None
        }
    }

    fn kv_get(&self, key: &str) -> Option<String> {
        self.kv.lock().get(key).cloned()
    }

    fn kv_set(&self, key: &str, value: &str) -> Result<(), String> {
        self.kv
            .lock()
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn kv_del(&self, key: &str) -> Result<(), String> {
        self.kv.lock().remove(key);
        Ok(())
    }

    fn kv_keys(&self, prefix: &str) -> Vec<String> {
        self.kv
            .lock()
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect()
    }

    fn http_request(&self, _req: &HttpRequest) -> Result<HttpResponse, String> {
        Err("本测试不出网".into())
    }

    fn db_query(&self, _sql: &str, _params: &[String]) -> Result<String, String> {
        Err("本测试不查库".into())
    }

    fn api_call(&self, method: &str, path: &str, body: &str) -> Result<String, String> {
        if self.fail_api.load(Ordering::SeqCst) {
            return Err("桥级故障模拟".into());
        }
        let path_only = path.split('?').next().unwrap_or(path);
        let resp = self
            .responses
            .lock()
            .iter()
            .find(|(prefix, _)| path_only.starts_with(prefix.as_str()))
            .map(|(_, v)| v.clone());
        self.calls
            .lock()
            .push((method.to_string(), path.to_string(), body.to_string()));
        let (status, body_out) = resp.unwrap_or((200, echo_body(method, path, body)));
        Ok(json!({ "status": status, "body": body_out }).to_string())
    }

    fn ui_register(&self, _spec: &Value) -> Result<(), String> {
        Ok(())
    }
}

// ---------------------------------------------------------------- 装载辅助

/// 全权限清单 —— facade 测试插件需要能打所有命名空间。
const ALL_PERMISSIONS: &[&str] = &[
    "net:http",
    "kv:store",
    "db:read",
    "db:write",
    "secrets:read",
    "log:write",
    "metrics:write",
    "ui:inject",
    "admin:api",
    "api:auth",
    "api:users",
    "api:topup",
    "api:channels",
    "api:tokens",
    "api:logs",
    "api:redemption",
    "api:groups",
    "api:models",
    "api:options",
    "api:data",
    "api:system",
    "cron",
    "worker",
];

fn write_plugin(dir: &PathBuf, entrypoint: &str, permissions: &[&str]) -> Manifest {
    std::fs::create_dir_all(dir).unwrap();
    let perms = permissions
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let toml_text = format!(
        "id = \"facade-test\"\n\
         name = \"门面测试\"\n\
         version = \"1.0.0\"\n\
         api_version = \"1\"\n\
         permissions = [{perms}]\n\
         entrypoint = \"{entrypoint}\"\n"
    );
    std::fs::write(dir.join("plugin.toml"), toml_text).unwrap();
    Manifest::parse(&std::fs::read_to_string(dir.join("plugin.toml")).unwrap()).unwrap()
}

fn load_instance(
    dir: &PathBuf,
    entrypoint: &str,
    permissions: &[&str],
    bridge: Arc<MockBridge>,
) -> PluginInstance {
    let manifest = write_plugin(dir, entrypoint, permissions);
    std::fs::write(
        dir.join(entrypoint),
        include_str!("fixtures/facade-battery.js"),
    )
    .unwrap();
    PluginInstance::load(manifest, dir.clone(), bridge, Duration::from_secs(5)).unwrap()
}

/// 期望契约表：探针名 → (method, path)。与 `facade-battery.js` 一一对应。
fn expected_contract() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("system.status", "GET", "/api/status"),
        ("system.notice", "GET", "/api/notice"),
        ("system.about", "GET", "/api/about"),
        ("system.setup", "GET", "/api/setup"),
        ("system.uptime", "GET", "/api/uptime/status"),
        ("system.pricing", "GET", "/api/pricing"),
        ("system.rankings", "GET", "/api/rankings"),
        ("system.errorCodes", "GET", "/api/error_codes"),
        ("system.oauthProviders", "GET", "/api/oauth/providers"),
        ("system.sendVerification", "POST", "/api/verification"),
        ("auth.login", "POST", "/api/user/login"),
        ("auth.register", "POST", "/api/user/register"),
        ("auth.logout", "POST", "/api/user/logout"),
        ("auth.refresh", "POST", "/api/user/auth/refresh"),
        ("auth.self", "GET", "/api/user/self"),
        ("auth.updateSelf", "PUT", "/api/user/self"),
        ("auth.changePassword", "PUT", "/api/user/password"),
        ("auth.issueAccessToken", "POST", "/api/user/token"),
        ("users.list", "GET", "/api/user"),
        ("users.update", "PUT", "/api/user"),
        ("users.remove", "DELETE", "/api/user/42"),
        ("users.setStatus", "POST", "/api/user/status"),
        ("users.adjustQuota", "POST", "/api/user/quota"),
        ("users.sessions", "GET", "/api/user/sessions"),
        ("users.revokeSession", "DELETE", "/api/user/sessions/abc"),
        ("users.revokeOtherSessions", "POST", "/api/user/sessions/revoke-others"),
        ("users.accessTokens", "GET", "/api/user/access_tokens"),
        ("topup.list", "GET", "/api/topup"),
        ("topup.complete", "POST", "/api/topup/complete"),
        ("topup.records", "GET", "/api/user/topup/records"),
        ("topup.info", "GET", "/api/user/topup/info"),
        ("topup.redeem", "POST", "/api/user/topup"),
        ("channels.list", "GET", "/api/channel"),
        ("channels.create", "POST", "/api/channel"),
        ("channels.update", "PUT", "/api/channel"),
        ("channels.remove", "DELETE", "/api/channel/7"),
        ("channels.setStatus", "POST", "/api/channel/7/status"),
        ("channels.test", "POST", "/api/channel/7/test"),
        ("channels.health", "GET", "/api/channel/health"),
        ("channels.ops", "GET", "/api/channel/ops"),
        ("channels.modelsEnabled", "GET", "/api/channel/models_enabled"),
        ("channels.defaultBaseUrls", "GET", "/api/channel/default_base_urls"),
        ("tokens.list", "GET", "/api/token"),
        ("tokens.create", "POST", "/api/token"),
        ("tokens.update", "PUT", "/api/token"),
        ("tokens.remove", "DELETE", "/api/token/9"),
        ("tokens.batchRemove", "POST", "/api/token/batch"),
        ("logs.list", "GET", "/api/log"),
        ("logs.stat", "GET", "/api/log/stat"),
        ("logs.detail", "GET", "/api/log/15"),
        ("logs.export", "GET", "/api/log/export"),
        ("logs.self", "GET", "/api/log/self"),
        ("logs.selfStat", "GET", "/api/log/self/stat"),
        ("redemption.list", "GET", "/api/redemption"),
        ("redemption.create", "POST", "/api/redemption"),
        ("redemption.void", "POST", "/api/redemption/void"),
        ("groups.all", "GET", "/api/group/all"),
        ("groups.available", "GET", "/api/group"),
        ("groups.upsert", "PUT", "/api/group"),
        ("groups.remove", "DELETE", "/api/group/vip"),
        ("models.list", "GET", "/api/models"),
        ("models.upsert", "PUT", "/api/model"),
        ("models.remove", "DELETE", "/api/model/gpt-4o"),
        ("models.pricing", "GET", "/api/pricing"),
        ("options.list", "GET", "/api/option"),
        ("options.update", "PUT", "/api/option"),
        ("data.all", "GET", "/api/data"),
        ("data.self", "GET", "/api/data/self"),
        ("plugin.list", "GET", "/api/plugin"),
        ("plugin.rescan", "POST", "/api/plugin/rescan"),
        ("api.request", "GET", "/api/status"),
    ]
}

// ---------------------------------------------------------------- 测试

#[test]
fn every_facade_function_hits_its_endpoint() {
    let bridge = Arc::new(MockBridge::new());
    let dir = std::env::temp_dir().join(format!("nac-facade-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());

    let raw = inst
        .request("battery", "{}", Duration::from_secs(10))
        .expect("battery 执行失败");
    let results: Vec<Value> = serde_json::from_str(&raw).unwrap();

    let expected = expected_contract();
    assert_eq!(
        results.len(),
        expected.len(),
        "探针数量与契约表不一致：JS 侧加了函数要同步契约表"
    );

    for (res, (name, method, path)) in results.iter().zip(expected.iter()) {
        assert_eq!(res["name"], *name, "探针顺序错位");
        assert_eq!(res["threw"], false, "探针 {name} 抛错: {res}");
        assert_eq!(res["status"], 200, "探针 {name} 状态不对: {res}");
        let data = &res["data"];
        assert_eq!(
            data["method"], *method,
            "{name} 打出的 HTTP 方法不对（期望 {method}，实际 {}）",
            data["method"]
        );
        let actual_path = data["path"].as_str().unwrap_or_default();
        // 统一剥离查询串后比对路径；查询串的编码由 query_params 测试单独覆盖
        let actual_base = actual_path.split('?').next().unwrap_or_default();
        assert_eq!(actual_base, *path, "{name} 打的端点不对");
    }

    // 回放：宿主桥确实收到了全部调用
    assert_eq!(bridge.api_calls().len(), expected.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn query_params_are_url_encoded() {
    let bridge = Arc::new(MockBridge::new());
    let dir = std::env::temp_dir().join(format!("nac-facade-qs-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    inst.request("battery", "{}", Duration::from_secs(10)).unwrap();

    let calls = bridge.api_calls();
    let (_, path, _) = calls
        .iter()
        .find(|(_, p, _)| p.starts_with("/api/user?"))
        .expect("users.list 带查询串的调用");
    assert!(path.contains("page=1"), "缺少 page: {path}");
    assert!(path.contains("kw=a%20b"), "空格应编码为 %20: {path}");
    assert!(!path.contains(' '), "原始空格不能出现在查询串里: {path}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn request_bodies_carry_payloads() {
    let bridge = Arc::new(MockBridge::new());
    let dir = std::env::temp_dir().join(format!("nac-facade-body-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    inst.request("battery", "{}", Duration::from_secs(10)).unwrap();
    let calls = bridge.api_calls();

    // 登录请求体带用户名密码
    let (_, _, body) = calls
        .iter()
        .find(|(m, p, _)| *m == "POST" && p == "/api/user/login")
        .expect("login 调用");
    let b: Value = serde_json::from_str(body).unwrap();
    assert_eq!(b["username"], "alice");
    assert_eq!(b["password"], "secret");

    // 渠道状态请求体带 id + status
    let (_, _, body) = calls
        .iter()
        .find(|(m, p, _)| p == "/api/channel/7/status")
        .expect("channel status 调用");
    let b: Value = serde_json::from_str(body).unwrap();
    assert_eq!(b["id"], 7);
    assert_eq!(b["status"], 2);

    // 用户额度请求体是 delta 语义
    let (_, _, body) = calls
        .iter()
        .find(|(m, p, _)| p == "/api/user/quota")
        .expect("quota 调用");
    let b: Value = serde_json::from_str(body).unwrap();
    assert_eq!(b["id"], 42);
    assert_eq!(b["delta"], 500_000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_2xx_status_is_returned_not_thrown() {
    let bridge = Arc::new(MockBridge::new());
    bridge.stub("/api/status", 503, "{\"success\":false}");
    let dir = std::env::temp_dir().join(format!("nac-facade-5xx-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    let raw = inst
        .request("probe_one", "{\"name\":\"system.status\"}", Duration::from_secs(10))
        .unwrap();
    let r: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(r["threw"], false, "非 2xx 不该抛异常");
    assert_eq!(r["status"], 503);
    assert_eq!(r["ok"], false);
    assert_eq!(r["data"]["success"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bridge_errors_are_surfaced_as_exceptions() {
    let bridge = Arc::new(MockBridge::new());
    bridge.fail_api.store(true, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nac-facade-err-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    let raw = inst
        .request("probe_one", "{\"name\":\"system.status\"}", Duration::from_secs(10))
        .unwrap();
    let r: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(r["threw"], true, "桥级错误必须抛异常，不能吞掉");
    assert!(
        r["error"].as_str().unwrap_or_default().contains("桥级故障"),
        "错误信息要能定位原因: {r}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kv_namespace_roundtrip_and_listing() {
    let bridge = Arc::new(MockBridge::new());
    let dir = std::env::temp_dir().join(format!("nac-facade-kv-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    let raw = inst
        .request("kv_roundtrip", "{}", Duration::from_secs(10))
        .unwrap();
    let r: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(r["set"], true);
    assert_eq!(r["get"], "v1");
    assert_eq!(r["get_missing"], Value::Null);
    // list 应只返回该前缀下的键
    let keys: Vec<&str> = r["list"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
    assert!(keys.contains(&"cache/one"), "list 缺少 cache/one: {keys:?}");
    assert!(keys.contains(&"cache/two"));
    assert!(!keys.contains(&"other"), "list 不应包含其它前缀的键");
    assert_eq!(r["del"], true);
    let keys_after: Vec<&str> = r["list_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert!(!keys_after.contains(&"cache/one"), "删除后不应再枚举到");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn config_get_reads_host_settings() {
    let bridge = Arc::new(MockBridge::new());
    let dir = std::env::temp_dir().join(format!("nac-facade-cfg-{}", std::process::id()));
    let inst = load_instance(&dir, "plugin.js", ALL_PERMISSIONS, bridge.clone());
    let raw = inst
        .request("config_probe", "{}", Duration::from_secs(10))
        .unwrap();
    let r: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(r["site_name"], "nac-test");
    assert_eq!(r["missing"], Value::Null);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_with_scoped_api_permissions_parses() {
    let dir = std::env::temp_dir().join(format!("nac-facade-scope-{}", std::process::id()));
    // 只申请两个细粒度权限：清单必须接受，且都能从字符串解析回来
    let manifest = write_plugin(
        &dir,
        "plugin.js",
        &["api:logs", "api:system", "kv:store"],
    );
    let perms = manifest.permission_enums();
    assert!(perms.contains(&Permission::ApiLogs));
    assert!(perms.contains(&Permission::ApiSystem));
    assert!(perms.contains(&Permission::KvStore));
    assert_eq!(perms.len(), 3);
    // 细粒度管理权限按高危处理，api:system（只读公开端点）不算
    let dangerous = manifest.dangerous_permissions();
    assert!(dangerous.contains(&Permission::ApiLogs));
    assert!(!dangerous.contains(&Permission::ApiSystem));
    let _ = std::fs::remove_dir_all(&dir);
}
