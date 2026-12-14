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
  public static void Drag(int x1, int y1, int x2, int y2) {
    SetCursorPos(x1, y1); mouse_event(2, 0, 0, 0, UIntPtr.Zero);
    for (int i = 1; i <= 12; i++) { SetCursorPos(x1 + (x2 - x1) * i / 12, y1 + (y2 - y1) * i / 12); System.Threading.Thread.Sleep(25); }
    mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
  public static void DoubleClick(int x, int y) { Click(x, y); System.Threading.Thread.Sleep(60); Click(x, y); }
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
  $script:proc = $p
  $script:win = [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
  return $p
}
# The window as UI Automation sees it now (asked again each time, in case the old one went stale).
function Window {
  try { $script:proc.Refresh(); if ($script:proc.MainWindowHandle -ne 0) { $script:win = [System.Windows.Automation.AutomationElement]::FromHandle($script:proc.MainWindowHandle) } } catch {}
  return $script:win
}
# Walks the window's controls by hand, without going into the web page (its tree is huge and
# can stop a search from reaching the app's own controls).
function Walk($el, $cond, $depth) {
  if ($depth -gt 25) { return $null }
  $w = [System.Windows.Automation.TreeWalker]::ControlViewWalker
  $c = $null
  try { $c = $w.GetFirstChild($el) } catch { return $null }
  while ($c) {
    try {
      $cur = $c.Current
      if (& $cond $cur) { return $c }
      if ($cur.FrameworkId -ne 'Chrome' -and $cur.ControlType -ne [System.Windows.Automation.ControlType]::Document) {
        $f = Walk $c $cond ($depth + 1)
        if ($f) { return $f }
      }
    } catch {}
    try { $c = $w.GetNextSibling($c) } catch { $c = $null }
  }
  return $null
}
function Dump($el, $depth = 0) {
  if ($depth -gt 5) { return }
  $w = [System.Windows.Automation.TreeWalker]::ControlViewWalker
  $c = $null
  try { $c = $w.GetFirstChild($el) } catch { return }
  while ($c) {
    try {
      $cur = $c.Current
      Write-Host ((' ' * (2 * $depth)) + "$($cur.ControlType.ProgrammaticName) [$($cur.FrameworkId)/$($cur.ClassName)] '$($cur.Name)'")
      if ($cur.FrameworkId -ne 'Chrome') { Dump $c ($depth + 1) }
    } catch {}
    try { $c = $w.GetNextSibling($c) } catch { $c = $null }
  }
}
$script:dumped = $false
# Finds a control by its accessible name (and type, if given): a normal search, then a walk that
# skips the web page, then the process's other top-level windows (menus, dialogs).
function Find($name, $type = $null) {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
  if ($type) {
    $t = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, $type)
    $c = New-Object System.Windows.Automation.AndCondition($c, $t)
  }
  $match = { param($cur) $cur.Name -eq $name -and (-not $type -or $cur.ControlType -eq $type) }.GetNewClosure()
  for ($i = 0; $i -lt 6; $i++) {
    $win = Window
    $e = $null
    try { $e = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c) } catch {}
    if (-not $e) { $e = Walk $win $match 0 }
    if (-not $e) {
      $pc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:proc.Id)
      try {
        foreach ($top in [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $pc)) {
          $e = $top.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
          if ($e) { break }
        }
      } catch {}
    }
    if ($e) { return $e }
    Start-Sleep -Milliseconds 500
  }
  Write-Host "FAILED to find $name"
  if (-not $script:dumped) { $script:dumped = $true; Write-Host "What UI Automation sees:"; Dump (Window) }
}
# Press by accessible name (button, radio button or toggle); if it can't be found, say so and
# click where the control should sit.
function Press($name, $x = 0, $y = 0) {
  $e = Find $name
  if (-not $e) { if ($x) { [W]::Click($x, $y); Write-Host "clicked $name at $x,$y instead" }; return }
  $done = $false
  foreach ($pattern in @([System.Windows.Automation.InvokePattern]::Pattern, [System.Windows.Automation.SelectionItemPattern]::Pattern, [System.Windows.Automation.TogglePattern]::Pattern)) {
    $o = $null
    if (-not $e.TryGetCurrentPattern($pattern, [ref]$o)) { continue }
    try {
      if ($o -is [System.Windows.Automation.InvokePattern]) { $o.Invoke() }
      elseif ($o -is [System.Windows.Automation.SelectionItemPattern]) { $o.Select() }
      else { $o.Toggle() }
      $done = $true; Write-Host "pressed $name"; break
    } catch {}
  }
  if (-not $done) { $r = $e.Current.BoundingRectangle; [W]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); Write-Host "clicked $name" }
}
# Opens a book from the shelf by its title (a list item), else the first list item.
function ClickFirstItem($title = 'A Long Sample Book') {
  $e = Find $title ([System.Windows.Automation.ControlType]::ListItem)
  if (-not $e) {
    $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
    $e = (Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)
  }
  if (-not $e) { Write-Host "FAILED: no list item"; return }
  $r = $e.Current.BoundingRectangle
  [W]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
  Write-Host "clicked item $($e.Current.Name)"
}
# "Add Sample Book" is on the empty library, and in the More menu next to Add books.
function Add-Sample {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'Add Sample Book')
  if (-not (Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c)) { Press 'More'; Start-Sleep 1 }
  Press 'Add Sample Book'
}

$p = Start-App
Shot 'library' 5
Add-Sample
Shot 'library-with-book'
ClickFirstItem
Shot 'opened' 8
[W]::Click(850, 380); Shot 'next-page'
[W]::Click(850, 380); Shot 'next-page-2'
[W]::Key(0x27); Shot 'key-right'
[W]::Click(450, 380); Shot 'controls'
$c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
Write-Host ("buttons: " + (((Window).FindAll([System.Windows.Automation.TreeScope]::Descendants, $c) | ForEach-Object { $_.Current.Name }) -join ' | '))
# The reading controls are found by name; if UI Automation can't see them, the clicks fall back
# to where the bottom bar and the title bar put them in the 900x720 window.
# Text settings: "Aa" opens the page's panel; its size buttons are named inside the page.
Press 'Sepia' 391 648; Press 'Text settings' 596 648; Start-Sleep 1; Shot 'text-settings'
Press 'Larger text'; Press 'Larger text'; Shot 'sepia-larger' 3
[W]::Key(0x1B); Start-Sleep 1; [W]::Click(450, 380); Shot 'controls-again'
Press 'Night' 461 648; Shot 'night'
Press 'Nordic' 531 648; Shot 'nordic'
Press 'Contents' 731 24; Shot 'contents'
[W]::Key(0x1B); Shot 'after-contents'
# Highlights and notes (docs/ANNOTATIONS.md): select a line of text, take the colour bar's first
# colour (found by its accessible name inside the page), bookmark the page, open the notes list.
# Double-click a word on the first line (selects it), then widen the selection by dragging.
# Page 1 starts with a heading and blank space; one page on, the first line is text.
[W]::Key(0x1B); Start-Sleep 1; [W]::Key(0x27); Start-Sleep 1; Shot 'before-selection'
[W]::DoubleClick(240, 95); Start-Sleep 1; Shot 'selection-bar'
Press 'Yellow highlight' 145 138; Shot 'highlighted'
[W]::Click(450, 380); Start-Sleep 1
Press 'Bookmark page'; Shot 'bookmarked'
Press 'Notes and highlights'; Shot 'notes-list' 3
[W]::Key(0x1B); Shot 'notes-closed'
[W]::Click(30, 380); [W]::Click(30, 380); [W]::Click(30, 380); Shot 'back-three'
$p.CloseMainWindow() | Out-Null; Start-Sleep 3; if (-not $p.HasExited) { $p.Kill() }
$p = Start-App
Start-Sleep 3
Shot 'library-continue' 1
ClickFirstItem
Shot 'resumed' 8
$p.Kill()

# The four looks (Settings, Appearance), then back to Automatic.
$p = Start-App
Start-Sleep 3
foreach ($look in 'Night', 'Nordic', 'Glass') {
  Press 'Settings'
  Press $look
  Shot ('settings-' + $look.ToLower()) 2
  Press 'Library'
  Shot ('library-' + $look.ToLower()) 2
}
Press 'Settings'
Press 'Automatic'
Press 'Library'
$p.CloseMainWindow() | Out-Null; Start-Sleep 3; if (-not $p.HasExited) { $p.Kill() }

# Sync with the local WebDAV test server the workflow started ($Dav), through the real screens.
function Type-Into($name, $text) {
  $e = Find $name
  if (-not $e) { return }
  $e.SetFocus(); Start-Sleep -Milliseconds 300
  [System.Windows.Forms.SendKeys]::SendWait($text)
  Write-Host "typed into $name"
}
# Picks an entry of a drop-down list (ComboBox) by name: opens it, selects the entry, closes it.
# If the entry can't be found, the last one is chosen with the keyboard.
function Choose($combo, $item) {
  $e = Find $combo ([System.Windows.Automation.ControlType]::ComboBox)
  if (-not $e) { return }
  $ec = $null
  if ($e.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$ec)) { try { $ec.Expand() } catch {} }
  Start-Sleep 1
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $item)
  $i = $null
  try { $i = (Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c) } catch {}
  $o = $null
  if ($i -and $i.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$o)) {
    $o.Select(); Write-Host "chose $item"
  } else {
    if ($ec) { try { $ec.Collapse() } catch {} }
    $e.SetFocus(); Start-Sleep -Milliseconds 300
    [System.Windows.Forms.SendKeys]::SendWait('%{DOWN}'); Start-Sleep -Milliseconds 500
    [System.Windows.Forms.SendKeys]::SendWait('{END}{ENTER}'); Write-Host "chose the last entry of $combo with the keyboard"
  }
  Start-Sleep -Milliseconds 500
  if ($ec) { try { if ($ec.Current.ExpandCollapseState -ne [System.Windows.Automation.ExpandCollapseState]::Collapsed) { $ec.Collapse() } } catch {} }
}
function Texts {
  $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
  ((Window).FindAll([System.Windows.Automation.TreeScope]::Descendants, $c) | ForEach-Object { $_.Current.Name }) -join ' | '
}
if ($Dav) {
  $p = Start-App
  Start-Sleep 3
  Press 'Sync'
  Shot 'sync-page'
  Press 'WebDAV'
  # The provider list starts at Nextcloud; the test server is "Other WebDAV server" (the last entry).
  Choose 'Provider' 'Other WebDAV server'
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
