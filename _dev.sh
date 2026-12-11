#!/usr/bin/env sh
# 本地开发启动：编译并运行 Pocket Master Custom Control（Native Shell / Rust 版）。
#
# 用法：
#   sh _dev.sh                       调试构建并启动（默认）
#   sh _dev.sh --release             发布构建并启动
#   sh _dev.sh --nsh-dev             用 NSH 官方开发宿主启动（热重载，需 nsh CLI）
#   sh _dev.sh --nsh-dev --release   NSH 开发宿主 + 发布优化
#
# 说明：cargo 由 rustup 装在 ~/.cargo/bin，不在所有终端的默认 PATH 里；
#       这里和 _build.sh 一样先把 ~/.cargo/bin 加进 PATH，避免找不到 cargo。

set -e

cd "$(dirname "$0")"

export PATH="$HOME/.cargo/bin:$PATH"

if ! command -v cargo >/dev/null 2>&1; then
    echo "错误：找不到 cargo，请确认 \$HOME/.cargo/bin 下已安装 Rust 工具链" >&2
    exit 1
fi

mode="${1:-debug}"

case "$mode" in
    --nsh-dev)
        shift
        NSH="$HOME/AppData/Local/nsh/nsh/bin/nsh.exe"
        if command -v nsh >/dev/null 2>&1; then
            NSH=$(command -v nsh)
        elif [ ! -f "$NSH" ]; then
            echo "错误：找不到 nsh CLI，请先安装（https://nsh.dev/）" >&2
            exit 1
        fi
        echo "==> nsh dev $*"
        exec "$NSH" dev . "$@"
        ;;
    ""|debug|--debug)
        echo "==> cargo run"
        exec cargo run
        ;;
    --release)
        echo "==> cargo run --release"
        exec cargo run --release
        ;;
    *)
        echo "用法：sh _dev.sh [--release|--nsh-dev [--release]]" >&2
        exit 1
        ;;
esac
