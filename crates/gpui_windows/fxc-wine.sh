#!/usr/bin/env bash
# Runs the real fxc.exe (Windows SDK) under Wine with fxc's own arguments, turning absolute Unix
# paths into Wine's Z: drive paths (fxc would read "/Users/..." as an option). Use it to compile
# the shaders on macOS or Linux:
#
#   GPUI_FXC_PATH=crates/gpui_windows/fxc-wine.sh   (build.rs runs it like fxc.exe)
#   FXC_EXE=/path/to/Windows Kits/10/bin/10.0.26100.0/x64/fxc.exe   (with d3dcompiler_47.dll beside it)
#   WINE=/path/to/wine   (default: wine on PATH)
#
# The d3dcompiler_47.dll next to fxc.exe is forced (Wine has a built-in one of its own).
set -euo pipefail
: "${FXC_EXE:?set FXC_EXE to the Windows SDK fxc.exe}"
WINE="${WINE:-wine}"
export WINEDEBUG="${WINEDEBUG:--all}" WINEDLLOVERRIDES="d3dcompiler_47=n${WINEDLLOVERRIDES:+;$WINEDLLOVERRIDES}"
export MVK_CONFIG_LOG_LEVEL="${MVK_CONFIG_LOG_LEVEL:-0}"

to_wine() { # absolute Unix path -> Z:\...
    local p="$1"
    printf 'Z:%s' "${p//\//\\}"
}

args=()
for a in "$@"; do
    # fxc options (/T, /E, /Fh, /nologo, ...) have no second slash; absolute paths do.
    if [[ "$a" == /*/* ]]; then
        args+=("$(to_wine "$a")")
    else
        args+=("$a")
    fi
done
exec "$WINE" "$FXC_EXE" "${args[@]}"
