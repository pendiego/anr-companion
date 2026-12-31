# Compiles GPUI's D3D11 shaders with the d3dcompiler_47.dll that ships with Windows (no SDK, no window).
#   powershell -File shaders.ps1 -Source shaders.hlsl -Out shaders
# Source is gpui_renderer_d3d11's src/shaders.hlsl; keep its SHA-256 next to the .cso files.
param([Parameter(Mandatory)][string]$Source, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = "Stop"
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class D3D {
    [DllImport("d3dcompiler_47.dll", CharSet = CharSet.Ansi)]
    public static extern int D3DCompile(byte[] data, IntPtr size, string name, IntPtr defines, IntPtr include,
        string entry, string target, uint flags1, uint flags2, out IntPtr code, out IntPtr errors);
    // ID3DBlob: GetBufferPointer is vtable slot 3, GetBufferSize slot 4.
    [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate IntPtr Get(IntPtr self);
    public static byte[] Blob(IntPtr blob) {
        IntPtr table = Marshal.ReadIntPtr(blob);
        Get pointer = (Get)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(table, 3 * IntPtr.Size), typeof(Get));
        Get size = (Get)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(table, 4 * IntPtr.Size), typeof(Get));
        byte[] bytes = new byte[(long)size(blob)];
        Marshal.Copy(pointer(blob), bytes, 0, bytes.Length);
        return bytes;
    }
}
"@
$bytes = [IO.File]::ReadAllBytes($Source)
New-Item -ItemType Directory -Force -Path $Out | Out-Null
foreach ($module in "quad", "opaque_quad", "shadow", "path_tile", "underline", "monochrome_sprite", "subpixel_sprite", "polychrome_sprite") {
    foreach ($stage in @(@("vertex", "vs"), @("fragment", "ps"))) {
        $code = [IntPtr]::Zero; $errors = [IntPtr]::Zero
        $entry = "$($module)_$($stage[0])"
        # D3DCOMPILE_OPTIMIZATION_LEVEL3, as fxc /O3.
        $hr = [D3D]::D3DCompile($bytes, [IntPtr]$bytes.Length, "shaders.hlsl", [IntPtr]::Zero, [IntPtr]::Zero,
            $entry, "$($stage[1])_4_1", 0x8000, 0, [ref]$code, [ref]$errors)
        if ($hr -lt 0) {
            throw "${entry}: $([Text.Encoding]::ASCII.GetString([D3D]::Blob($errors)))"
        }
        [IO.File]::WriteAllBytes((Join-Path $Out "$($module)_$($stage[1]).cso"), [D3D]::Blob($code))
    }
}
(Get-FileHash $Source -Algorithm SHA256).Hash.ToLower() | Set-Content -Encoding ascii (Join-Path $Out "shaders.hlsl.sha256")
