#!/usr/bin/env bash
# 重启本地开发用的后端。
#
# 为什么单独写脚本：`kill` 之后端口不是立刻释放的，紧接着启动会
# `Address already in use` 然后静默退出——表现为「改了代码但接口返回没变」，
# 排查时极易误判成代码没生效。这里显式等待端口真正空出来再启动。
set -euo pipefail

PORT="${1:-3000}"
BIN=/workspace/rust-backend/target/debug/nac-server
LOG=/tmp/nacrun/server.log

mkdir -p /tmp/nacrun

# 用 `-x` 按进程名精确匹配，不要用 `-f`：`-f` 会连「命令行里含这个字符串」
# 的 shell 一起杀掉（调用本脚本的那个 shell 正好符合），表现为脚本莫名其妙
# 被 SIGTERM 中断、后端却没重启。
pkill -x nac-server 2>/dev/null || true
sleep 1

# 最多等 20 秒：进程收到 SIGTERM 后会等在途请求结束再退出，
# 慢查询或长连接会把这段拖到十几秒。
for _ in $(seq 1 100); do
  if ! ss -ltn 2>/dev/null | grep -q ":${PORT} "; then
    break
  fi
  sleep 0.2
done

if ss -ltn 2>/dev/null | grep -q ":${PORT} "; then
  echo "端口 ${PORT} 仍被占用，放弃启动" >&2
  exit 1
fi

# 插件目录：配置默认是相对 cwd 的 `./data/plugins`，链接到仓库里的
# 示例插件，改插件代码后 `rescan` 就能生效，不必复制文件。
mkdir -p /tmp/nacrun/data
ln -sfn /workspace/rust-backend/data/plugins /tmp/nacrun/data/plugins

cd /tmp/nacrun
RUST_LOG=info "$BIN" >"$LOG" 2>&1 &

for _ in $(seq 1 50); do
  if curl -sf -o /dev/null "http://127.0.0.1:${PORT}/healthz"; then
    echo "后端已就绪: http://127.0.0.1:${PORT}"
    exit 0
  fi
  sleep 0.2
done

echo "后端启动超时，日志尾部：" >&2
tail -20 "$LOG" >&2
exit 1
