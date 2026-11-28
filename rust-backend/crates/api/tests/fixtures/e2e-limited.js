/**
 * 受限插件（只有 api:system + kv:store）的越权自检：
 * 公开端点放行、管理端点被宿主拒绝 —— 两条都算「通过」。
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

plugin.onRequest = function (method) {
  if (method !== 'selftest') return { unknown_method: method };
  steps = [];

  // 有权限的命名空间：正常工作
  step('system.status_allowed', function () {
    var r = host.system.status();
    if (!r.ok) throw new Error('公开端点应放行，实际 ' + r.status);
  });
  step('kv.allowed', function () {
    host.kv.set('probe', '1');
    if (host.kv.get('probe') !== '1') throw new Error('kv 应放行');
    host.kv.del('probe');
  });

  // 没权限的命名空间：宿主必须拒绝（抛异常且报权限名）
  function expect_denied(name, fn) {
    var denied = false;
    var msg = '';
    try { fn(); } catch (e) { denied = true; msg = String(e); }
    if (!denied) throw new Error(name + ' 应被拒绝，却被放行了');
    if (msg.indexOf('权限') < 0 && msg.indexOf('permission') < 0)
      throw new Error(name + ' 的拒绝信息应说明缺权限: ' + msg);
  }
  step('users.denied', function () { expect_denied('users.list', function () { host.users.list({}); }); });
  step('channels.denied', function () { expect_denied('channels.list', function () { host.channels.list({}); }); });
  step('tokens.denied', function () { expect_denied('tokens.list', function () { host.tokens.list({}); }); });
  step('logs.denied', function () { expect_denied('logs.list', function () { host.logs.list({}); }); });
  step('options.denied', function () { expect_denied('options.list', function () { host.options.list({}); }); });
  step('redemption.denied', function () { expect_denied('redemption.create', function () { host.redemption.create({ name: 'x', count: 1, quota: 1 }); }); });
  step('users.remove_denied', function () { expect_denied('users.remove', function () { host.users.remove(999); }); });
  // 通用桥打任意端点也需要总开关
  step('api.request_denied', function () {
    expect_denied('api.request', function () { host.api.request({ path: '/api/user' }); });
  });

  return steps;
};
