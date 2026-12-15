# Mausrad in der Vorschau der Standby-Ablage prüfen (Desktop-Sitzung, über session.ps1).
#
#   peekwheel.ps1 -Step setup -Arg on|off   Deck mit Ablage (Mitteltaste an/aus), drei
#                                           Agenten mit Verlauf, A2 links weggelegt
#   peekwheel.ps1 -Step <name>              ein Schritt (siehe switch unten)
#
# Die Attrappe schreibt dafür 200 nummerierte Zeilen in den normalen Puffer
# (C:\probe\scrollback, fake-claude.ps1). Fotos: C:\probe\out\wheel\<name>.png.
param([Parameter(Mandatory = $true)][string]$Step, [string]$Arg = '')
. C:\probe\deck.ps1
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
if (-not ('WMouse' -as [type])) {
    Add-Type @'
using System; using System.Runtime.InteropServices;
public static class WMouse {
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, int d, UIntPtr e);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    public struct POINT { public int X; public int Y; }
    public static void Down() { mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); }
    public static void Up() { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
    public static void MiddleDown() { mouse_event(0x0020, 0, 0, 0, UIntPtr.Zero); }
    public static void MiddleUp() { mouse_event(0x0040, 0, 0, 0, UIntPtr.Zero); }
    public static void Wheel(int d) { mouse_event(0x0800, 0, 0, d, UIntPtr.Zero); }
}
'@
}
if (-not ('WinPost' -as [type])) {
    Add-Type @'
using System; using System.Runtime.InteropServices;
public static class WinPost {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
    public struct POINT { public int X; public int Y; }
    public static string ClassAt(int x, int y) {
        var p = new POINT(); p.X = x; p.Y = y;
        var sb = new System.Text.StringBuilder(256); GetClassName(WindowFromPoint(p), sb, 256); return sb.ToString();
    }
    public static void Wheel(IntPtr h, int delta, int x, int y) {
        PostMessage(h, 0x020A, new IntPtr((delta & 0xFFFF) << 16), new IntPtr(((y & 0xFFFF) << 16) | (x & 0xFFFF)));
    }
}
'@
}
[WMouse]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
$W = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width
$H = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Height
$Out = 'C:\probe\out\wheel'
New-Item -ItemType Directory -Force $Out | Out-Null
$L = try { Get-HomeLetter } catch { 'A' }

function Move-To([int]$X, [int]$Y, [int]$Ms = 300) {
    $p = New-Object WMouse+POINT
    [WMouse]::GetCursorPos([ref]$p) | Out-Null
    $n = [Math]::Max(2, [int]($Ms / 10))
    for ($i = 1; $i -le $n; $i++) {
        [WMouse]::SetCursorPos([int]($p.X + ($X - $p.X) * $i / $n), [int]($p.Y + ($Y - $p.Y) * $i / $n)) | Out-Null
        Start-Sleep -Milliseconds 10
    }
}

function Shot([string]$Name) {
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
    $bmp.Save("$Out\$Name.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    "  Foto $Name"
}

# `n` Rastschritte (positiv = nach oben) an der Stelle des Zeigers, wie ein Mensch.
function Wheel([int]$N) {
    $d = if ($N -gt 0) { 120 } else { -120 }
    for ($i = 0; $i -lt [Math]::Abs($N); $i++) { [WMouse]::Wheel($d); Start-Sleep -Milliseconds 90 }
}

function Click-Here { [WMouse]::Down(); Start-Sleep -Milliseconds 50; [WMouse]::Up() }
function Double-Click { Click-Here; Start-Sleep -Milliseconds 90; Click-Here }
function Go-Away([int]$Ms = 150) { Move-To ([int]($W * 0.22)) ($H - 12) $Ms }

# Mitte eines Elements der Bühne in echten Pixeln.
function Stage-Point([string]$Selector) {
    $js = "(() => { const e = document.querySelector('$Selector'); if (!e) return null; const r = e.getBoundingClientRect(); const k = devicePixelRatio; return JSON.stringify([Math.round((screenX + r.x + r.width / 2) * k), Math.round((screenY + r.y + r.height / 2) * k)]); })()"
    $v = Invoke-Js $js 'standby'
    if (-not $v) { throw "Element $Selector nicht auf der Bühne" }
    $v | ConvertFrom-Json
}

# Rahmen des sichtbaren Vorschaubilds (AgentDeckThumb) oder $null.
function Peek-Rect {
    $t = [Probe]::Windows('AgentDeckThumb')
    if ($t.Count -eq 0) { return $null }
    $t.Values | Select-Object -First 1
}

# Karte der ersten Marke links öffnen und anklicken: die Vorschau geht auf. Der Zeiger
# steht danach in der Mitte der Vorschau.
function Open-Peek {
    Go-Away; Start-Sleep -Milliseconds 400
    $m = Stage-Point '.standby-mark[data-side=left]'
    Move-To 3 $m[1] 200; Start-Sleep -Milliseconds 800
    Move-To 200 $m[1] 150; Start-Sleep -Milliseconds 300
    Click-Here; Start-Sleep -Milliseconds 900
    $r = Peek-Rect
    if (-not $r) { throw 'Vorschau nicht offen' }
    "  Vorschau bei $($r.L),$($r.T),$($r.R),$($r.B)"
    Move-To ([int](($r.L + $r.R) / 2)) $m[1] 200; Start-Sleep -Milliseconds 300
    Move-To ([int](($r.L + $r.R) / 2)) ([int](($r.T + $r.B) / 2)) 200; Start-Sleep -Milliseconds 400
    if (-not (Peek-Rect)) { throw 'Vorschau beim Weg auf sie zugegangen' }
}

function Report([string]$Name) {
    $a = Get-Agents
    $lage = ($a.Keys | Sort-Object | ForEach-Object { $r = $a[$_]; "$_=$($r.L),$($r.T),$($r.R),$($r.B)" }) -join ' '
    "${Name}: sichtbar [$lage] ablage $(Get-Content (Join-Path $DeckDir 'standby.json') -Raw -ErrorAction SilentlyContinue)"
}

# Mitte des Terminals eines sichtbaren Agenten (unter der Titelleiste).
function Terminal-Of([string]$Slot) {
    $r = (Get-Agents)[$Slot]
    if (-not $r) { throw "Fenster $Slot nicht sichtbar" }
    @([int](($r.L + $r.R) / 2), [int](($r.T + $r.B) / 2))
}

switch ($Step) {
    'setup' {
        New-Item -ItemType Directory -Force C:\probe\scrollback | Out-Null
        foreach ($i in 1..4) { Set-Content "C:\probe\scrollback\$L$i.txt" 200 }
        $f = Join-Path $DeckDir 'deck_settings.json'
        $s = Get-Content $f -Raw | ConvertFrom-Json
        $s | Add-Member -NotePropertyName standby_shelf -NotePropertyValue $true -Force
        $s | Add-Member -NotePropertyName dock_edge -NotePropertyValue 'top' -Force
        $s | Add-Member -NotePropertyName middle_scroll -NotePropertyValue ($Arg -ne 'off') -Force
        [IO.File]::WriteAllText($f, ($s | ConvertTo-Json -Depth 8 -Compress))
        [Probe]::SetResolution(1920, 1080) | Out-Null
        Start-Deck; Start-Sleep 3
        Set-AgentCount $L 3
        Invoke-Deck 'focus_slot' @{ slot = "${L}2" }; Start-Sleep -Milliseconds 800
        [Probe]::Keys(@(0x11, 0x12, 0x25)); Start-Sleep 3
        Go-Away; Start-Sleep 1; Shot 'setup'; Report 'setup'
    }
    # 1 + 2: Vorschau auf, Rad hoch, Rad runter; das Fenster unter der Vorschau bleibt stehen.
    'scroll' {
        Open-Peek; Shot '1-0-offen'
        Wheel 4; Start-Sleep -Milliseconds 120; Shot '1-1-hoch-sofort'
        Start-Sleep -Milliseconds 700; Shot '1-2-hoch'
        Wheel 2; Start-Sleep -Milliseconds 800; Shot '1-3-noch-hoeher'
        Wheel -3; Start-Sleep -Milliseconds 800; Shot '1-4-runter'
        Wheel -3; Start-Sleep -Milliseconds 800; Shot '1-5-ganz-runter'
        Go-Away; Start-Sleep -Milliseconds 900; Shot '1-6-zu'; Report 'scroll'
    }
    # 3: Rad über einem sichtbaren Agenten außerhalb der Vorschau geht an ihn.
    'outside' {
        $slot = if ($Arg) { $Arg } else { "${L}3" }
        $p = Terminal-Of $slot
        Move-To $p[0] $p[1] 300; Start-Sleep -Milliseconds 300
        Wheel 4; Start-Sleep -Milliseconds 700; Shot "3-1-$slot-hoch"
        Wheel -10; Start-Sleep -Milliseconds 700; Shot "3-2-$slot-runter"
        Go-Away
    }
    # 4: hoch, Vorschau verlassen (zu), wieder auf: Chat steht am Ende.
    'reopen' {
        Open-Peek
        Wheel 5; Start-Sleep -Milliseconds 700; Shot '4-1-hoch'
        Go-Away; Start-Sleep -Milliseconds 1200; Shot '4-2-zu'
        Open-Peek; Start-Sleep -Milliseconds 400; Shot '4-3-wieder-offen'
        Go-Away; Start-Sleep -Milliseconds 900
    }
    # Gegenprobe zu 4: 3 Rastschritte über die Vorschau, 5 weitere direkt ans Fenster (am
    # Deck vorbei). Nach Zu und Auf muss es genau 5 Rastschritte über dem Ende stehen: das
    # Deck nimmt nur zurück, was es gezählt hat, und Verstecken oder Zeigen setzt nichts zurück.
    'control' {
        Open-Peek
        Wheel 3; Start-Sleep -Milliseconds 600; Shot '4c-1-drei-hoch'
        $h = [WinPost]::FindWindow('CASCADIA_HOSTING_WINDOW_CLASS', "${L}2")
        $r = New-Object Probe+RECT; [Probe]::GetWindowRect($h, [ref]$r) | Out-Null
        "  Fenster ${L}2 bei $($r.L),$($r.T),$($r.R),$($r.B)"
        $x = [int](($r.L + $r.R) / 2); $y = [int](($r.T + $r.B) / 2)
        for ($i = 0; $i -lt 5; $i++) { [WinPost]::Wheel($h, 120, $x, $y); Start-Sleep -Milliseconds 90 }
        Start-Sleep -Milliseconds 600; Shot '4c-2-acht-hoch'
        Go-Away; Start-Sleep -Milliseconds 1200
        Open-Peek; Start-Sleep -Milliseconds 400; Shot '4c-3-wieder-offen-fuenf-hoch'
        for ($i = 0; $i -lt 5; $i++) { [WinPost]::Wheel($h, -120, $x, $y); Start-Sleep -Milliseconds 90 }
        Start-Sleep -Milliseconds 600; Shot '4c-4-von-hand-zurueck'
        Go-Away; Start-Sleep -Milliseconds 900
    }
    # Ist die Vorschau zu, geht das Rad an ihrer alten Stelle wieder an das Fenster darunter.
    'after' {
        Open-Peek; $r = Peek-Rect
        Go-Away; Start-Sleep -Milliseconds 1200
        if (Peek-Rect) { throw 'Vorschau noch offen' }
        Move-To ([int]($r.L + 100)) ([int](($r.T + $r.B) / 2)) 300; Start-Sleep -Milliseconds 300
        Wheel 4; Start-Sleep -Milliseconds 700; Shot '2b-1-alte-stelle-hoch'
        Wheel -10; Start-Sleep -Milliseconds 700; Shot '2b-2-alte-stelle-runter'
        Go-Away
    }
    # Touchpad-artig: kleine Ausschläge (10, 30, 60, 20) in schneller Folge, -Arg Summe in
    # Rad-Einheiten (Vorgabe 360 = drei Rastschritte). Dann zu und wieder auf: am Ende?
    'touch' {
        $sum = if ($Arg) { [int]$Arg } else { 360 }
        Open-Peek; Shot 't-0-offen'
        $steps = @(10, 30, 60, 20); $left = $sum; $i = 0
        while ($left -gt 0) { $d = [Math]::Min($steps[$i % 4], $left); [WMouse]::Wheel($d); $left -= $d; $i++; Start-Sleep -Milliseconds 12 }
        Start-Sleep -Milliseconds 700; Shot "t-1-hoch-$sum-in-$i"
        Go-Away; Start-Sleep -Milliseconds 1200
        Open-Peek; Start-Sleep -Milliseconds 400; Shot 't-2-wieder-offen'
        Go-Away; Start-Sleep -Milliseconds 900
    }
    # Klick und Doppelklick auf die Vorschau: wer ist danach vorn, und ist sie noch offen?
    'click' {
        Open-Peek; "  vorn vorher: $([Probe]::ForegroundTitle())"
        Click-Here; Start-Sleep -Milliseconds 600; "  nach Klick: vorn $([Probe]::ForegroundTitle()), Vorschau $([bool](Peek-Rect))"; Shot 'k-1-klick'
        Double-Click; Start-Sleep -Milliseconds 900; "  nach Doppelklick: vorn $([Probe]::ForegroundTitle()), Vorschau $([bool](Peek-Rect))"; Shot 'k-2-doppelklick'
        Go-Away; Start-Sleep -Milliseconds 900; Report 'click'
    }
    # Abdeckfenster: liegt es unter dem Zeiger, und scrollt, was dort ankommt (so käme das
    # Touchpad-Scrollen an, das kein Haken sieht)? Gepostet direkt an das Abdeckfenster.
    'cover' {
        Open-Peek; $r = Peek-Rect
        $x = [int](($r.L + $r.R) / 2); $y = [int](($r.T + $r.B) / 2)
        "  unter dem Zeiger: $([WinPost]::ClassAt($x, $y))"
        $c = [WinPost]::FindWindow('AgentDeckWheelCover', 'Agent Deck Vorschau-Rad')
        for ($i = 0; $i -lt 6; $i++) { [WinPost]::Wheel($c, 40, $x, $y); Start-Sleep -Milliseconds 15 }
        Start-Sleep -Milliseconds 700; Shot 'c-1-abdeckung-240'
        Go-Away; Start-Sleep -Milliseconds 1200
        "  nach dem Schließen unter der alten Stelle: $([WinPost]::ClassAt($x, $y))"
        Open-Peek; Start-Sleep -Milliseconds 400; Shot 'c-2-wieder-offen'
        Go-Away; Start-Sleep -Milliseconds 900
    }
    # 5: hoch, dann Doppelklick auf die Karte: der Chat kommt ins Raster, am Ende.
    'dbl' {
        Open-Peek
        Wheel 5; Start-Sleep -Milliseconds 700; Shot '5-1-hoch'
        $m = Stage-Point '.standby-mark[data-side=left]'
        Move-To 200 $m[1] 200; Start-Sleep -Milliseconds 300
        $c = Stage-Point '.standby-card-id'
        Move-To $c[0] $c[1] 150; Start-Sleep -Milliseconds 200
        Double-Click; Start-Sleep 3
        Go-Away; Start-Sleep 1; Shot '5-2-im-raster'; Report 'dbl'
    }
    # 5b: wie 5, aber die Marke ins Raster ziehen.
    'drag' {
        Open-Peek
        Wheel 5; Start-Sleep -Milliseconds 700; Shot '5b-1-hoch'
        $m = Stage-Point '.standby-mark[data-side=left]'
        Move-To 200 $m[1] 200; Start-Sleep -Milliseconds 300
        $c = Stage-Point '.standby-card-id'
        Move-To $c[0] $c[1] 150; Start-Sleep -Milliseconds 200
        [WMouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To 1000 500 500; Start-Sleep -Milliseconds 500
        [WMouse]::Up(); Start-Sleep 3
        Go-Away; Start-Sleep 1; Shot '5b-2-im-raster'; Report 'drag'
    }
    # 6/7: mittlere Taste in einem sichtbaren Agenten drücken, Zeiger nach oben ziehen.
    'middle' {
        $slot = if ($Arg) { $Arg } else { "${L}3" }
        $p = Terminal-Of $slot
        Move-To $p[0] $p[1] 300; Start-Sleep -Milliseconds 300
        Shot "6-0-$slot-vorher"
        [WMouse]::MiddleDown(); Start-Sleep -Milliseconds 60; [WMouse]::MiddleUp(); Start-Sleep -Milliseconds 200
        Move-To $p[0] ($p[1] - 150) 300; Start-Sleep -Milliseconds 1200
        Shot "6-1-$slot-gezogen"
        Click-Here; Start-Sleep -Milliseconds 300
        Move-To $p[0] $p[1] 200; Wheel -40; Start-Sleep -Milliseconds 500
        Shot "6-2-$slot-zurueck"; Go-Away
    }
    'shot' { Shot $Arg; Report $Arg }
    'park' { Invoke-Deck 'focus_slot' @{ slot = $Arg }; Start-Sleep -Milliseconds 800; [Probe]::Keys(@(0x11, 0x12, 0x25)); Start-Sleep 3; Go-Away; Report 'park' }
    default { throw "unbekannter Schritt $Step" }
}
