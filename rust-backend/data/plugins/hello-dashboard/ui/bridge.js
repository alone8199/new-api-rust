/**
       * 插件页 ↔ 宿主的通信垫片（参考实现）。
       *
       * 宿主只认 `postMessage` 的裸协议，这个文件把它包成好用的 Promise API。
       * 插件作者可以把这 60 行抄进自己的包，也可以自己实现同样的消息格式。
       *
       *   await napi.request('stats')        // 调 plugin.onRequest('stats')
       *   napi.toast('保存成功', 'success')
       *   napi.navigate('/usage-logs')       // 让宿主跳转
       *   napi.setBadge(12)                  // 更新菜单角标
       *   napi.onInit(fn)                    // 拿到 {user, locale, theme}
       *
       * 注意：这里**拿不到**宿主的令牌。所有需要鉴权的调用都经
       * `request` 转发给宿主，由宿主带凭证打后端。
       */
      ;(function () {
        var seq = 1
        var pending = {}
        var initHandlers = []
        var initData = null

        function post(msg) {
          if (window.parent === window) return
          window.parent.postMessage(msg, '*')
        }

        window.addEventListener('message', function (e) {
          var data = e.data || {}
          if (data.type === 'plugin:init') {
            initData = data
            initHandlers.forEach(function (fn) {
              try {
                fn(data)
              } catch (err) {
                console.error(err)
              }
            })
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
          /** 自适应高度：内容变化时上报，宿主据此调整 iframe。 */
          fit: function () {
            var h = Math.ceil(document.documentElement.getBoundingClientRect().height)
            post({ type: 'plugin:resize', height: h })
          },
        }

        // 就绪信号必须最后发：宿主收到后才推 init
        post({ type: 'plugin:ready', plugin: 'hello-dashboard' })
      })()
