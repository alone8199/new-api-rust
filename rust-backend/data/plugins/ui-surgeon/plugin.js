/**
 * ui-surgeon —— 界面魔改演示插件（入口脚本）
 *
 * 这个插件的重头戏在 plugin.toml 的 ui_extensions（override 三件套），
 * JS 入口只提供两件事：
 *
 * 1. host.api 演示 —— 以宿主 root 身份调用本机 HTTP API。宿主的一切
 *    端点（登录注册、用户、渠道、令牌、日志……）都能这样调，理论上
 *    插件可以基于它造出一个自己的「子 new-api」。
 * 2. onRequest —— 插件 UI 通过 bridge.request() 打到这里。
 */

plugin.onHook = function (hook, ctx) {
  // 本插件不参与请求链路；演示插件安静地返回 null
  return null
}

plugin.onRequest = function (method, req) {
  req = req || {}

  switch (method) {
    // 内部 API 桥健康检查：GET /api/status
    case 'hostPing': {
      var res = host.api.request({ method: 'GET', path: '/api/status' })
      var preview = ''
      try {
        var parsed = JSON.parse(res.body)
        preview = parsed.data && parsed.data.version
          ? 'version=' + parsed.data.version
          : String(res.body).slice(0, 120)
      } catch (e) {
        preview = String(res.body).slice(0, 120)
      }
      return { status: res.status, preview: preview }
    }

    // 展示「一切端点都能调」：以 root 身份拉用户列表
    // （宿主会校验 admin:api 权限 + 现铸 root 令牌，插件拿不到令牌本身）
    case 'hostUsers': {
      var r = host.api.request({ method: 'GET', path: '/api/user/?page=1&page_size=5' })
      var count = -1
      try {
        var d = JSON.parse(r.body)
        count = d.data && d.data.total ? d.data.total : (d.data && d.data.items ? d.data.items.length : -1)
      } catch (e) { /* 保持 -1 */ }
      return { status: r.status, total: count }
    }

    // 这个插件声明了哪些魔改（与 manifest 对应，供控制台页展示）
    case 'surgeonInfo':
      return {
        targets: [
          { target: 'menu:/redemption-codes', action: 'hide', label: '隐藏原版「兑换码」菜单' },
          { target: 'route:/playground', action: 'replace', label: '整页替换原版「操练场」' },
          { target: 'header_item(console)', action: 'role:admin', label: '管理员专属顶栏按钮' },
        ],
        hostApiVersion: PLUGIN_API_VERSION,
      }

    default:
      throw new Error('未知方法: ' + method)
  }
}
