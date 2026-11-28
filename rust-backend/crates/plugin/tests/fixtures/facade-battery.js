/**
 * facade 契约测试电池（由 crates/plugin/tests/facade_contract.rs 驱动）。
 *
 * `probes` 的顺序与 Rust 侧 expected_contract() 一一对应：
 * 加函数时两边必须同步，否则测试数量断言会红。
 */
var probe_names = [
  'system.status', 'system.notice', 'system.about', 'system.setup',
  'system.uptime', 'system.pricing', 'system.rankings', 'system.errorCodes',
  'system.oauthProviders', 'system.sendVerification',
  'auth.login', 'auth.register', 'auth.logout', 'auth.refresh', 'auth.self',
  'auth.updateSelf', 'auth.changePassword', 'auth.issueAccessToken',
  'users.list', 'users.update', 'users.remove', 'users.setStatus',
  'users.adjustQuota', 'users.sessions', 'users.revokeSession',
  'users.revokeOtherSessions', 'users.accessTokens',
  'topup.list', 'topup.complete', 'topup.records', 'topup.info', 'topup.redeem',
  'channels.list', 'channels.create', 'channels.update', 'channels.remove',
  'channels.setStatus', 'channels.test', 'channels.health', 'channels.ops',
  'channels.modelsEnabled', 'channels.defaultBaseUrls',
  'tokens.list', 'tokens.create', 'tokens.update', 'tokens.remove', 'tokens.batchRemove',
  'logs.list', 'logs.stat', 'logs.detail', 'logs.export', 'logs.self', 'logs.selfStat',
  'redemption.list', 'redemption.create', 'redemption.void',
  'groups.all', 'groups.available', 'groups.upsert', 'groups.remove',
  'models.list', 'models.upsert', 'models.remove', 'models.pricing',
  'options.list', 'options.update',
  'data.all', 'data.self',
  'plugin.list', 'plugin.rescan',
  'api.request'
];

var probes = {
  'system.status': function () { return host.system.status(); },
  'system.notice': function () { return host.system.notice(); },
  'system.about': function () { return host.system.about(); },
  'system.setup': function () { return host.system.setup(); },
  'system.uptime': function () { return host.system.uptime(); },
  'system.pricing': function () { return host.system.pricing(); },
  'system.rankings': function () { return host.system.rankings(); },
  'system.errorCodes': function () { return host.system.errorCodes(); },
  'system.oauthProviders': function () { return host.system.oauthProviders(); },
  'system.sendVerification': function () { return host.system.sendVerification('user@example.com'); },
  'auth.login': function () { return host.auth.login('alice', 'secret'); },
  'auth.register': function () { return host.auth.register({ username: 'bob', password: 'Passw0rd!' }); },
  'auth.logout': function () { return host.auth.logout(); },
  'auth.refresh': function () { return host.auth.refresh(); },
  'auth.self': function () { return host.auth.self(); },
  'auth.updateSelf': function () { return host.auth.updateSelf({ display_name: 'Bob' }); },
  'auth.changePassword': function () { return host.auth.changePassword({ old_password: 'a', new_password: 'b' }); },
  'auth.issueAccessToken': function () { return host.auth.issueAccessToken({ name: 'plugin' }); },
  'users.list': function () { return host.users.list({ page: 1, kw: 'a b' }); },
  'users.update': function () { return host.users.update({ id: 42, display_name: 'X' }); },
  'users.remove': function () { return host.users.remove(42); },
  'users.setStatus': function () { return host.users.setStatus(42, 2); },
  'users.adjustQuota': function () { return host.users.adjustQuota(42, 500000); },
  'users.sessions': function () { return host.users.sessions(); },
  'users.revokeSession': function () { return host.users.revokeSession('abc'); },
  'users.revokeOtherSessions': function () { return host.users.revokeOtherSessions(); },
  'users.accessTokens': function () { return host.users.accessTokens(); },
  'topup.list': function () { return host.topup.list({ page: 1 }); },
  'topup.complete': function () { return host.topup.complete({ id: 3 }); },
  'topup.records': function () { return host.topup.records({ page: 1 }); },
  'topup.info': function () { return host.topup.info(); },
  'topup.redeem': function () { return host.topup.redeem('ABCD-1234'); },
  'channels.list': function () { return host.channels.list({ page: 1 }); },
  'channels.create': function () { return host.channels.create({ name: 'c1', type: 1, key: 'sk-x' }); },
  'channels.update': function () { return host.channels.update({ id: 7, name: 'c1b' }); },
  'channels.remove': function () { return host.channels.remove(7); },
  'channels.setStatus': function () { return host.channels.setStatus(7, 2); },
  'channels.test': function () { return host.channels.test(7, 'gpt-4o'); },
  'channels.health': function () { return host.channels.health(); },
  'channels.ops': function () { return host.channels.ops(); },
  'channels.modelsEnabled': function () { return host.channels.modelsEnabled(); },
  'channels.defaultBaseUrls': function () { return host.channels.defaultBaseUrls(); },
  'tokens.list': function () { return host.tokens.list({ page: 1 }); },
  'tokens.create': function () { return host.tokens.create({ name: 't1', unlimited_quota: true }); },
  'tokens.update': function () { return host.tokens.update({ id: 9, name: 't1b' }); },
  'tokens.remove': function () { return host.tokens.remove(9); },
  'tokens.batchRemove': function () { return host.tokens.batchRemove([9, 10]); },
  'logs.list': function () { return host.logs.list({ page: 1 }); },
  'logs.stat': function () { return host.logs.stat({ start_timestamp: 0 }); },
  'logs.detail': function () { return host.logs.detail(15); },
  'logs.export': function () { return host.logs.export({ page: 1 }); },
  'logs.self': function () { return host.logs.self({ page: 1 }); },
  'logs.selfStat': function () { return host.logs.selfStat(); },
  'redemption.list': function () { return host.redemption.list({ page: 1 }); },
  'redemption.create': function () { return host.redemption.create({ name: 'r1', count: 1, quota: 100 }); },
  'redemption.void': function () { return host.redemption.void([3, 4]); },
  'groups.all': function () { return host.groups.all(); },
  'groups.available': function () { return host.groups.available(); },
  'groups.upsert': function () { return host.groups.upsert({ name: 'vip', ratio: 1.2 }); },
  'groups.remove': function () { return host.groups.remove('vip'); },
  'models.list': function () { return host.models.list(); },
  'models.upsert': function () { return host.models.upsert({ name: 'gpt-4o', ratio: 2.5 }); },
  'models.remove': function () { return host.models.remove('gpt-4o'); },
  'models.pricing': function () { return host.models.pricing(); },
  'options.list': function () { return host.options.list(); },
  'options.update': function () { return host.options.update({ site_name: 'x' }); },
  'data.all': function () { return host.data.all({ start_timestamp: 0 }); },
  'data.self': function () { return host.data.self({ start_timestamp: 0 }); },
  'plugin.list': function () { return host.plugin.list(); },
  'plugin.rescan': function () { return host.plugin.rescan(); },
  'api.request': function () { return host.api.request({ method: 'GET', path: '/api/status' }); }
};

function run_probe(name) {
  try {
    var r = probes[name]();
    return { name: name, threw: false, status: r.status, ok: r.ok, data: r.data };
  } catch (e) {
    return { name: name, threw: true, error: String(e) };
  }
}

plugin.onRequest = function (method, payload) {
  if (method === 'battery') {
    var out = [];
    for (var i = 0; i < probe_names.length; i++) {
      out.push(run_probe(probe_names[i]));
    }
    return out;
  }
  if (method === 'probe_one') {
    return run_probe((payload || {}).name || 'system.status');
  }
  if (method === 'kv_roundtrip') {
    var o = {};
    o.set = host.kv.set('cache/one', 'v1');
    o.set2 = host.kv.set('cache/two', 'v2');
    o.set3 = host.kv.set('other', 'x');
    o.get = host.kv.get('cache/one');
    o.get_missing = host.kv.get('cache/nope');
    o.list = host.kv.list('cache/');
    o.del = host.kv.del('cache/one');
    o.list_after = host.kv.list('cache/');
    return o;
  }
  if (method === 'config_probe') {
    return {
      site_name: host.config.get('site_name'),
      missing: host.config.get('no_such_key')
    };
  }
  return { unknown_method: method };
};
