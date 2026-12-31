#!/usr/bin/env bash
# Regenerates src/shaders_dxbc/: the DXBC bytecode that cross builds (any host but Windows, with
# no GPUI_FXC_PATH) embed instead of compiling the HLSL with fxc.exe. Run it after changing
# src/shaders.hlsl or src/color_text_raster.hlsl, and commit the result.
#
# Uses the real fxc.exe with the arguments build.rs gives it (/T vs_4_1|ps_4_1 /E <entry> /O3):
#   FXC=fxc.exe ./regenerate-shaders.sh                       (Windows, Git Bash)
#   FXC_EXE=.../x64/fxc.exe [WINE=wine] ./regenerate-shaders.sh   (macOS / Linux: fxc-wine.sh)
# A Windows release build then compares its own fxc output with these files and warns on any
# difference (build.rs).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
HERE="$PWD"
FXC="${FXC:-$HERE/fxc-wine.sh}"
OUT="$HERE/src/shaders_dxbc"
mkdir -p "$OUT"

modules="quad:shaders.hlsl shadow:shaders.hlsl path_rasterization:shaders.hlsl path_sprite:shaders.hlsl
underline:shaders.hlsl monochrome_sprite:shaders.hlsl subpixel_sprite:shaders.hlsl
polychrome_sprite:shaders.hlsl emoji_rasterization:color_text_raster.hlsl"

for m in $modules; do
    module="${m%%:*}" source="${m#*:}"
    for st in vertex:vs_4_1 fragment:ps_4_1; do
        stage="${st%%:*}" target="${st#*:}"
        echo "fxc /T $target /E ${module}_${stage} src/$source" >&2
        "$FXC" /nologo /T "$target" /E "${module}_${stage}" /Fo "$OUT/${module}_${stage}.dxbc" /O3 "$HERE/src/$source" >/dev/null
        [[ "$(head -c 4 "$OUT/${module}_${stage}.dxbc")" == DXBC ]] || { echo "not DXBC: ${module}_${stage}" >&2; exit 1; }
    done
done

# Same format and CRLF handling as build.rs (prebuilt::source_hashes).
: >"$OUT/SOURCE_SHA256"
for source in shaders.hlsl color_text_raster.hlsl; do
    printf '%s  %s\n' "$(tr -d '\r' <"src/$source" | shasum -a 256 | cut -d' ' -f1)" "$source" >>"$OUT/SOURCE_SHA256"
done
cat "$OUT/SOURCE_SHA256"
ls -l "$OUT"
