/**
 * 内容护栏（content-guard）插件入口。
 *
 * 接入点：request.body_rewrite
 *   ctx.data = { path, model, body }   body 是整个请求体的 JSON 字符串。
 *   返回 { action:'replace', payload:{ path, model, body:<字符串> } } 时，
 *   宿主会用 payload.body 替换转发给上游的请求体。
 *
 * 行为：
 *   1. 解析 body.messages（兼容字符串与多模态数组两种 content 形状）；
 *   2. 扫描文本，命中关键词的片段替换为配置的脱敏字符（默认 ███）；
 *   3. 有命中才返回 replace 并落一次 KV 统计；未命中返回 null，零开销。
 */

// ---- 内存缓存：关键词列表 + 版本号，避免每个请求反复反序列化 ----
var _kwCache = null
var _kwCacheRev = -1

function kvGet(key, fallback) {
  try {
    var v = host.kv.get(key)
    return v === null || v === undefined || v === '' ? fallback : v
  } catch (e) {
    return fallback
  }
}

function isEnabled() {
  return kvGet('enabled', '1') !== '0'
}

function replacementChar() {
  var r = kvGet('replacement', '███')
  return typeof r === 'string' && r.length > 0 ? r : '███'
}

function loadKeywords() {
  var rev = Number(kvGet('keywords_rev', '0'))
  if (_kwCache !== null && rev === _kwCacheRev) return _kwCache
  var raw = kvGet('keywords', '[]')
  var list = []
  try {
    list = JSON.parse(raw)
  } catch (e) {
    list = []
  }
  list = list.filter(function (w) {
    return typeof w === 'string' && w.length > 0
  })
  _kwCache = list
  _kwCacheRev = rev
  return list
}

function bumpKeywordsRev() {
  var rev = Number(kvGet('keywords_rev', '0')) + 1
  host.kv.set('keywords_rev', String(rev))
  _kwCache = null
  _kwCacheRev = -1
}

/** 在一段文本里做脱敏。返回 { text, hits: {词: 次数} } */
function redactText(text, keywords, replacement) {
  var hits = {}
  var out = text
  for (var i = 0; i < keywords.length; i++) {
    var w = keywords[i]
    if (!w || out.indexOf(w) === -1) continue
    var n = out.split(w).length - 1
    hits[w] = (hits[w] || 0) + n
    // 全局替换（不依赖 RegExp 转义，用 split/join 规避正则注入）
    out = out.split(w).join(replacement)
  }
  return { text: out, hits: hits }
}

/** 扫描一条 message 的 content（字符串或多模态数组）。命中返回改写结果。 */
function redactMessage(msg, keywords, replacement) {
  var total = {}
  if (typeof msg.content === 'string') {
    var r = redactText(msg.content, keywords, replacement)
    if (Object.keys(r.hits).length > 0) {
      msg.content = r.text
      mergeHits(total, r.hits)
    }
    return total
  }
  if (Array.isArray(msg.content)) {
    for (var i = 0; i < msg.content.length; i++) {
      var part = msg.content[i]
      if (part && part.type === 'text' && typeof part.text === 'string') {
        var rr = redactText(part.text, keywords, replacement)
        if (Object.keys(rr.hits).length > 0) {
          part.text = rr.text
          mergeHits(total, rr.hits)
        }
      }
    }
  }
  return total
}

function mergeHits(dst, src) {
  for (var k in src) dst[k] = (dst[k] || 0) + src[k]
}

/** 命中落盘：总数 + 按天 + 按词 + 最近 20 条明细。只在有命中时调用。 */
function recordHits(hits, model) {
  var stats = {}
  try {
    stats = JSON.parse(kvGet('stats', '{}'))
  } catch (e) {
    stats = {}
  }
  var today = new Date().toISOString().slice(0, 10)
  if (!stats.days) stats.days = {}
  if (!stats.byKeyword) stats.byKeyword = {}
  stats.total = (stats.total || 0) + 1
  stats.days[today] = (stats.days[today] || 0) + 1
  for (var w in hits) stats.byKeyword[w] = (stats.byKeyword[w] || 0) + hits[w]

  var recent = []
  try {
    recent = JSON.parse(kvGet('recent', '[]'))
  } catch (e) {
    recent = []
  }
  for (var w2 in hits) {
    recent.unshift({ word: w2, count: hits[w2], model: model || '', ts: Date.now() })
  }
  if (recent.length > 20) recent = recent.slice(0, 20)

  host.kv.set('stats', JSON.stringify(stats))
  host.kv.set('recent', JSON.stringify(recent))
  host.log('info', '内容护栏命中: ' + JSON.stringify(hits))
}

// ---------------------------------------------------------------- Hook 入口
plugin.onHook = function (hook, ctx) {
  if (hook !== 'request.body_rewrite') return null
  if (!isEnabled()) return null

  var data = (ctx && ctx.data) || {}
  if (!data.body || typeof data.body !== 'string') return null

  var keywords = loadKeywords()
  if (keywords.length === 0) return null

  var body
  try {
    body = JSON.parse(data.body)
  } catch (e) {
    return null // 非 JSON 请求体，不干预
  }

  var replacement = replacementChar()
  var all = {}
  var messages = body.messages
  if (!Array.isArray(messages)) return null

  for (var i = 0; i < messages.length; i++) {
    var m = messages[i]
    if (!m || typeof m !== 'object') continue
    mergeHits(all, redactMessage(m, keywords, replacement))
  }

  if (Object.keys(all).length === 0) return null

  recordHits(all, data.model)
  return {
    action: 'replace',
    payload: {
      path: data.path,
      model: data.model,
      body: JSON.stringify(body), // 宿主只接受字符串形式的 body
    },
  }
}

// ------------------------------------------------------- 插件后端入口
// UI 经 napi.request(method, payload) 调到这里，宿主已注入 ctx.user。
plugin.onRequest = function (method, ctx) {
  var payload = (ctx && ctx.payload) || {}

  function readStats() {
    try {
      return JSON.parse(kvGet('stats', '{}'))
    } catch (e) {
      return {}
    }
  }

  if (method === 'overview') {
    var stats = readStats()
    var today = new Date().toISOString().slice(0, 10)
    var keywords = loadKeywords()
    var top = []
    for (var w in stats.byKeyword || {}) top.push({ word: w, count: stats.byKeyword[w] })
    top.sort(function (a, b) { return b.count - a.count })
    return {
      enabled: isEnabled(),
      keywordsCount: keywords.length,
      totalHits: stats.total || 0,
      todayHits: (stats.days || {})[today] || 0,
      topKeywords: top.slice(0, 10),
    }
  }

  if (method === 'list') {
    return { keywords: loadKeywords() }
  }

  if (method === 'add') {
    var word = String(payload.word || '').trim()
    if (!word) throw new Error('关键词不能为空')
    if (word.length > 200) throw new Error('关键词过长（上限 200 字符）')
    var list = loadKeywords()
    if (list.indexOf(word) !== -1) return { ok: true, duplicated: true }
    list.push(word)
    host.kv.set('keywords', JSON.stringify(list))
    bumpKeywordsRev()
    host.log('info', '内容护栏新增关键词: ' + word)
    return { ok: true }
  }

  if (method === 'remove') {
    var target = String(payload.word || '')
    var list2 = loadKeywords().filter(function (w) { return w !== target })
    host.kv.set('keywords', JSON.stringify(list2))
    bumpKeywordsRev()
    return { ok: true }
  }

  if (method === 'import') {
    // 支持换行 / 逗号 / 顿号分隔的批量导入
    var text = String(payload.text || '')
    var parts = text.split(/[\n,，、;；]+/)
    var list3 = loadKeywords()
    var added = 0
    for (var i = 0; i < parts.length; i++) {
      var w = parts[i].trim()
      if (w && w.length <= 200 && list3.indexOf(w) === -1) {
        list3.push(w)
        added++
      }
    }
    host.kv.set('keywords', JSON.stringify(list3))
    bumpKeywordsRev()
    host.log('info', '内容护栏批量导入 ' + added + ' 个关键词')
    return { ok: true, added: added }
  }

  if (method === 'recent') {
    var recent = []
    try {
      recent = JSON.parse(kvGet('recent', '[]'))
    } catch (e) {
      recent = []
    }
    return { recent: recent }
  }

  if (method === 'resetStats') {
    host.kv.set('stats', '{}')
    host.kv.set('recent', '[]')
    return { ok: true }
  }

  if (method === 'saveSettings') {
    host.kv.set('enabled', payload.enabled === false ? '0' : '1')
    if (payload.replacement !== undefined) {
      var rep = String(payload.replacement)
      host.kv.set('replacement', rep.length > 0 ? rep : '███')
    }
    return { ok: true, enabled: isEnabled(), replacement: replacementChar() }
  }

  if (method === 'getSettings') {
    return { enabled: isEnabled(), replacement: replacementChar() }
  }

  throw new Error('未知方法: ' + method)
}
