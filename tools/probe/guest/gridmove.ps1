# Einen Chat im Raster an einen anderen Platz ziehen (Desktop-Sitzung der VM, über
# session.ps1). Ausgangslage wie `standby.ps1 -Step setup -Count 5`.
#
#   gridmove.ps1 -Step move -Arg "A3~320~258~name"   A3 am Griff nach (320, 258) ziehen
#   gridmove.ps1 -Step order -Arg name                nur Lage, Panel und Dateien melden
#
# Je Zug: Foto beim Halten über dem Ziel (Umriss), kurz nach dem Loslassen und in Ruhe,
# Ereignisprotokoll `<name>-events.jsonl` (Marken `los` und `ruhe`), danach Lesereihenfolge
# der Fenster, Kacheln des Panels, slot_order.json und die Plätze in restore.json.
param([Parameter(Mandatory = $true)][string]$Step, [string]$Arg = '')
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
[Mouse]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
$Out = 'C:\probe\out\gridmove'
New-Item -ItemType Directory -Force $Out | Out-Null

# In kleinen Schritten wie ein Mensch (ein Sprung löst kein Hovern aus).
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

function Reading-Order { $a = Get-Agents; ($a.Keys | Sort-Object { $a[$_].T }, { $a[$_].L } | ForEach-Object { $r = $a[$_]; "$_@$($r.L),$($r.T)" }) -join ' ' }

function Report([string]$Name) {
    "${Name}:"
    "  Fenster: $(Reading-Order)"
    $panel = Invoke-Js "window.__TAURI_INTERNALS__.invoke('get_view').then(v => JSON.stringify(v.blocks.filter(b => b.tiles.length).map(b => b.letter + ': ' + b.tiles.map(t => t.slot).join(' ') + ' rows=' + JSON.stringify(b.rows))))"
    "  Panel:   $panel"
    "  slot_order.json: $(Get-Content (Join-Path $DeckDir 'slot_order.json') -Raw -ErrorAction SilentlyContinue)"
    $r = Get-Content (Join-Path $DeckDir 'restore.json') -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json
    if ($r) { "  restore.json: $(($r.chats | Sort-Object pos | ForEach-Object { "$($_.slot)=$($_.pos)" }) -join ' ')" }
    "  standby.json: $(Get-Content (Join-Path $DeckDir 'standby.json') -Raw -ErrorAction SilentlyContinue)"
}

switch ($Step) {
    'move' {
        $p = $Arg.Split('~'); $slot = $p[0]; $x = [int]$p[1]; $y = [int]$p[2]; $n = $p[3]
        $r = (Get-Agents)[$slot]
        if (-not $r) { throw "Fenster $slot nicht sichtbar" }
        $gx = [int](($r.L + $r.R) / 2); $gy = $r.T + 16
        Move-To 960 700 150; Start-Sleep -Milliseconds 300
        Report "$n vorher"
        Move-To $gx $gy 300; Start-Sleep -Milliseconds 1100
        [Probe]::Start("$Out\$n-events.jsonl")
        [Probe]::Mark('griff') | Out-Null
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To ([int](($gx + $x) / 2)) ([int](($gy + $y) / 2)) 400; Start-Sleep -Milliseconds 300
        Move-To $x $y 400; Start-Sleep -Milliseconds 700; Shot "$n-1-ziel"
        [Probe]::Mark('los') | Out-Null
        [Mouse]::Up(); Start-Sleep -Milliseconds 120; Shot "$n-2-los"
        Start-Sleep -Milliseconds 2500
        [Probe]::Mark('ruhe') | Out-Null; [Probe]::Stop()
        Move-To 960 700 150; Start-Sleep -Milliseconds 600; Shot "$n-3-ruhe"
        Report "$n nachher"
    }
    # Gegenprobe im Panel: -Arg "A4~A5~name" zieht die Kachel A4 auf die Stelle von A5.
    'panel' {
        $p = $Arg.Split('~'); $n = $p[2]
        Report "$n vorher"
        Move-To 640 300 150; Move-To 640 2 300; Start-Sleep -Milliseconds 1200
        $js = "JSON.stringify(['$($p[0])', '$($p[1])'].map(s => { const r = document.querySelector('[data-slot=' + s + ']').getBoundingClientRect(); const k = devicePixelRatio; return [Math.round((screenX + r.x + r.width / 2) * k), Math.round((screenY + r.y + r.height / 2) * k)]; }))"
        $pts = (Invoke-Js $js) | ConvertFrom-Json
        Move-To $pts[0][0] $pts[0][1] 300; Start-Sleep -Milliseconds 500
        [Probe]::Start("$Out\$n-events.jsonl")
        [Mouse]::Down(); Start-Sleep -Milliseconds 150
        Move-To $pts[1][0] $pts[1][1] 500; Start-Sleep -Milliseconds 500; Shot "$n-1-ziel"
        [Probe]::Mark('los') | Out-Null
        [Mouse]::Up(); Start-Sleep -Milliseconds 2500
        [Probe]::Mark('ruhe') | Out-Null; [Probe]::Stop(); Shot "$n-2-panel"
        Move-To 960 700 200; Start-Sleep -Milliseconds 1200; Shot "$n-3-ruhe"
        Report "$n nachher"
    }
    'order' { Report $Arg }
    default { throw "unbekannter Schritt $Step" }
}
