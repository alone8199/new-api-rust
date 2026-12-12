#!/usr/bin/env bash
# 从沙箱侧主动拉取服务器内容做每日备份（不依赖服务器上的 cron）。
# 凭据放在 /root/.config/nac-backup/env，权限 600，不进 git。
set -Eeuo pipefail

ENV_FILE=/root/.config/nac-backup/env
# shellcheck disable=SC1090
source "$ENV_FILE"

TS="$(date +%Y%m%d-%H%M%S)"
DAY="$(date +%Y-%m-%d)"
DEST_ROOT="$NAC_BACKUP_DIR/$DAY"
DEST="$DEST_ROOT/snapshot-$TS"
mkdir -p "$DEST"

log() { echo "[backup $(date +'%F %T')] $*"; }

trap 'log "ERROR: 备份在第 $LINENO 行失败" >&2' ERR

command -v sshpass >/dev/null || { log "缺少 sshpass" >&2; exit 1; }

log "开始从 $NAC_USER@$NAC_HOST:$NAC_PORT 拉取 $NAC_REMOTE_DIR"

# 该隧道带宽极低（~10KB/s），只拉取「不可再生」数据：
#   - nac.db / -wal / -shm：用户、令牌、额度、日志全部在这里，WAL 恢复时自动回放
#   - web/：线上正在服务的前端静态资源
#   - start.sh：启动参数
# 旧 Go 库 one-api.db（服务器上另有完整备份）、logs/、以及两个可从仓库重建的
# 大二进制（new-api 65MB / nac-server 16MB）均跳过，否则每日任务要跑十几分钟。
# 用 timeout 兜底，网络异常不会让任务永久挂起。
timeout 300 sshpass -p "$NAC_PASS" ssh \
  -o StrictHostKeyChecking=no \
  -o UserKnownHostsFile=/dev/null \
  -o ConnectTimeout=20 \
  -o ServerAliveInterval=15 \
  -o ServerAliveCountMax=3 \
  -o LogLevel=ERROR \
  -p "$NAC_PORT" "$NAC_USER@$NAC_HOST" \
  "cd $NAC_REMOTE_DIR && tar -cf - nac.db nac.db-wal nac.db-shm web start.sh 2>/dev/null" \
  | tar -C "$DEST" -xf -

# 顺带备份 init 脚本与 cloudflared 隧道配置（恢复时需要的启动上下文）
sshpass -p "$NAC_PASS" ssh \
  -o StrictHostKeyChecking=no \
  -o UserKnownHostsFile=/dev/null \
  -o ConnectTimeout=20 \
  -o LogLevel=ERROR \
  -p "$NAC_PORT" "$NAC_USER@$NAC_HOST" \
  "cat /etc/init.d/new-api 2>/dev/null; echo '---SEP---'; cat /etc/init.d/cloudflared-newapi 2>/dev/null" \
  > "$DEST/init-scripts.txt" || log "warn: init 脚本拉取失败（不影响主体备份）"

cd "$DEST_ROOT"
tar -czf "snapshot-$TS.tar.gz" "snapshot-$TS"
rm -rf "$DEST"

# 校验压缩包完整性
gzip -t "snapshot-$TS.tar.gz"

SIZE="$(du -h "snapshot-$TS.tar.gz" | cut -f1)"
log "完成：snapshot-$TS.tar.gz ($SIZE) -> $DEST_ROOT"

# 清理：只保留最近 N 天的日期目录
CLEANED=0
while IFS= read -r old; do
  rm -rf "$old" && CLEANED=$((CLEANED+1))
done < <(find "$NAC_BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d -name '20*' | sort | head -n -"$NAC_KEEP")
[ "$CLEANED" -gt 0 ] && log "清理了 $CLEANED 个过期备份目录"

# 更新最新快照指针
printf '%s\n' "snapshot-$TS.tar.gz" > "$NAC_BACKUP_DIR/LATEST"

log "OK"
