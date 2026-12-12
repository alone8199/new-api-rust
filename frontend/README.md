# new-api-web（前端）

管理台 + 用户台：React 19 + Vite 6 + TanStack Router/Query + Tailwind 4。

视觉层不是自绘的：`src/styles/theme.css` 的 oklch 数值、`rounded-*` 的基准（1rem）、
组件的类名组合，全部逐字对齐原版 new-api 前端（`_analysis/new-api/web`）。
重写换掉的是数据层与后端（Rust），界面必须和原版长得一样 —— 圆角差 2px、
灰阶差一档，放在一起就是两套产品。

## 开发

```bash
pnpm install
pnpm dev                 # http://127.0.0.1:5173
```

开发服务器把 `/api` 与 `/v1` 反代到后端（默认 `http://127.0.0.1:3000`），可用环境变量改：

```bash
NAC_BACKEND=http://127.0.0.1:3999 pnpm dev
```

## 校验

```bash
pnpm typecheck    # tsc strict，0 error
pnpm build        # 产出 dist/（JS gzip ≈ 161 kB）
pnpm storybook    # 组件文档，:6006
```

## 目录

```
src/
├─ main.tsx            # Provider 栈 + 挂载
├─ router.tsx          # 路由树 + 三层守卫（登录 / 管理员 / 细粒度权限）
├─ lib/
│  ├─ api.ts           # 请求层：Cookie、双错误体、401 回调
│  ├─ types.ts         # 后端 DTO（与 crates/api/src/views.rs 对齐）
│  ├─ hooks.ts         # useList / useAction / useForm
│  ├─ auth.tsx i18n.tsx theme.tsx
│  └─ plugins.tsx      # 插件插槽注册表（阶段 7 由插件运行时注入）
├─ styles/
│  ├─ theme.css        # 设计 token（oklch，抄自原版）+ `@theme inline` 映射
│  └─ globals.css      # Tailwind 入口 + base 层
├─ components/
│  ├─ ui/index.tsx     # Button/Input/Select/Dialog/Toast…（类名规格对齐原版）
│  ├─ DataTable.tsx    # 表格：表头 h-10、行 h-15、分页 / 多选 / 空态
│  ├─ PluginSlot.tsx   # <PluginSlot name="tokens.above" />
│  └─ layout/          # AppShell / AuthLayout
├─ routes/             # 用户端 8 个页面 + 公开 2 个
└─ routes/admin/       # 管理端 11 个页面
```

## 样式：一份 CSS，没有层顺序问题

```ts
import './styles/globals.css';   // Tailwind + theme.css
```

原版没有引入组件库，它的「组件库」就是 shadcn 的那套类名，所以这里也不需要
`@layer` 去压第三方样式 —— 上一版为了压 Semi Design 的未分层规则而写的
`layers.css` / `semiCssLayer` 插件已经删掉。

## 骨架：48px 顶栏 + 13rem 侧栏 + 圆角内容卡

```
┌──────────────────────────────────────────────┐
│ header  h-12：折叠按钮 · 品牌 · 余额 · 语言 · 头像 │  ← 占满整宽
├──────────┬───────────────────────────────────┤
│ sidebar  │ 内容卡 rounded-xl shadow-sm        │  ← 底色是 --sidebar，
│ 13rem    │ （bg-background）                  │     卡片才是 --background
└──────────┴───────────────────────────────────┘
```

三层底色（`--sidebar` → `--background` → `--card`）是原版「看起来有层次」的全部原因：
去掉最外层那层底色，整页会变成一张平铺白纸。

## 约定

- **颜色只用语义类名**：`bg-card`、`text-muted-foreground`，组件里不写色值，主题切换才不会有漏网之鱼。
- **导航路径必须是字面量**：`NavPath` 是联合类型，`<Link to>` 写错会在 `tsc` 阶段报错（见 `components/layout/AppShell.tsx`）。
- **列表页用 `useList`**：分页 / 搜索 / 刷新一处收口，页面只写列定义和表单。
- **表单字段用 `Field`**：它用包裹式 `<label>` 建立可访问名，别把 label 和 input 写成并列。
- **危险操作要二次确认**，并在文案里写清后果（例如「会直接给用户加额度」）。
