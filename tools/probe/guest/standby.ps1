# Standby-Ablage von Hand durchspielen (Desktop-Sitzung der VM, über session.ps1):
# Zeiger bewegen wie ein Mensch, Tasten drücken, nach jedem Schritt ein Bildschirmfoto.
#
#   standby.ps1 -Step setup [-Count 3]     Deck mit Schalter starten, Agenten anlegen
#   standby.ps1 -Step <name>               ein Schritt (siehe switch unten)
#
# Griff: `grip-rest` (ruhen, Griff kommt nach der Frist), `grip-pass` (durchfahren, kein
# Griff), `grip-panel` (Panel ausgeklappt über der Griffzone, kein Griff).
#
# Zeiger und Doppelklick (Ruhezeit, Durchfahren, Klick, Marke und Karte im Wechsel): die
# Schritte `flyover`, `flyalong`, `dwell`, `clickopen`, `markcard`, `single`, `dbl` schreiben
# den Zustand der Bühne alle 15 ms mit (`stage-log`) und bei `dbl` das Ereignisprotokoll der
# Fenster (`<name>-events.jsonl`, lesbar mit host/timeline.py).
#
# Fotos: C:\probe\out\standby\<name>.png; am Ende jedes Schritts steht die Lage der
# sichtbaren Agentenfenster und der Inhalt von standby.json.
param([Parameter(Mandatory = $true)][string]$Step, [int]$Count = 3, [string]$Arg = '')
. C:\probe\deck.ps1
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
if (-not ('Mouse' -as [type])) {
    Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Mouse {
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    public struct POINT { public int X; public int Y; }
    public static void Down() { mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); }
    public static void Up() { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
}
'@
}
# Echte Pixel auch bei 125 %: sonst rechnet Windows die Zeigerlage dieses Skripts um.
[Mouse]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
# Breite und Mitte des Hauptbildschirms in echten Pixeln (die VM läuft je nach Grafik mit 1280 oder 1920).
$W = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width; $MidX = [int]($W / 2)
$H = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Height
$Out = 'C:\probe\out\standby'
New-Item -ItemType Directory -Force $Out | Out-Null
$L = try { Get-HomeLetter } catch { 'A' }

# Den Zeiger in kleinen Schritten bewegen (ein Sprung löste kein Hovern aus wie ein Mensch).
function Move-To([int]$X, [int]$Y, [int]$Ms = 300) {
    $p = New-Object Mouse+POINT
    [Mouse]::GetCursorPos([ref]$p) | Out-Null
    $n = [Math]::Max(2, [int]($Ms / 10))
    for ($i = 1; $i -le $n; $i++) {
        [Mouse]::SetCursorPos([int]($p.X + ($X - $p.X) * $i / $n), [int]($p.Y + ($Y - $p.Y) * $i / $n)) | Out-Null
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
}

function Report([string]$Name) {
    $a = Get-Agents
    $lage = ($a.Keys | Sort-Object | ForEach-Object { $r = $a[$_]; "$_=$($r.L),$($r.T),$($r.R),$($r.B)" }) -join ' '
    $json = Get-Content (Join-Path $DeckDir 'standby.json') -Raw -ErrorAction SilentlyContinue
    "${Name}: sichtbar [$lage] ablage $json"
}

# Mitte der Griffzone eines Agentenfensters.
function Grip-Of([string]$Slot) {
    $r = (Get-Agents)[$Slot]
    if (-not $r) { throw "Fenster $Slot nicht sichtbar" }
    @([int](($r.L + $r.R) / 2), ($r.T + 16))
}

# Einen Ausdruck in der Seite der Bühne auswerten (DevTools) und das Ergebnis als Text liefern.
function Eval-Stage([string]$Js, [string]$Hash = 'standby') {
    $target = (Invoke-RestMethod http://127.0.0.1:9222/json -TimeoutSec 2) | Where-Object { $_.type -eq 'page' -and $_.url -like "*#/$Hash*" } | Select-Object -First 1
    if (-not $target) { return "keine Seite $Hash" }
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait()
    $msg = @{ id = 77; method = 'Runtime.evaluate'; params = @{ expression = $Js; awaitPromise = $true; returnByValue = $true } } | ConvertTo-Json -Compress -Depth 6
    $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
    $ws.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, [Threading.CancellationToken]::None).Wait()
    $buf = [byte[]]::new(262144); $text = ''
    while ($true) {
        $r = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), [Threading.CancellationToken]::None).Result
        $text += [Text.Encoding]::UTF8.GetString($buf, 0, $r.Count)
        if ($r.EndOfMessage) { if ($text -like '*"id":77*') { break }; $text = '' }
    }
    $ws.Dispose(); $text
}

# Zeiger aus jeder Reichweite: unter die Arbeitsfläche, auf leere Taskleiste links der
# Symbole. Seitlich weit weg läge er bei offener Vorschau noch in Reichweite einer Seite.
function Go-Away([int]$Ms = 150) { Move-To ([int]($W * 0.22)) ($H - 12) $Ms }

function Now-Ms { [DateTimeOffset]::Now.ToUnixTimeMilliseconds() }

# Zustand der Bühne in der Seite mitschreiben (alle 15 ms): Uhrzeit, links/rechts
# ausgefahren, Karte laut Rust, Karte gezeichnet, Ziehen, Griff. Nur Wechsel zählen.
function Start-StageLog {
    Eval-Stage "(() => { window.__pl = []; clearInterval(window.__pli); window.__pli = setInterval(() => { const t = Date.now(); window.__TAURI_INTERNALS__.invoke('get_standby').then(v => { const c = document.querySelector('.standby-card[data-open]'); window.__pl.push([t, v.left.out ? 1 : 0, v.right.out ? 1 : 0, v.card ? v.card.slot : '-', c ? 1 : 0, v.dragging ? 1 : 0, Date.now() - t, v.grip ? v.grip.slot : '-']); }); }, 15); return 'ok'; })()" | Out-Null
}

# Mitschrift beenden; Ausgabe nur die Wechsel, Zeiten ab `$T0` (ms).
function Stop-StageLog([long]$T0) {
    $raw = Eval-Stage "(() => { clearInterval(window.__pli); return JSON.stringify(window.__pl); })()"
    $rows = (($raw | ConvertFrom-Json).result.result.value | ConvertFrom-Json)
    $last = ''; $out = @()
    $slow = @($rows | Where-Object { $_[6] -gt 100 })
    if ($slow.Count) { "  Antwort von Rust länger als 100 ms: $($slow.Count) mal, höchstens $(($rows | ForEach-Object { $_[6] } | Measure-Object -Maximum).Maximum) ms, ab $($slow[0][0] - $T0) ms" }
    foreach ($r in $rows) {
        $sig = "links=$($r[1]) rechts=$($r[2]) karte=$($r[3]) gezeichnet=$($r[4]) zieht=$($r[5]) griff=$($r[7])"
        if ($sig -ne $last) { $out += ('{0,6} ms  {1}' -f ($r[0] - $T0), $sig); $last = $sig }
    }
    "  Bühne ($($rows.Count) Proben):"; $out | ForEach-Object { "  $_" }
}

# Doppelklick mit echter Maus an der Stelle, an der der Zeiger steht.
function Double-Click { [Mouse]::Down(); Start-Sleep -Milliseconds 40; [Mouse]::Up(); Start-Sleep -Milliseconds 90; [Mouse]::Down(); Start-Sleep -Milliseconds 40; [Mouse]::Up() }

# Mitte eines Elements der Bühne in echten Pixeln.
function Stage-Point([string]$Selector) {
    $js = "(() => { const e = document.querySelector('$Selector'); if (!e) return null; const r = e.getBoundingClientRect(); const k = devicePixelRatio; return JSON.stringify([Math.round((screenX + r.x + r.width / 2) * k), Math.round((screenY + r.y + r.height / 2) * k)]); })()"
    $v = ((Eval-Stage $js) | ConvertFrom-Json).result.result.value
    if (-not $v) { throw "Element $Selector nicht auf der Bühne" }
    $v | ConvertFrom-Json
}

# Bildfolge so schnell es geht, `$Ms` lang; Dateien mit ihrer Zeit ab `$T0`.
function Shot-Burst([string]$Name, [long]$T0, [int]$Ms) {
    $until = (Now-Ms) + $Ms; $i = 0
    while ((Now-Ms) -lt $until) { $t = (Now-Ms) - $T0; Shot ('{0}-folge-{1:d2}-{2}ms' -f $Name, $i, $t); $i++ }
}

# Lesereihenfolge der sichtbaren Agentenfenster (oben links zuerst).
function Reading-Order { $a = Get-Agents; ($a.Keys | Sort-Object { $a[$_].T }, { $a[$_].L }) -join ' ' }

switch ($Step) {
    # Zeiger an eine Stelle, dann sagen, was Rust und die Seite gerade sehen.
    'state' {
        $p = $Arg.Split('~')
        Move-To ([int]$p[0]) ([int]$p[1]) 300; Start-Sleep -Milliseconds 900
        Eval-Stage "window.__TAURI_INTERNALS__.invoke('get_standby').then(v => JSON.stringify({left: v.left, grip: v.grip, card: v.card && v.card.slot}))"
        Eval-Stage "JSON.stringify({dpr: devicePixelRatio, w: innerWidth, h: innerHeight, marks: [...document.querySelectorAll('[class*=mark]')].slice(0,4).map(e => e.className + ':' + Math.round(e.getBoundingClientRect().left) + ',' + Math.round(e.getBoundingClientRect().top))})"
    }
    'setup' {
        $f = Join-Path $DeckDir 'deck_settings.json'
        $s = Get-Content $f -Raw | ConvertFrom-Json
        $s | Add-Member -NotePropertyName standby_shelf -NotePropertyValue $true -Force
        # Das Deck oben: an den Seiten sitzen die Marken.
        $s | Add-Member -NotePropertyName dock_edge -NotePropertyValue 'top' -Force
        [IO.File]::WriteAllText($f, ($s | ConvertTo-Json -Depth 8 -Compress))
        if ($Arg -eq 'clean') { Remove-Item (Join-Path $DeckDir 'standby.json') -ErrorAction SilentlyContinue }
        [Probe]::SetResolution(1920, 1080) | Out-Null
        Start-Deck; Start-Sleep 3
        Set-AgentCount $L $Count
        Move-To 960 600
        Start-Sleep 1; Shot 'setup'; Report 'setup'
    }
    'shot' { Shot $Arg; Report $Arg }
    # Einen Ausdruck in der Bühne auswerten, -Arg JavaScript.
    'eval' { Eval-Stage $Arg }
    'restart' { Start-Deck; Start-Sleep 4; Move-To 960 600; Shot 'restart'; Report 'restart' }
    # Zeiger auf die Griffzone eines Fensters: der Griff soll erscheinen.
    'grip' {
        $g = Grip-Of "${L}2"
        Move-To $g[0] $g[1]; Start-Sleep -Milliseconds 1000; Shot 'grip'; Report 'grip'
    }
    # Fenster am Griff nach links ziehen, in der Mitte und am Rand je ein Foto, loslassen.
    'park-left' {
        $slot = if ($Arg) { $Arg } else { "${L}2" }
        $g = Grip-Of $slot
        Move-To $g[0] $g[1]; Start-Sleep -Milliseconds 1000
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To 700 500 500; Start-Sleep -Milliseconds 400; Shot 'park-left-1-unterwegs'
        Move-To 80 500 500; Start-Sleep -Milliseconds 500; Shot 'park-left-2-am-rand'
        [Mouse]::Up(); Start-Sleep -Milliseconds 300; Shot 'park-left-3-losgelassen'
        Move-To 960 600; Start-Sleep 3; Shot 'park-left-4-ruhe'; Report 'park-left'
    }
    'park-right' {
        $slot = if ($Arg) { $Arg } else { "${L}3" }
        $g = Grip-Of $slot
        Move-To $g[0] $g[1]; Start-Sleep -Milliseconds 1000
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To 1300 500 500; Start-Sleep -Milliseconds 300
        Move-To 1850 500 500; Start-Sleep -Milliseconds 500; Shot 'park-right-2-am-rand'
        [Mouse]::Up(); Move-To 960 600; Start-Sleep 3; Shot 'park-right-4-ruhe'; Report 'park-right'
    }
    # Am linken Rand: Marken ausfahren, Karte, Chat-Vorschau, einfahren.
    'hover-left' {
        Move-To 960 600; Start-Sleep -Milliseconds 300
        Move-To 3 300 300; Start-Sleep -Milliseconds 500; Shot 'hover-1-rand-oben'
        Move-To 3 516 300; Start-Sleep -Milliseconds 700; Shot 'hover-2-marke'
        Move-To 200 516 300; Start-Sleep -Milliseconds 1200; Shot 'hover-3-karte-chat'
        Move-To 600 516 300; Start-Sleep -Milliseconds 500; Shot 'hover-4-auf-vorschau'
        Move-To 960 300 300; Start-Sleep -Milliseconds 800; Shot 'hover-5-weg'; Report 'hover-left'
    }
    # Marke links herausziehen und im Raster ablegen.
    'unpark-left' {
        Move-To 960 600; Move-To 3 516 300; Start-Sleep -Milliseconds 600
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To 300 500 400; Start-Sleep -Milliseconds 400; Shot 'unpark-1-heraus'
        Move-To 1000 400 500; Start-Sleep -Milliseconds 500; Shot 'unpark-2-ueber-raster'
        [Mouse]::Up(); Start-Sleep -Milliseconds 250; Shot 'unpark-3-losgelassen'
        Move-To 960 900; Start-Sleep 4; Shot 'unpark-4-ruhe'; Report 'unpark-left'
    }
    # Tastenkürzel: Strg+Alt+Links, Strg+Alt+Rechts, Strg+Alt+Hoch.
    'keys' {
        Invoke-Deck 'focus_slot' @{ slot = "${L}1" }; Start-Sleep 1
        [Probe]::Keys(@(0x11, 0x12, 0x25)); Start-Sleep 3; Shot 'keys-1-links'; Report 'keys-links'
        [Probe]::Keys(@(0x11, 0x12, 0x26)); Start-Sleep 4; Shot 'keys-2-zurueck'; Report 'keys-zurueck'
    }
    # Frei: -Arg "x1,y1,x2,y2,name" zieht von (x1,y1) nach (x2,y2), Fotos unterwegs, am Ziel, danach.
    'drag' {
        $p = $Arg.Split('~'); $n = $p[4]
        Move-To 960 600 150
        # Optionaler Zwischenpunkt (erst über die Marke, dann auf die Karte).
        if ($p.Count -gt 6) { Move-To ([int]$p[5]) ([int]$p[6]) 300; Start-Sleep -Milliseconds 600 }
        Move-To ([int]$p[0]) ([int]$p[1]) 300; Start-Sleep -Milliseconds 1000
        Shot "$n-0-vorher"
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To ([int](([int]$p[0] + [int]$p[2]) / 2)) ([int](([int]$p[1] + [int]$p[3]) / 2)) 400; Start-Sleep -Milliseconds 400; Shot "$n-1-unterwegs"
        Move-To ([int]$p[2]) ([int]$p[3]) 400; Start-Sleep -Milliseconds 500; Shot "$n-2-ziel"
        [Mouse]::Up(); Start-Sleep -Milliseconds 300; Shot "$n-3-los"
        Move-To 960 700 200; Start-Sleep 4; Shot "$n-4-ruhe"; Report $n
    }
    # Frei: -Arg "x,y,name" bewegt den Zeiger dorthin und fotografiert.
    'hover' {
        $p = $Arg.Split('~')
        Move-To ([int]$p[0]) ([int]$p[1]) 300; Start-Sleep -Milliseconds 1200; Shot $p[2]; Report $p[2]
    }
    'agents' { Set-AgentCount $L ([int]$Arg); Start-Sleep 2; Shot "agents-$Arg"; Report "agents-$Arg" }
    'scale' { [Probe]::SetScaleStep([int]$Arg) | Out-Null; Start-Sleep 6; Shot "scale-$Arg"; Report "scale-$Arg" }
    # Weglegen per Taste: -Arg "A2~left" (Fenster vorn holen, Strg+Alt+Links bzw. Rechts).
    'park-key' {
        $p = $Arg.Split('~')
        Invoke-Deck 'focus_slot' @{ slot = $p[0] }; Start-Sleep -Milliseconds 800
        [Probe]::Keys(@(0x11, 0x12, $(if ($p[1] -eq 'left') { 0x25 } else { 0x27 }))); Start-Sleep 2; Report "park-key $Arg"
    }
    # Quer über die Kante und zurück, -Arg "left~516~150" (Seite, Höhe, Dauer in ms).
    'flyover' {
        $p = $Arg.Split('~'); $y = [int]$p[1]; $ms = [int]$p[2]
        $edge = if ($p[0] -eq 'left') { 1 } else { ($W - 2) }; $far = if ($p[0] -eq 'left') { 700 } else { ($W - 700) }
        Go-Away 150; Start-Sleep -Milliseconds 700; Move-To $far $y 100; Start-Sleep -Milliseconds 300
        Start-StageLog; Start-Sleep -Milliseconds 100
        $t0 = Now-Ms; Move-To $edge $y ([int]($ms / 2)); Move-To $far $y ([int]($ms / 2)); $t1 = Now-Ms
        Start-Sleep -Milliseconds 1000
        "flyover $Arg`: über den Rand und zurück in $($t1 - $t0) ms"; Stop-StageLog $t0
    }
    # Die Kante entlang über die Marken hinweg, -Arg "left~200~800~180" (Seite, von y, bis y, ms).
    'flyalong' {
        $p = $Arg.Split('~'); $x = if ($p[0] -eq 'left') { 2 } else { ($W - 3) }
        Go-Away 200; Start-Sleep -Milliseconds 700; Move-To $x ([int]$p[1]) 120; Start-Sleep -Milliseconds 50
        Start-StageLog; $t0 = Now-Ms
        Move-To $x ([int]$p[2]) ([int]$p[3]); $t1 = Now-Ms; Go-Away 60
        Start-Sleep -Milliseconds 1000
        "flyalong $Arg`: Kante entlang in $($t1 - $t0) ms, dann weg"; Stop-StageLog $t0
    }
    # Zeiger auf die Marke und dort ruhen lassen, -Arg "x~y~name".
    'dwell' {
        $p = $Arg.Split('~')
        Go-Away 200; Start-Sleep -Milliseconds 700
        Start-StageLog; Start-Sleep -Milliseconds 60
        Move-To ([int]$p[0]) ([int]$p[1]) 60; $t0 = Now-Ms
        Start-Sleep -Milliseconds 250; Shot "$($p[2])-1-nach-250ms"
        Start-Sleep -Milliseconds 650; Shot "$($p[2])-2-nach-900ms"
        "dwell $Arg`: Zeiger angekommen bei 0 ms"; Stop-StageLog $t0
    }
    # Zeiger auf das Stück der Marke, das in Ruhe herausschaut, und gleich klicken, -Arg "x~y".
    'clickopen' {
        $p = $Arg.Split('~')
        Go-Away 200; Start-Sleep -Milliseconds 700
        Start-StageLog; Start-Sleep -Milliseconds 60
        [Probe]::PhysicalPixels(); [Mouse]::SetCursorPos([int]$p[0], [int]$p[1]) | Out-Null; Start-Sleep -Milliseconds 60
        $t0 = Now-Ms; [Mouse]::Down(); Start-Sleep -Milliseconds 40; [Mouse]::Up()
        Start-Sleep -Milliseconds 600; Shot 'clickopen'
        "clickopen $Arg`: Klick bei 0 ms"; Stop-StageLog $t0; Report 'clickopen'
    }
    # Offen halten und zwischen Marke und Karte pendeln, -Arg "left~516~name".
    'markcard' {
        $p = $Arg.Split('~'); $y = [int]$p[1]
        $mx = if ($p[0] -eq 'left') { 6 } else { ($W - 7) }; $cx = if ($p[0] -eq 'left') { 220 } else { ($W - 220) }
        Go-Away 200; Start-Sleep -Milliseconds 700; Move-To $mx $y 100; Start-Sleep -Milliseconds 900
        [Probe]::Start("$Out\$($p[2])-events.jsonl")
        Start-StageLog; $t0 = Now-Ms
        for ($i = 0; $i -lt 4; $i++) {
            Move-To $cx $y 150; Start-Sleep -Milliseconds 350
            if ($i -eq 1) { Shot "$($p[2])-auf-karte" }
            Move-To $mx $y 150; Start-Sleep -Milliseconds 250
            if ($i -eq 1) { Shot "$($p[2])-auf-marke" }
        }
        [Probe]::Stop()
        "markcard $Arg`: viermal Karte und Marke im Wechsel ab 0 ms"; Stop-StageLog $t0
        $ev = Get-Content "$Out\$($p[2])-events.jsonl" | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.cls -eq 'AgentDeckThumb' -and $_.ev -in 'show', 'hide' }
        "  Vorschau-Bild gezeigt/versteckt: $(@($ev | Where-Object ev -eq 'show').Count)/$(@($ev | Where-Object ev -eq 'hide').Count)"
    }
    # Ein Klick: -Arg "x~y~name"; danach darf nichts gezogen und nichts zurückgeholt sein.
    'single' {
        $p = $Arg.Split('~')
        Move-To ([int]$p[0]) ([int]$p[1]) 250; Start-Sleep -Milliseconds 120
        Start-StageLog; $t0 = Now-Ms
        [Mouse]::Down(); Start-Sleep -Milliseconds 60; [Mouse]::Up()
        Start-Sleep -Milliseconds 1200; Shot "$($p[2])"
        "single $Arg`: Klick bei 0 ms"; Stop-StageLog $t0; Report $p[2]
    }
    # Doppelklick: -Arg "ziel~seite~name". Ziel `mark` (Marke in Ruhe), `card` (Kopf der
    # Karte) oder `title` (Zusammenfassung); Seite left|right; die Marke ist die erste der Seite.
    'dbl' {
        $p = $Arg.Split('~'); $what = $p[0]; $side = $p[1]; $n = $p[2]
        $sel = ".standby-mark[data-side=$side]"
        $mx = if ($side -eq 'left') { 2 } else { ($W - 3) }
        Go-Away 150; Start-Sleep -Milliseconds 700
        $m = Stage-Point $sel
        if ($what -eq 'mark') {
            Move-To $mx $m[1] 250; Start-Sleep -Milliseconds 80
        } else {
            Move-To $mx $m[1] 250; Start-Sleep -Milliseconds 900
            $c = Stage-Point $(if ($what -eq 'title') { '.standby-card-title' } else { '.standby-card-id' })
            Move-To $c[0] $c[1] 250; Start-Sleep -Milliseconds 900
        }
        Shot "$n-0-vorher"; "vorher: $(Reading-Order)"
        [Probe]::Start("$Out\$n-events.jsonl")
        Start-StageLog; $t0 = Now-Ms; [Probe]::Mark('doppelklick') | Out-Null
        Double-Click
        Shot-Burst $n $t0 900
        Start-Sleep -Milliseconds 1500; [Probe]::Mark('ruhe') | Out-Null; [Probe]::Stop()
        Go-Away 150; Start-Sleep -Milliseconds 400; Shot "$n-9-nachher"
        "dbl $Arg`: Doppelklick bei 0 ms"; Stop-StageLog $t0
        "nachher: $(Reading-Order)"; Report $n
    }
    # Griff: Zeiger in die freie Griffzone und dort ruhen lassen, -Arg Slot. Fotos nach 300 und 1100 ms.
    'grip-rest' {
        $slot = if ($Arg) { $Arg } else { "${L}2" }; $g = Grip-Of $slot
        Go-Away; Start-Sleep -Milliseconds 500
        Start-StageLog; Start-Sleep -Milliseconds 60
        Move-To $g[0] $g[1] 200; $t0 = Now-Ms
        Start-Sleep -Milliseconds 300; Shot 'grip-rest-1-nach-300ms'
        Start-Sleep -Milliseconds 800; Shot 'grip-rest-2-nach-1100ms'
        "grip-rest $slot`: Zeiger in der Griffzone bei 0 ms"; Stop-StageLog $t0
    }
    # Griff: waagrecht durch die Griffzone, ohne zu ruhen, -Arg "Slot~ms" (500 px in ms; nicht
    # näher als 60 px an den Fensterrändern, dort läge der Auslösestreifen der Ablage).
    'grip-pass' {
        $p = $Arg.Split('~'); $slot = $p[0]; $ms = if ($p.Count -gt 1) { [int]$p[1] } else { 700 }
        $r = (Get-Agents)[$slot]; $y = $r.T + 16; $c = [int](($r.L + $r.R) / 2)
        $x0 = [Math]::Max($c - 250, $r.L + 60); $x1 = [Math]::Min($c + 250, $r.R - 60)
        Go-Away; Move-To $x0 ($y + 250) 200; Move-To $x0 $y 150; Start-Sleep -Milliseconds 200
        Start-StageLog; $t0 = Now-Ms
        Move-To $x1 $y $ms; $t1 = Now-Ms; Move-To $x1 ($y + 250) 100
        Start-Sleep -Milliseconds 1000
        "grip-pass $Arg`: von x $x0 nach $x1 durch die Zone in $($t1 - $t0) ms"; Stop-StageLog $t0
    }
    # Griff des Panels oben entlang verschieben (`dock_along`, Anfang des Griffs in Pixeln;
    # leer = Mitte) und das Deck neu starten.
    'dock-along' {
        $f = Join-Path $DeckDir 'deck_settings.json'
        $s = Get-Content $f -Raw | ConvertFrom-Json
        if ($Arg) { $s | Add-Member -NotePropertyName dock_along -NotePropertyValue ([int]$Arg) -Force } else { $s.PSObject.Properties.Remove('dock_along') }
        [IO.File]::WriteAllText($f, ($s | ConvertTo-Json -Depth 8 -Compress))
        Start-Deck; Start-Sleep 4; Go-Away; Start-Sleep 1; Report "dock-along $Arg"
    }
    # Griff unter dem Panel: Deck oben ausklappen (-Arg x des Panelgriffs, sonst Mitte), Zeiger
    # auf dem Panel über der Griffzone eines Fensters der obersten Reihe ruhen lassen. Es darf
    # kein Griff kommen.
    'grip-panel' {
        $hx = if ($Arg) { [int]$Arg } else { $MidX }
        Go-Away; Start-Sleep -Milliseconds 300
        Move-To $hx 2 300; Start-Sleep -Milliseconds 900
        $v = ((Eval-Stage "JSON.stringify([screenX, screenY, outerWidth, outerHeight].map(n => Math.round(n * devicePixelRatio)))" 'panel') | ConvertFrom-Json).result.result.value | ConvertFrom-Json
        $pl = $v[0]; $pr = $v[0] + $v[2]; "  Panel: x $pl..$pr, y $($v[1])..$($v[1] + $v[3])"
        # Das Fenster der obersten Reihe, dessen Griffzone (200 breit) das Panel schneidet.
        $a = Get-Agents
        $slot = $a.Keys | Where-Object { $c = ($a[$_].L + $a[$_].R) / 2; $a[$_].T -lt 50 -and $c + 100 -gt $pl + 20 -and $c - 100 -lt $pr - 20 } | Select-Object -First 1
        if (-not $slot) { throw 'Panel liegt über keiner Griffzone' }
        $r = $a[$slot]; $c = [int](($r.L + $r.R) / 2); $g = @([Math]::Min([Math]::Max($c, $pl + 20), $pr - 20), ($r.T + 16))
        Start-StageLog; Start-Sleep -Milliseconds 60
        Move-To $g[0] $g[1] 300; $t0 = Now-Ms
        Start-Sleep -Milliseconds 1500; Shot 'grip-panel-1-ruht-auf-panel'
        "grip-panel $slot`: Zeiger auf dem Panel über der Griffzone ($($g[0]),$($g[1])) bei 0 ms"; Stop-StageLog $t0
        Go-Away 200; Start-Sleep -Milliseconds 900
    }
    # Chat neben der Karte, -Arg "seite~y1~y2" (Höhe der ersten und zweiten Marke): Ruhen auf
    # der Karte (h), Klick (i), Karte und Vorschau im Wechsel (p), oben (m) und unten (n)
    # heraus, auf die Nachbarmarke (o), Klick auf deren Karte (j), weg vom Rand (l). Je
    # Abschnitt ein Foto; die Vorschau zählt das Ereignisprotokoll (AgentDeckThumb).
    'chatflow' {
        $p = $Arg.Split('~'); $left = $p[0] -eq 'left'; $y1 = [int]$p[1]; $y2 = [int]$p[2]
        function X([int]$d) { if ($left) { $d } else { $W - 1 - $d } }
        function Click-Here { [Mouse]::Down(); Start-Sleep -Milliseconds 50; [Mouse]::Up() }
        function Open-Card([int]$y) { Go-Away 150; Start-Sleep -Milliseconds 300; Move-To (X 3) $y 200; Start-Sleep -Milliseconds 800; Move-To (X 200) $y 150; Start-Sleep -Milliseconds 150 }
        $n = "chat-$($p[0])"
        [Probe]::Start("$Out\$n-events.jsonl"); Start-StageLog; $t0 = Now-Ms
        Open-Card $y1
        [Probe]::Mark('h') | Out-Null; Start-Sleep -Milliseconds 2000; Shot "$n-h-karte-2s"
        [Probe]::Mark('i') | Out-Null; Click-Here; Start-Sleep -Milliseconds 800; Shot "$n-i-klick"
        [Probe]::Mark('p') | Out-Null
        for ($i = 0; $i -lt 3; $i++) { Move-To (X 600) $y1 200; Start-Sleep -Milliseconds 250; if ($i -eq 1) { Shot "$n-p-auf-vorschau" }; Move-To (X 200) $y1 200; Start-Sleep -Milliseconds 250 }
        Move-To (X 600) $y1 150
        [Probe]::Mark('m') | Out-Null; Move-To (X 600) ($y1 - 240) 150; Start-Sleep -Milliseconds 700; Shot "$n-m-oben-raus"
        Open-Card $y1; Click-Here; Start-Sleep -Milliseconds 600; Move-To (X 600) $y1 150
        [Probe]::Mark('n') | Out-Null; Move-To (X 600) ($y1 + 240) 150; Start-Sleep -Milliseconds 700; Shot "$n-n-unten-raus"
        Open-Card $y1; Click-Here; Start-Sleep -Milliseconds 600
        [Probe]::Mark('o') | Out-Null; Move-To (X 4) $y2 200; Start-Sleep -Milliseconds 600; Shot "$n-o-nachbar"
        [Probe]::Mark('j') | Out-Null; Move-To (X 200) $y2 150; Start-Sleep -Milliseconds 150; Click-Here; Start-Sleep -Milliseconds 800; Shot "$n-j-nachbar-klick"
        [Probe]::Mark('l') | Out-Null; Go-Away 200; Start-Sleep -Milliseconds 900; Shot "$n-l-weg"
        [Probe]::Mark('ende') | Out-Null; [Probe]::Stop()
        "chatflow $Arg`: Abschnitte h i p m n o j l"; Stop-StageLog $t0
    }
    default { throw "unbekannter Schritt $Step" }
}
