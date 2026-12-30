# Saves pictures of the pill and the settings window, as they look with the default layouts.
param([Parameter(Mandatory)] [string] $Exe, [Parameter(Mandatory)] [string] $Folder)
$ErrorActionPreference = 'Stop'

$env:LAYOUT_SWITCHER_DIR = Join-Path ([IO.Path]::GetTempPath()) 'layout-switcher-shot'
New-Item -ItemType Directory -Force $env:LAYOUT_SWITCHER_DIR, $Folder | Out-Null
# With a settings file present, this does not count as a first run.
'{}' | Set-Content (Join-Path $env:LAYOUT_SWITCHER_DIR 'settings.json')

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Native {
  public struct Rect { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, IntPtr t);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out Rect r, int s);
}
'@
function Save-Window([string] $Class, [string] $Name) {
    $window = [Native]::FindWindow($Class, [IntPtr]::Zero)
    if ($window -eq [IntPtr]::Zero) { throw "$Name did not open." }
    $r = New-Object Native+Rect
    [void][Native]::DwmGetWindowAttribute($window, 9, [ref]$r, 16)
    $image = New-Object Drawing.Bitmap ($r.Right - $r.Left), ($r.Bottom - $r.Top)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($r.Left, $r.Top, 0, 0, $image.Size)
    $image.Save((Join-Path $Folder "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
}

$app = Start-Process $Exe -ArgumentList '--pill' -PassThru
try {
    Start-Sleep 3
    Save-Window 'LayoutSwitcherPill' 'pill'
    Start-Process $Exe -ArgumentList '--settings' -Wait
    Start-Sleep 3
    Save-Window 'LayoutSwitcherSettings' 'settings'
} finally {
    Stop-Process $app -Force
}
