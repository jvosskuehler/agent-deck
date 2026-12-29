# Monitorwechsel nachstellen (KVM): vier Chats auf zwei Bildschirme verteilen, den zweiten
# abstecken, wieder anstecken, und mitschreiben, wo jeder Chat liegt. In der Desktop-Sitzung:
#
#   session.ps1 -File C:\probe\kvm.ps1 -Params '-Exe C:\probe\agent-deck.exe'
#
# Der Monitor kommt in Stufen zurück (erst falsche Auflösung, 1 s später die richtige), und
# die Chats entstehen erst mit angestecktem Monitor: sonst legt Windows sie selbst zurück,
# weil es sich Fensterplätze je Monitorsatz merkt.
#
# Braucht den virtuellen Monitor usbmmidd (Amyuni) in -Idd, einmal eingerichtet mit
# `deviceinstaller64 install usbmmidd.inf usbmmidd`.
param([string]$Exe, [string]$Idd = 'C:\kvmtest\usbmmidd', [int]$GoneS = 12, [switch]$Covered, [switch]$Maximized, [switch]$Busy, [int]$Cycles = 1)
. C:\probe\deck.ps1
[Probe]::PhysicalPixels()
Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class Kvm {
  public struct R { public int L, T, Rr, B; }
  delegate bool Mp(IntPtr m, IntPtr dc, ref R r, IntPtr d);
  delegate bool Wp(IntPtr h, IntPtr d);
  [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr a, IntPtr b, Mp p, IntPtr d);
  [DllImport("user32.dll")] static extern bool EnumWindows(Wp p, IntPtr d);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Dm {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dev; public ushort sv, dv, size, extra; public uint fields;
    public int x, y; public uint ori, fix; public short color, dup, yres, tt, coll;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string form; public ushort lp; public uint bpp, w, h, flags, hz, a, b, c, d, e, f, g, i; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Mi { public int size; public R mon, work; public uint flags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dev; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr m, ref Mi i);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsEx(string dev, ref Dm m, IntPtr h, uint f, IntPtr p);
  // Auflösung des Monitors, der nicht der Hauptmonitor ist.
  public static int Second(int w, int h) {
    string dev = null;
    EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr dc, ref R r, IntPtr d) { var i = new Mi(); i.size = Marshal.SizeOf(typeof(Mi)); GetMonitorInfo(m, ref i); if ((i.flags & 1) == 0) dev = i.dev; return true; }, IntPtr.Zero);
    if (dev == null) return -99;
    var dm = new Dm(); dm.size = (ushort)Marshal.SizeOf(typeof(Dm)); dm.w = (uint)w; dm.h = (uint)h; dm.fields = 0x80000 | 0x100000;
    return ChangeDisplaySettingsEx(dev, ref dm, IntPtr.Zero, 0, IntPtr.Zero);
  }
  public static string Monitors() {
    var l = new List<string>();
    EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr dc, ref R r, IntPtr d) { l.Add(r.L + "," + r.T + " " + (r.Rr - r.L) + "x" + (r.B - r.T)); return true; }, IntPtr.Zero);
    l.Sort(); return string.Join(" | ", l);
  }
  public static SortedDictionary<string, IntPtr> Chats() {
    var o = new SortedDictionary<string, IntPtr>();
    EnumWindows(delegate(IntPtr h, IntPtr d) {
      var c = new StringBuilder(99); GetClassName(h, c, 99);
      var t = new StringBuilder(99); GetWindowText(h, t, 99);
      if (IsWindowVisible(h) && c.ToString() == "CASCADIA_HOSTING_WINDOW_CLASS" && System.Text.RegularExpressions.Regex.IsMatch(t.ToString(), "^[A-Z][0-9]+$")) o[t.ToString()] = h;
      return true; }, IntPtr.Zero);
    return o;
  }
  public static string State() {
    var l = new List<string>();
    foreach (var e in Chats()) { R r; GetWindowRect(e.Value, out r);
      l.Add(e.Key + (IsIconic(e.Value) ? " minimiert" : (IsZoomed(e.Value) ? " max" : "") + " " + r.L + "," + r.T + " " + (r.Rr - r.L) + "x" + (r.B - r.T))); }
    return string.Join(" | ", l);
  }
  public static void Place(string s, int x, int y, int w, int h) { SetWindowPos(Chats()[s], IntPtr.Zero, x, y, w, h, 0x14); }
  public static void Show(string s, int c) { ShowWindow(Chats()[s], c); }
}
"@
function Set-Second([bool]$On) { Push-Location $Idd; .\deviceinstaller64.exe enableidd ([int]$On) | Out-Null; Pop-Location }
# Jede Änderung von Monitoren oder Fensterlage mit Zeit, bis $S Sekunden um sind.
function Watch-Windows([double]$S) {
    $t0 = Get-Date; $last = ''
    while (((Get-Date) - $t0).TotalSeconds -lt $S) {
        $now = "[{0}]  {1}" -f [Kvm]::Monitors(), [Kvm]::State()
        if ($now -ne $last) { '{0,5:n1} s  {1}' -f ((Get-Date) - $t0).TotalSeconds, $now; $last = $now }
        Start-Sleep -Milliseconds 100
    }
}

if ($Exe) {
    Get-Process agent-deck -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    Copy-Item $Exe $DeckExe -Force
}
if ([Kvm]::Monitors() -like '*|*') { Set-Second $false; Start-Sleep 2 }
Start-Deck
$log = Join-Path $DeckDir 'agent-deck.log'
$from = @(Get-Content $log -Encoding UTF8).Count
$letter = Get-HomeLetter
Set-Second $true
Start-Sleep 2
Set-AgentCount $letter 4
# Das Deck legt ein neues Fenster 1 s und 3 s nach dem Öffnen noch einmal nach.
Start-Sleep 4
$x = [int](([Kvm]::Monitors() -split ' \| ' | Where-Object { $_ -notlike '0,0 *' }) -split ',')[0]
"zweiter Monitor bei x=$x"
$c = @([Kvm]::Chats().Keys)
[Kvm]::Place($c[0], 40, 40, 900, 900)
[Kvm]::Place($c[1], $x, 0, 960, 1040)
[Kvm]::Place($c[2], ($x + 960), 0, 960, 1040)
[Kvm]::Show($c[3], 6)
if ($Maximized) { [Kvm]::Show($c[1], 3) }
if ($Covered) { $np = Start-Process notepad -PassThru; Start-Sleep 2; [void](New-Object -ComObject WScript.Shell).AppActivate($np.Id); (New-Object -ComObject WScript.Shell).SendKeys('% x') }
Start-Sleep 11
"VORHER     $([Kvm]::State())"
$fg = [Probe]::ForegroundTitle()
for ($n = 0; $n -lt $Cycles; $n++) {
    '--- abstecken'
    Set-Second $false
    Watch-Windows $GoneS
    if ($Busy) {
        [Kvm]::Place($c[0], 300, 200, 700, 500)
        [Kvm]::Show($c[1], 6)
        Invoke-Deck 'create_agent' @{ letter = $letter }
        Start-Sleep 10
        "AM LAPTOP  $([Kvm]::State())"
    }
    '--- anstecken'
    Set-Second $true
    # Gleich nach dem Anstecken lehnt Windows eine andere Auflösung noch ab.
    for ($i = 0; $i -lt 20 -and [Kvm]::Second(1360, 768) -ne 0; $i++) { Start-Sleep -Milliseconds 100 }
    Watch-Windows 1
    "zweite Stufe: $([Kvm]::Second(1920, 1080))"
    Watch-Windows 11
}
"NACHHER    $([Kvm]::State())"
if ($Busy) { [Kvm]::Show($c[1], 4); Start-Sleep 1; "$($c[1]) hervorgeholt: $([Kvm]::State())" }
"Vordergrund: '$fg' -> '$([Probe]::ForegroundTitle())'"
'--- Log'
Get-Content $log -Encoding UTF8 | Select-Object -Skip $from | Select-String 'Monitore gewechselt|Anzeige ge|nicht gespeichert|Chats nach' | ForEach-Object Line
if ($np) { Stop-Process -Id $np.Id }
