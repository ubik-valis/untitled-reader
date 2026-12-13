# Runs the released Windows app, clicks through it with UI Automation (the interface screen
# readers use) and takes screenshots. Used only by the smoke-test workflow. Windows PowerShell 5.1.
param([string]$App, [string]$Out, [string]$Dav = "")
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force $Out | Out-Null
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static void Key(byte vk) { keybd_event(vk, 0, 0, UIntPtr.Zero); keybd_event(vk, 0, 2, UIntPtr.Zero); }
}
"@
$script:n = 0
function Shot($name, $wait = 2) {
  Start-Sleep -Seconds $wait
  $script:n++
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save((Join-Path $Out ('{0:D2}-{1}.png' -f $script:n, $name)))
  $g.Dispose(); $bmp.Dispose()
  Write-Host "shot $script:n $name"
}
function Start-App {
  $p = Start-Process -FilePath $App -PassThru
  for ($i = 0; $i -lt 60 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 500; $p.Refresh() }
  [W]::SetWindowPos($p.MainWindowHandle, [IntPtr]::Zero, 0, 0, 900, 720, 0x40) | Out-Null
  [W]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
  $script:win = [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
  return $p
}
function Find($name) {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
  for ($i = 0; $i -lt 6; $i++) {
    $e = $script:win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
    if ($e) { return $e }
    Start-Sleep -Milliseconds 500
  }
  Write-Host "FAILED to find $name"
}
# Press by accessible name; if it can't be found, say so and click where the control sits.
function Press($name, $x = 0, $y = 0) {
  $e = Find $name
  if (-not $e) { if ($x) { [W]::Click($x, $y); Write-Host "clicked $name at $x,$y instead" }; return }
  try { $e.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); Write-Host "pressed $name" }
  catch { $r = $e.Current.BoundingRectangle; [W]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); Write-Host "clicked $name" }
}
function ClickFirstItem {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
  $e = $script:win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
  if (-not $e) { Write-Host "FAILED: no list item"; return }
  $r = $e.Current.BoundingRectangle
  [W]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
  Write-Host "clicked item $($e.Current.Name)"
}

$p = Start-App
Shot 'library' 5
Press 'Add Sample Book'
Shot 'library-with-book'
ClickFirstItem
Shot 'opened' 8
[W]::Click(850, 380); Shot 'next-page'
[W]::Click(850, 380); Shot 'next-page-2'
[W]::Key(0x27); Shot 'key-right'
[W]::Click(450, 380); Shot 'controls'
$c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
Write-Host ("buttons: " + (($script:win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $c) | ForEach-Object { $_.Current.Name }) -join ' | '))
# UI Automation from PowerShell doesn't see the reading controls, so these fall back to where
# the bars put them on the 1024x768 test screen.
Press 'Sepia' 449 660; Press 'Larger text' 587 660; Press 'Larger text' 587 660; Shot 'sepia-larger' 3
Press 'Night' 524 660; Shot 'night'
Press 'Contents' 862 51; Shot 'contents'
[W]::Key(0x1B); Shot 'after-contents'
[W]::Click(30, 380); [W]::Click(30, 380); [W]::Click(30, 380); Shot 'back-three'
$p.CloseMainWindow() | Out-Null; Start-Sleep 3; if (-not $p.HasExited) { $p.Kill() }
$p = Start-App
Start-Sleep 3
ClickFirstItem
Shot 'resumed' 8
$p.Kill()

# Sync with the local WebDAV test server the workflow started ($Dav), through the real screens.
function Type-Into($name, $text) {
  $e = Find $name
  if (-not $e) { return }
  $e.SetFocus(); Start-Sleep -Milliseconds 300
  [System.Windows.Forms.SendKeys]::SendWait($text)
  Write-Host "typed into $name"
}
function Texts {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
  ($script:win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $c) | ForEach-Object { $_.Current.Name }) -join ' | '
}
if ($Dav) {
  $p = Start-App
  Start-Sleep 3
  Press 'Sync'
  Shot 'sync-page'
  Press 'WebDAV'
  Type-Into 'Server address' $Dav
  Type-Into 'User name' 'smoke'
  Type-Into 'Password' 'smoke-only-password'
  Shot 'sync-filled' 1
  Press 'Connect'
  Shot 'sync-connected' 5
  Write-Host ("sync page text: " + (Texts))
  Press 'Library'
  Start-Sleep 2
  ClickFirstItem
  Start-Sleep 8
  [W]::Click(850, 380); Start-Sleep 2; [W]::Click(850, 380)
  Shot 'sync-read-two-pages' 3
  $p.CloseMainWindow() | Out-Null; Start-Sleep 3; if (-not $p.HasExited) { $p.Kill() }
  # Starting again syncs what was read.
  $p = Start-App
  Shot 'sync-restarted' 8
  $p.Kill()
}
