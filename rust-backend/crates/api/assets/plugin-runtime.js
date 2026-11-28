/**
 * New API 插件运行时
 *
 * 一行引用即可拿到宿主的全部插件能力：
 *
 *   <script src="/api/plugin/runtime.js"></script>
 *
 * 它做了四件事：
 *
 * 1. **通信垫片**：把宿主的 postMessage 裸协议包成 Promise API
 *    （`napi.request / toast / navigate / setBadge / onInit`）；
 * 2. **主题同步**：把宿主当前生效的设计令牌写进本页 `--nac-*` 变量，
 *    并在用户切换明暗 / 换配色时实时更新；
 * 3. **样式自动注入**：如果页面没有自己引 `/api/plugin/ui-kit.css`，
 *    这里补一个，插件至少不会退化成浏览器默认样式；
 * 4. **高度自适应**：用 ResizeObserver 自动上报内容高度，宿主据此调整
 *    iframe，插件不用手写 `napi.fit()`。
 *
 * 刻意保持零依赖、ES5 语法：插件作者可能直接内联这段代码。
 */
;(function () {
  'use strict'

  var seq = 1
  var pending = {}
  var initHandlers = []
  var initData = null

  function post(msg) {
    if (window.parent === window) return
    window.parent.postMessage(msg, '*')
  }

  /** 插件 id 从资源路径里取：/api/plugin/<id>/assets/... */
  function detectPluginId() {
    var m = /\/api\/plugin\/([^/]+)\/assets\//.exec(location.pathname)
    return m ? decodeURIComponent(m[1]) : ''
  }

  /** 把宿主下发的令牌写到本页根节点，覆盖 ui-kit 的默认值。 */
  function applyTheme(data) {
    var root = document.documentElement
    if (data.theme) root.setAttribute('data-nac-theme', String(data.theme))
    var vars = data.theme_vars || {}
    for (var key in vars) {
      if (Object.prototype.hasOwnProperty.call(vars, key)) {
        root.style.setProperty(key, vars[key])
      }
    }
  }

  function ensureStylesheet() {
    if (document.querySelector('link[data-nac-ui-kit]')) return
    var link = document.createElement('link')
    link.rel = 'stylesheet'
    link.href = '/api/plugin/ui-kit.css'
    link.setAttribute('data-nac-ui-kit', '')
    ;(document.head || document.documentElement).appendChild(link)
  }

  function reportHeight() {
    var el = document.body || document.documentElement
    if (!el) return
    var h = Math.ceil(el.getBoundingClientRect().height)
    if (h > 0) post({ type: 'plugin:resize', height: h })
  }

  function autoFit() {
    if (typeof ResizeObserver !== 'function') {
      window.addEventListener('load', reportHeight)
      return
    }
    var raf = 0
    var ro = new ResizeObserver(function () {
      // 合并同一帧内的多次变化，避免把宿主刷爆
      if (raf) return
      raf = requestAnimationFrame(function () {
        raf = 0
        reportHeight()
      })
    })
    ro.observe(document.documentElement)
    if (document.body) ro.observe(document.body)
  }

  window.addEventListener('message', function (e) {
    var data = e.data || {}
    if (data.type === 'plugin:init') {
      initData = data
      applyTheme(data)
      initHandlers.forEach(function (fn) {
        try {
          fn(data)
        } catch (err) {
          console.error(err)
        }
      })
      return
    }
    // 用户切主题时宿主会再推一次，插件跟着换肤色
    if (data.type === 'plugin:theme') {
      applyTheme(data)
      return
    }
    if (data.type === 'plugin:rpc:result' && pending[data.id]) {
      var p = pending[data.id]
      delete pending[data.id]
      if (data.ok) p.resolve(data.data)
      else p.reject(new Error(data.error || '调用失败'))
    }
  })

  window.napi = {
    /** 调插件自己的后端（`plugin.onRequest`）。 */
    request: function (method, payload) {
      var id = seq++
      return new Promise(function (resolve, reject) {
        pending[id] = { resolve: resolve, reject: reject }
        post({ type: 'plugin:rpc', id: id, method: method, payload: payload })
        // 宿主侧 5s 超时；这里多给 1s，让宿主的错误先到
        setTimeout(function () {
          if (pending[id]) {
            delete pending[id]
            reject(new Error('请求超时'))
          }
        }, 6000)
      })
    },
    toast: function (message, level) {
      post({ type: 'plugin:toast', message: String(message), level: level || 'info' })
    },
    navigate: function (path) {
      post({ type: 'plugin:navigate', path: String(path) })
    },
    setBadge: function (count) {
      post({ type: 'plugin:badge', count: Number(count) || 0 })
    },
    onInit: function (fn) {
      initHandlers.push(fn)
      if (initData) fn(initData)
    },
    /** 手动上报高度；开了自动自适应就不需要调。 */
    fit: reportHeight,
    /** 当前插件 id（宿主注入，或从路径推断）。 */
    pluginId: detectPluginId(),
  }

  // 宿主可能已经推过 init（罕见），这里只需要把 ready 补上
  if (document.readyState === 'loading') {
    ensureStylesheet()
    autoFit()
    post({ type: 'plugin:ready' })
  } else {
    ensureStylesheet()
    autoFit()
    post({ type: 'plugin:ready' })
  }
})()
