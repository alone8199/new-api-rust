/**
 * 全权限插件的端到端自检：对真实服务器跑一轮业务增删改查。
 * 每步返回 {name, ok, detail}，Rust 测试断言全部 ok。
 */
var steps = [];
function step(name, fn) {
  try {
    var detail = fn();
    steps.push({ name: name, ok: true, detail: detail === undefined ? null : detail });
  } catch (e) {
    steps.push({ name: name, ok: false, detail: String(e) });
  }
}
function assert(cond, msg) { if (!cond) throw new Error(msg); }

var uname = 'plug' + String(Date.now()).slice(-8);
var upass = 'Plug#12345';

plugin.onRequest = function (method) {
  if (method !== 'selftest') return { unknown_method: method };
  steps = [];

  step('system.status', function () {
    var r = host.system.status();
    assert(r.ok, 'status 非 2xx: ' + r.status);
    assert(r.data && r.data.success === true, 'status 应为标准成功形状');
  });

  step('auth.register', function () {
    var r = host.auth.register({ username: uname, password: upass });
    assert(r.ok, '注册失败: ' + JSON.stringify(r.data || r.body).slice(0, 200));
  });

  step('auth.login', function () {
    var r = host.auth.login(uname, upass);
    assert(r.ok, '登录失败: ' + r.status);
    assert(r.data && r.data.data && r.data.data.access_token, '登录响应应含 access_token');
  });

  var uid = 0;
  step('users.list_find', function () {
    var r = host.users.list({ page: 1, page_size: 50 });
    assert(r.ok, '用户清单失败: ' + r.status);
    var items = (r.data && r.data.data && r.data.data.items) || [];
    for (var i = 0; i < items.length; i++) {
      if (items[i].username === uname) { uid = items[i].id; break; }
    }
    assert(uid > 0, '刚注册的用户应出现在清单里');
  });

  step('users.adjustQuota', function () {
    var r = host.users.adjustQuota(uid, 5000);
    assert(r.ok, '调额度失败: ' + r.status);
  });

  step('users.setStatus', function () {
    var r = host.users.setStatus(uid, 2);
    assert(r.ok, '封禁失败: ' + r.status);
    var r2 = host.users.setStatus(uid, 1);
    assert(r2.ok, '解封失败: ' + r2.status);
  });

  var tid = 0;
  step('tokens.create', function () {
    var r = host.tokens.create({ name: 'e2e-token', unlimited_quota: true });
    assert(r.ok, '建令牌失败: ' + JSON.stringify(r.data || r.body).slice(0, 200));
    assert(r.data && r.data.data && r.data.data.key, '令牌响应应含明文 key');
    tid = r.data.data.id;
  });
  step('tokens.list', function () {
    var r = host.tokens.list({ page: 1, page_size: 20 });
    assert(r.ok && r.data && r.data.data && r.data.data.items && r.data.data.items.length >= 1, '令牌清单应有记录');
  });
  step('tokens.remove', function () {
    var r = host.tokens.remove(tid);
    assert(r.ok, '删令牌失败: ' + r.status);
  });

  step('redemption.create', function () {
    var r = host.redemption.create({ name: 'e2e-redemption', count: 2, quota: 1000 });
    assert(r.ok, '生成兑换码失败: ' + JSON.stringify(r.data || r.body).slice(0, 200));
    assert(r.data && r.data.data && r.data.data.keys && r.data.data.keys.length === 2,
      '应返回 2 个兑换码 key');
  });
  step('redemption.list', function () {
    var r = host.redemption.list({ page: 1, page_size: 20 });
    assert(r.ok, '兑换码清单失败: ' + r.status);
  });

  var cid = 0;
  step('channels.create', function () {
    var r = host.channels.create({
      name: 'e2e-channel', type: 1, key: 'sk-e2e-dummy',
      models: 'gpt-4o', group: 'default'
    });
    assert(r.ok, '建渠道失败: ' + JSON.stringify(r.data || r.body).slice(0, 200));
    assert(r.data && r.data.data && r.data.data.id, '渠道响应应含 id');
    cid = r.data.data.id;
  });
  step('channels.list', function () {
    var r = host.channels.list({ page: 1, page_size: 20 });
    assert(r.ok, '渠道清单失败: ' + r.status);
  });
  step('channels.remove', function () {
    var r = host.channels.remove(cid);
    assert(r.ok, '删渠道失败: ' + r.status);
  });

  step('groups.all', function () {
    var r = host.groups.all();
    assert(r.ok, '分组清单失败: ' + r.status);
  });
  step('groups.available', function () {
    var r = host.groups.available();
    assert(r.ok, '可用分组失败: ' + r.status);
  });
  step('models.list', function () {
    var r = host.models.list();
    assert(r.ok, '模型清单失败: ' + r.status);
  });
  step('options.list', function () {
    var r = host.options.list();
    assert(r.ok, '设置清单失败: ' + r.status);
  });
  step('data.all', function () {
    var r = host.data.all();
    assert(r.ok, '全站统计失败: ' + r.status);
  });
  step('data.self', function () {
    var r = host.data.self();
    assert(r.ok, '个人统计失败: ' + r.status);
  });
  step('logs.self', function () {
    var r = host.logs.self({ page: 1, page_size: 10 });
    assert(r.ok, '个人日志失败: ' + r.status);
  });
  step('topup.info', function () {
    var r = host.topup.info();
    assert(r.ok, '充值信息失败: ' + r.status);
  });
  step('users.remove', function () {
    var r = host.users.remove(uid);
    assert(r.ok, '删用户失败: ' + r.status);
  });

  step('kv.roundtrip', function () {
    assert(host.kv.set('e2e/k', 'v1'), 'kv.set 失败');
    assert(host.kv.get('e2e/k') === 'v1', 'kv.get 读回失败');
    var keys = host.kv.list('e2e/');
    var found = false;
    for (var i = 0; i < keys.length; i++) { if (keys[i] === 'e2e/k') found = true; }
    assert(found, 'kv.list 应包含 e2e/k');
    assert(host.kv.del('e2e/k'), 'kv.del 失败');
    assert(host.kv.get('e2e/k') == null, '删除后不应读到');
  });

  return steps;
};
