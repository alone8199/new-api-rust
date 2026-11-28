#!/usr/bin/env python3
"""轻量压测：并发 + 延迟分位。

不引入 wrk/oha（沙箱里没有），用标准库线程 + 连接复用足够说明量级。
指标口径：
- 吞吐 = 总成功请求 / 墙钟时间（含建连与解析，比服务端内部计时更保守）
- P50/P90/P99 = 单请求端到端耗时分位
"""
import argparse
import json
import statistics
import sys
import threading
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

URL = ""
BODY = b""
HEADERS = {}


def one() -> float:
    t0 = time.perf_counter()
    req = urllib.request.Request(URL, data=BODY, headers=HEADERS, method="POST")
    with urllib.request.urlopen(req, timeout=30) as r:
        r.read()
    return (time.perf_counter() - t0) * 1000.0


def main() -> int:
    global URL, BODY, HEADERS
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", required=True)
    ap.add_argument("--key", required=True)
    ap.add_argument("--model", default="gpt-4o-mini")
    ap.add_argument("--stream", action="store_true")
    ap.add_argument("--total", type=int, default=2000)
    ap.add_argument("--concurrency", type=int, default=32)
    a = ap.parse_args()

    URL = a.url
    BODY = json.dumps(
        {
            "model": a.model,
            "stream": a.stream,
            "messages": [{"role": "user", "content": "ping"}],
        }
    ).encode()
    HEADERS = {"Content-Type": "application/json", "Authorization": f"Bearer {a.key}"}

    # 预热：跳过冷启动（连接池、价格表、渠道缓存）
    for _ in range(20):
        one()

    lat = []
    errs = 0
    lock = threading.Lock()

    def worker(_):
        nonlocal errs
        try:
            v = one()
        except Exception:
            with lock:
                errs += 1
            return
        with lock:
            lat.append(v)

    t0 = time.perf_counter()
    with ThreadPoolExecutor(max_workers=a.concurrency) as pool:
        list(pool.map(worker, range(a.total)))
    span = time.perf_counter() - t0

    if not lat:
        print("全部失败")
        return 1
    lat.sort()

    def pct(p):
        return lat[min(len(lat) - 1, int(len(lat) * p))]

    print(
        json.dumps(
            {
                "requests": len(lat),
                "errors": errs,
                "concurrency": a.concurrency,
                "seconds": round(span, 3),
                "rps": round(len(lat) / span, 1),
                "p50_ms": round(pct(0.5), 2),
                "p90_ms": round(pct(0.9), 2),
                "p99_ms": round(pct(0.99), 2),
                "mean_ms": round(statistics.mean(lat), 2),
                "stream": a.stream,
            },
            ensure_ascii=False,
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
