#!/bin/sh
set -eu

export LC_ALL=C
headers=$(readelf -W -h -l -d "$1")
printf '%s\n' "$headers" | awk '
    $1 == "Type:" { dynamic = $2 == "DYN" }
    $1 == "GNU_STACK" { stack = $(NF-1) == "RW" }
    $1 == "GNU_RELRO" { relro = 1 }
    $1 == "LOAD" && $(NF-1) ~ /WE/ { wx = 1 }
    $2 == "(FLAGS_1)" && / PIE( |$)/ { pie = 1 }
    $2 == "(BIND_NOW)" || ($2 == "(FLAGS)" && /BIND_NOW/) || ($2 == "(FLAGS_1)" && / NOW( |$)/) { now = 1 }
    END {
        if (!dynamic || !pie) print "缺少 PIE"
        if (!stack) print "缺少不可执行栈标记"
        if (!relro || !now) print "缺少完整 RELRO 或立即绑定"
        if (wx) print "存在可写且可执行的加载段"
        exit !(dynamic && pie && stack && relro && now && !wx)
    }
' >&2
echo "ELF 加固检查通过 $1"
