/**
 * 示例插件入口。
 *
 * v1 契约：必须定义 `plugin.onHook(hook, ctx)`，同步返回。
 * 返回值：
 *   null / 不返回        → 不干预，宿主按原样继续
 *   { action: 'skip' }   → 跳过（与不干预等效，但会记一条统计）
 *   { action: 'replace', payload: {...} } → 用 payload 替换上下文 data
 *   { action: 'reject', message: '...', status: 403 } → 直接拒绝，不上游
 *
 * 可用的 host API 见 docs/plugin-development.md（db / kv / http / config / log / ui）。
 */

let hits = 0

plugin.meta = {
  name: '用量速览',
  version: '1.0.0',
}

plugin.onHook = function (hook, ctx) {
  if (hook === 'request.ingress') {
    hits += 1
    // 插件自己的 KV：宿主会加 `plugin_kv.hello-dashboard.` 前缀，
    // 不同插件之间不会撞 key。
    host.kv.set('last_seen', String(Date.now()))
    host.kv.set('hits', String(hits))
    host.log('debug', '入站请求 #' + hits + ' ' + (ctx && ctx.path ? ctx.path : ''))
    return null
  }

  // 演示「改写模型名」：把别名映射到真实模型。
  // 真正业务里应从 host.config 读映射表，这里写死只为演示形状。
  if (hook === 'request.model_map') {
    const alias = { 'fast': 'gpt-4o-mini', 'smart': 'gpt-4o' }
    const target = alias[ctx.model]
    if (target) {
      return { action: 'replace', payload: { model: target } }
    }
    return null
  }

  return null
}

/**
 * 插件自己的后端入口：UI 通过 `napi.request(method, payload)` 调到这里。
 *
 * 宿主负责鉴权并把当前用户塞进 `ctx.user`，插件只管处理业务。
 * 返回的值会被 JSON 序列化后原样回给 iframe。
 */
plugin.onRequest = function (method, ctx) {
  const payload = (ctx && ctx.payload) || {}
  const user = (ctx && ctx.user) || {}

  if (method === 'stats') {
    return {
      hits: Number(host.kv.get('hits') || 0),
      last_seen: host.kv.get('last_seen') || null,
      greeting: host.kv.get('greeting') || '你好',
      viewer: user.username || 'anonymous',
    }
  }

  if (method === 'getSetting') {
    return { value: host.kv.get(payload.key) || '' }
  }

  if (method === 'saveSetting') {
    if (!payload.key) throw new Error('缺少 key')
    host.kv.set(payload.key, String(payload.value || ''))
    host.log('info', '设置已更新: ' + payload.key)
    return { ok: true }
  }

  throw new Error('未知方法: ' + method)
}
