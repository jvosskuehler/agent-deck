# Hilfen für die Prüfung mehrerer Konten in der Test-VM (tools/probe/README.md,
# „Konten“). Wird per Punkt geladen, in der Desktop-Sitzung (session.ps1). Bedient das Deck
# wie ein Mensch: echte Mausklicks auf Elemente der Oberfläche, Bildschirmfotos in echten
# Pixeln (auch bei 125 %), und stellt die Anmeldung eines Kontos nach, die mit der
# Attrappe nicht laufen kann.
. C:\probe\deck.ps1
Add-Type -AssemblyName System.Drawing

# Bildschirmfoto des ganzen Bildschirms in echten Pixeln.
function Save-Shot([string]$Path) {
    [Probe]::PhysicalPixels()
    $dm = [Probe]::Windows('Progman').Values | Select-Object -First 1
    $w = $dm.R - $dm.L; $h = $dm.B - $dm.T
    $bmp = [Drawing.Bitmap]::new($w, $h)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($dm.L, $dm.T, 0, 0, $bmp.Size)
    $g.Dispose()
    New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
    $bmp.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

# Mitte eines Elements der Oberfläche als Bildschirmpunkt in echten Pixeln. Die WebView
# rechnet in CSS-Pixeln ab der Fensterecke; `screenX`/`devicePixelRatio` tragen Ort und
# Skalierung des Fensters. Liegt das Element außerhalb des Sichtbaren, wird erst gerollt.
function Get-ElementPoint([string]$Selector, [string]$Page = 'panel') {
    $js = "(() => { const e = document.querySelector('$Selector'); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); const k = devicePixelRatio; return [Math.round((screenX + r.x + r.width / 2) * k), Math.round((screenY + r.y + r.height / 2) * k)]; })()"
    $p = Invoke-Js $js $Page
    if (-not $p) { throw "Element $Selector im Fenster $Page nicht gefunden" }
    $p
}

# Die Maus auf ein Element legen (Hover), ohne zu klicken.
function Move-ToElement([string]$Selector, [string]$Page = 'panel') {
    $p = Get-ElementPoint $Selector $Page
    [Probe]::PhysicalPixels()
    [Probe]::SetCursorPos($p[0], $p[1]) | Out-Null
    Start-Sleep -Milliseconds 400
}

# Das eingeklappte Panel öffnen wie ein Mensch: Maus auf den Griff am Rand, warten, bis es
# da ist, dann auf die Leiste. Es bleibt offen, solange die Maus darin liegt.
function Open-Panel {
    [Probe]::PhysicalPixels()
    for ($i = 0; $i -lt 30; $i++) {
        $all = [Probe]::Windows('Tauri Window')
        if ($all.ContainsKey('Tauri Window|Agent Deck')) { break }
        $g = $all['Tauri Window|Agent Deck Griff']
        if ($g) { [Probe]::SetCursorPos([int](($g.L + $g.R) / 2), [int](($g.T + $g.B) / 2)) | Out-Null }
        Start-Sleep -Milliseconds 200
    }
    Start-Sleep -Milliseconds 600
    Move-ToElement '.bar'
}

# Echter Mausklick in die leere Ecke des Panels: schließt eine offene Liste, ohne etwas
# zu treffen (eine Liste darf über Kacheln und Leiste liegen).
function Click-PanelCorner {
    $p = Invoke-Js "(() => { const r = document.querySelector('.panel').getBoundingClientRect(); const k = devicePixelRatio; return [Math.round((screenX + r.right - 6) * k), Math.round((screenY + r.y + 6) * k)]; })()"
    [Probe]::Click($p[0], $p[1], $false)
    Start-Sleep -Milliseconds 400
}

# Echter Mausklick auf ein Element.
function Click-Element([string]$Selector, [string]$Page = 'panel', [switch]$Right) {
    $p = Get-ElementPoint $Selector $Page
    [Probe]::Click($p[0], $p[1], [bool]$Right)
    Start-Sleep -Milliseconds 400
}

# Die Ansicht des Panels, wie die Oberfläche sie bekommt (Kacheln, Konten, Hinweis).
function Get-DeckView { Invoke-Js "window.__TAURI_INTERNALS__.invoke('get_view', {})" }

# Der Attrappe im Slot einen Zustand vorgeben (idle, done, thinking, waiting); sie meldet
# ihn mit ihrem nächsten Takt (2 s).
function Set-FakeStatus([string]$Slot, [string]$Status) {
    New-Item -ItemType Directory -Force C:\probe\status | Out-Null
    Set-Content "C:\probe\status\$Slot.txt" $Status
}

# Die Attrappe im Slot verstummen lassen und ihre letzte Meldung selbst schreiben, wie ein
# Hook sie hinterlässt: `Fields` überschreibt Felder der Zustandsdatei (status, ts,
# transcript). Die Attrappe meldet sonst alle 2 s neu, ein echtes claude nur bei Ereignissen.
function Set-FakeReport([string]$Slot, [hashtable]$Fields) {
    New-Item -ItemType Directory -Force C:\probe\quiet | Out-Null
    Set-Content "C:\probe\quiet\$Slot.txt" 1
    Start-Sleep -Milliseconds 2500
    $path = Join-Path $DeckDir "state\$Slot.json"
    $st = Get-Content $path -Raw | ConvertFrom-Json -AsHashtable
    foreach ($k in $Fields.Keys) { $st[$k] = $Fields[$k] }
    [IO.File]::WriteAllText("$path.tmp", ($st | ConvertTo-Json -Compress))
    Move-Item -LiteralPath "$path.tmp" -Destination $path -Force
}

# Den Chat im Slot in sein Limit laufen lassen, wie Claude Code es hinterlässt: die letzte
# Meldung des Hooks sagt „arbeitet“ und bleibt stehen (kein `Stop`), das Transcript endet
# mit der Fehlermeldung der API. Mit -Prompted kam danach noch eine Frage: er arbeitet wieder.
function Set-FakeLimit([string]$Slot, [switch]$Prompted) {
    $now = [DateTimeOffset]::UtcNow.AddSeconds(3)
    $iso = { param($t) $t.UtcDateTime.ToString("yyyy-MM-ddTHH:mm:ss.fff'Z'") }
    $asked = if ($Prompted) { $now.AddSeconds(2) } else { $now.AddSeconds(-1) }
    $lines = @(
        @{ type = 'user'; isSidechain = $false; timestamp = (& $iso $now.AddSeconds(-2)); message = @{ role = 'user'; content = 'Weiter' } },
        @{ type = 'assistant'; isSidechain = $false; timestamp = (& $iso $now); isApiErrorMessage = $true; error = 'rate_limit'; apiErrorStatus = 429
           message = @{ role = 'assistant'; content = @(@{ type = 'text'; text = "You've hit your 5-hour limit" }) } },
        @{ type = 'cost-state' }
    ) | ForEach-Object { $_ | ConvertTo-Json -Compress -Depth 5 }
    New-Item -ItemType Directory -Force C:\probe\transcript | Out-Null
    $transcript = "C:\probe\transcript\$Slot.jsonl"
    [IO.File]::WriteAllLines($transcript, $lines)
    Set-FakeReport $Slot @{ status = 'thinking'; ts = $asked.ToUnixTimeMilliseconds() / 1000.0; transcript = $transcript }
}

# Vorgaben eines Slots wegnehmen (Zustand, Verstummen, Transcript, Hintergrundbefehl, Scheitern).
function Clear-Fake([string]$Slot) {
    foreach ($d in 'status', 'quiet', 'bg', 'fail') { Remove-Item "C:\probe\$d\$Slot.txt" -ErrorAction SilentlyContinue }
    Remove-Item "C:\probe\transcript\$Slot.jsonl" -ErrorAction SilentlyContinue
}

# Der Attrappe im Slot einen Hintergrundbefehl geben (ein weiteres Kind ihrer Shell).
function Start-FakeBackground([string]$Slot) {
    New-Item -ItemType Directory -Force C:\probe\bg | Out-Null
    Set-Content "C:\probe\bg\$Slot.txt" 1
}

# Das nächste `--resume` im Slot scheitert sofort (wie ein Konto, das nicht fortsetzen darf).
function Set-FakeResumeFails([string]$Slot) {
    New-Item -ItemType Directory -Force C:\probe\fail | Out-Null
    Set-Content "C:\probe\fail\$Slot.txt" 1
}

# Aufrufe der Attrappe in einem Slot (oder `login`): Argumente, Konto-Ordner, Kontoname.
function Get-Launches([string]$Name) {
    $f = "C:\probe\launch\$Name.jsonl"
    if (Test-Path $f) { Get-Content $f | ForEach-Object { $_ | ConvertFrom-Json } }
}

# Ordner eines weiteren Kontos.
function Get-AccountDir([string]$Id) { Join-Path $DeckDir "accounts\$Id" }

# Die Anmeldung eines Kontos nachstellen: was `claude auth login` in seinem Ordner
# hinterlässt, mit erfundenen Tokens. Abfragen der Nutzung scheitern damit, wie gewollt.
function Complete-SignIn([string]$Id, [string]$Mail) {
    $dir = Get-AccountDir $Id
    $cred = @{ claudeAiOauth = @{ accessToken = "sk-ant-oat01-attrappe-$Id"; refreshToken = "sk-ant-ort01-attrappe-$Id"; expiresAt = [DateTimeOffset]::UtcNow.AddHours(8).ToUnixTimeMilliseconds(); scopes = @('user:inference', 'user:profile'); subscriptionType = 'max' } }
    [IO.File]::WriteAllText((Join-Path $dir '.credentials.json'), ($cred | ConvertTo-Json -Depth 4))
    $path = Join-Path $dir '.claude.json'
    $json = if (Test-Path $path) { Get-Content $path -Raw | ConvertFrom-Json -AsHashtable } else { @{} }
    $json['oauthAccount'] = @{ emailAddress = $Mail }
    [IO.File]::WriteAllText($path, ($json | ConvertTo-Json -Depth 20))
}

# Einträge eines Ordners mit ihrer Art (Junction, SymbolicLink, HardLink oder eigen) und
# ihrem Ziel: zeigt, was im Konto-Ordner verknüpft ist.
function Get-Links([string]$Dir) {
    Get-ChildItem -LiteralPath $Dir -Force | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; kind = if ($_.LinkType) { $_.LinkType } else { 'eigen' }; target = ($_.Target -join ',') }
    }
}

# Der Nutzung eines Kontos Zahlen geben (Prozent Session und Woche): schreibt den Cache,
# den sonst der Poller füllt, mit einem nächsten Abruf erst in einer Stunde. So lassen
# sich Ampelfarben, der Hinweis bei vollem Konto und „Von selbst wechseln“ ansehen.
# Mit -Fable kommt das Wochenlimit des Modells dazu (wie die API es meldet: `limits` mit
# `weekly_scoped`), -AgeMin macht den Wert alt (matt), -ExpiredSession lässt die Session
# schon zurückgesetzt sein (keine Zahl mehr).
function Set-FakeUsage([string]$Id, [int]$Session, [int]$Week, [string]$Mail = 'a@example.org', [int]$Fable = -1, [int]$AgeMin = 0, [switch]$ExpiredSession) {
    $dir = Join-Path $env:LOCALAPPDATA 'claude-usage'
    if ($Id -ne 'main') { $dir = Join-Path $dir "accounts\$Id" }
    New-Item -ItemType Directory -Force $dir | Out-Null
    $now = [DateTimeOffset]::UtcNow
    $sessionReset = if ($ExpiredSession) { $now.AddMinutes(-5) } else { $now.AddHours(3) }
    $data = [ordered]@{
        five_hour = [ordered]@{ utilization = $Session; resets_at = $sessionReset.ToString('o') }
        seven_day = [ordered]@{ utilization = $Week; resets_at = $now.AddDays(4).ToString('o') }
    }
    if ($Fable -ge 0) {
        $limit = { param($kind, $group, $p, $at, $scope) [ordered]@{ kind = $kind; group = $group; percent = $p; severity = $null; resets_at = $at.ToString('o'); is_active = $false; scope = $scope } }
        $data['limits'] = @(
            (& $limit 'session' 'session' $Session $sessionReset $null),
            (& $limit 'weekly_all' 'weekly' $Week $now.AddDays(4) $null),
            (& $limit 'weekly_scoped' 'weekly' $Fable $now.AddDays(4) @{ model = @{ id = $null; display_name = 'Fable' }; surface = $null })
        )
    }
    $cache = [ordered]@{
        data = $data
        data_ts = $now.AddMinutes(-$AgeMin).ToUnixTimeMilliseconds() / 1000.0; error = $null
        next_ts = $now.AddHours(1).ToUnixTimeMilliseconds() / 1000.0; n429 = 0; interval = 300.0; account = $Mail
    }
    [IO.File]::WriteAllText((Join-Path $dir 'usage.json'), ($cache | ConvertTo-Json -Depth 5 -Compress))
}
