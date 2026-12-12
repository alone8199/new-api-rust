#!/usr/bin/env python3
"""把原版 Go new-api 的 users 导入 Rust 重写版的库。

Go 与 Rust 的表结构不能直接用：Rust 的迁移会在 `tokens.token_key` 上建索引，
而原版库用的是 `tokens.key`，所以不能直接拿原库启动。只迁用户账号即可——
用户表的前 20 多列语义一致，密码都是 argon2id(m=19456,t=2,p=1) 或 bcrypt，
Rust 的校验器两种都认。

用法：
    python3 scripts/migrate-go-users.py <go.db> <rust.db> [--reset-root-from <rust.db>]

`--reset-root-from` 只在本地验证时用：把 root 的密码哈希换成另一份 Rust 库里的，
方便拿已知密码登录测试。正式迁移不要传这个参数，用户密码照旧。
"""
import argparse
import sqlite3


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("go_db")
    ap.add_argument("rust_db")
    ap.add_argument("--reset-root-from")
    args = ap.parse_args()

    go = sqlite3.connect(args.go_db)
    rust = sqlite3.connect(args.rust_db)

    cols = {row[1] for row in go.execute("pragma table_info(users)")}

    def col(name, default=None):
        return f'"{name}"' if name in cols else f"'{default}'"

    rows = list(
        go.execute(
            f"""select
              id, username, password,
              coalesce(display_name, username) as display_name,
              role, status, coalesce(email, '') as email,
              coalesce(quota, 0), coalesce(used_quota, 0), coalesce(request_count, 0),
              coalesce({col('group', 'default')}, 'default') as grp,
              coalesce({col('aff_code', '')}, '') as aff_code,
              coalesce({col('aff_count', '0')}, 0) as aff_count,
              coalesce({col('aff_quota', '0')}, 0) as aff_quota,
              coalesce({col('aff_history', '0')}, 0) as aff_history,
              coalesce({col('inviter_id', '0')}, 0) as inviter_id,
              coalesce({col('access_token', '')}, '') as access_token,
              coalesce({col('setting', '{}')}, '{{}}') as setting,
              coalesce({col('remark', '')}, '') as remark,
              coalesce({col('created_at', '0')}, 0) as created_at,
              coalesce({col('last_login_at', '0')}, 0) as last_login_at,
              coalesce({col('deleted_at', '0')}, 0) as deleted_at,
              coalesce({col('auth_version', '1')}, 1) as auth_version
            from users order by id"""
        )
    )

    for row in rows:
        rust.execute(
            """insert or replace into users
              (id, username, password, display_name, role, status, email,
               quota, used_quota, request_count, group_name, aff_code,
               aff_count, aff_quota, aff_history_quota, inviter_id,
               access_token, setting, remark, created_at, last_login_at,
               deleted_at, auth_version, admin_permissions)
              values (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,'{}')""",
            row,
        )

    if args.reset_root_from:
        other = sqlite3.connect(args.reset_root_from)
        h = other.execute("select password from users where id = 1").fetchone()[0]
        rust.execute("update users set password = ? where id = 1", (h,))

    rust.commit()
    print(f"migrated {len(rows)} users")


if __name__ == "__main__":
    main()
