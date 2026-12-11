#!/usr/bin/env sh
# 编译 Pocket Master Custom Control（Native Shell / Rust 版）。
#
# 用法：
#   sh _build.sh                  发布构建（默认，产物为单个 exe，无外部运行时依赖）
#   sh _build.sh --debug          仅调试构建
#   sh _build.sh --bundle         NSH 正式 bundle（cargo 编译 + QuickJS 打包，供 nsh package 用）
#
# 产物目录：
#   默认 / --debug : target/release/ 或 target/debug/ 下的 nsh-app-pocket-master-custom-control.exe
#   --bundle       : .nsh/out/
#
# 说明：cargo 由 rustup 装在 ~/.cargo/bin，不在所有终端的默认 PATH 里；
#       这里和 _dev.sh 一样先把 ~/.cargo/bin 加进 PATH。

set -e

cd "$(dirname "$0")"

export PATH="$HOME/.cargo/bin:$PATH"

if ! command -v cargo >/dev/null 2>&1; then
    echo "错误：找不到 cargo，请确认 \$HOME/.cargo/bin 下已安装 Rust 工具链" >&2
    exit 1
fi

mode="${1:-release}"
exe="nsh-app-pocket-master-custom-control.exe"

case "$mode" in
    --debug)
        echo "==> 调试构建"
        cargo build --color never
        echo "==> 产物："
        ls -lh "target/debug/$exe"
        exit 0
        ;;
    --bundle)
        NSH="$HOME/AppData/Local/nsh/nsh/bin/nsh.exe"
        if command -v nsh >/dev/null 2>&1; then
            NSH=$(command -v nsh)
        elif [ ! -f "$NSH" ]; then
            echo "错误：找不到 nsh CLI，请先安装（https://nsh.dev/）" >&2
            exit 1
        fi
        echo "==> NSH 正式 bundle（release）"
        "$NSH" build . --release
        echo "==> 产物目录：.nsh/out/"
        ls -lh .nsh/out
        exit 0
        ;;
    ""|release|--release)
        ;;
    *)
        echo "用法：sh _build.sh [--debug|--bundle]" >&2
        exit 1
        ;;
esac

echo "==> 发布构建（release）"
cargo build --release --color never

echo "==> 产物："
ls -lh "target/release/$exe"
