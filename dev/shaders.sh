#!/bin/sh
# Compiles GPUI's D3D11 shaders with vkd3d, for cross-builds without a Windows box. Run on the host.
# vkd3d compiles HLSL from 1.10 on: Debian trixie's is too old, so this uses sid.
# dev/shaders.ps1 does the same with Microsoft's compiler.
set -e
here=$(cd "$(dirname "$0")" && pwd)
src=$(ls "${CARGO_CACHE:-$HOME/.cache/anr-companion/cargo}"/registry/src/*/gpui_renderer_d3d11-0.3.0/src/shaders.hlsl)
mkdir -p "$here/shaders"
cp "$src" "$here/shaders/.hlsl"
trap 'rm -f "$here/shaders/.hlsl"' EXIT
docker run --rm -v "$here/shaders:/out" -e OWNER="$(id -u):$(id -g)" debian:sid-slim sh -ec '
    apt-get update -qq >/dev/null
    apt-get install -y -qq --no-install-recommends vkd3d-compiler >/dev/null 2>&1
    for module in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
        vkd3d-compiler -x hlsl -b dxbc-tpf -p vs_4_1 -e "${module}_vertex" -o "/out/${module}_vs.cso" /out/.hlsl
        vkd3d-compiler -x hlsl -b dxbc-tpf -p ps_4_1 -e "${module}_fragment" -o "/out/${module}_ps.cso" /out/.hlsl
    done
    chown "$OWNER" /out/*.cso'
sha256sum "$src" | cut -d' ' -f1 > "$here/shaders/shaders.hlsl.sha256"
