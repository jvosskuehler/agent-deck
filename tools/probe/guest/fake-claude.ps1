# Attrappe für Claude Code im Messstand (tools/probe/README.md). Liegt als claude.ps1 im
# PATH der Test-VM; wt_agent.ps1 startet sie wie das echte `claude`.
#
# Verhält sich für das Deck wie ein Agent: Vollbild-Oberfläche im alternativen Puffer,
# zeichnet nach jeder Größenänderung neu (wie Claude Code mit Ink), meldet einen Zustand
# in die Zustandsdatei (Statusring in Farbe). Dazu zwei Marken für die Auswertung: ein
# Block oben links und einer unten rechts in der Farbe des Slots. Aus ihrer Lage im Video
# folgen Ort und Größe des Fensters in jedem Bild, ohne dass der Glow am Rand stört.
# Wann die erste Zeichnung stand, steht in C:\probe\ready\<slot>.txt (UTC-Ticks).
#
# Für die Konten-Abläufe (accounts.ps1): jeder Aufruf steht mit Argumenten,
# CLAUDE_CONFIG_DIR, AGENT_DECK_ACCOUNT und AGENT_DECK_ACCOUNT_ID in C:\probe\launch\<slot>.jsonl; den Zustand
# gibt C:\probe\status\<slot>.txt vor (idle, done, thinking, waiting), solange es sie gibt;
# die Session kommt aus `--resume <id>`, sonst ist sie neu. `claude auth login` wartet,
# bis im Konto-Ordner eine .credentials.json liegt (die legt der Ablauf hin).
#
# Für hängende Umzüge: solange C:\probe\quiet\<slot>.txt liegt, meldet die Attrappe
# nichts (ein echtes claude meldet nur bei Ereignissen, nach `--resume` gar nicht; die
# Zustandsdatei schreibt dann der Ablauf selbst, accounts.ps1). C:\probe\fail\<slot>.txt
# lässt ein `--resume` sofort scheitern. Ein echtes claude ist ein Kindprozess der Shell,
# die Attrappe läuft in ihr: darum hält sie ein stilles Kind (ping), an dem das Deck
# sieht, dass in der Shell etwas läuft; C:\probe\bg\<slot>.txt startet ein zweites
# (Hintergrundbefehl des Agenten).
function Write-Launch([string]$name) {
    $rec = [ordered]@{ utc = [DateTime]::UtcNow.ToString('o'); pid = $PID; args = @($script:args); config_dir = $env:CLAUDE_CONFIG_DIR; account = $env:AGENT_DECK_ACCOUNT; account_id = $env:AGENT_DECK_ACCOUNT_ID }
    New-Item -ItemType Directory -Force C:\probe\launch | Out-Null
    Add-Content "C:\probe\launch\$name.jsonl" ($rec | ConvertTo-Json -Compress)
}
# Ein Aufruf ohne Oberfläche (`claude -p`) hat hier nichts zu zeichnen.
if ($args -contains '-p') { exit 0 }
if ($args.Count -ge 2 -and $args[0] -eq 'auth' -and $args[1] -eq 'login') {
    Write-Launch 'login'
    $dir = if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $HOME '.claude' }
    'Attrappe: warte auf die Anmeldung (.credentials.json) ...'
    for ($i = 0; $i -lt 1200 -and -not (Test-Path (Join-Path $dir '.credentials.json')); $i++) { Start-Sleep -Milliseconds 500 }
    if (Test-Path (Join-Path $dir '.credentials.json')) { exit 0 } else { exit 1 }
}
# Hintergrund-Chats (`/bg`): eine Datei wie die echte unter ~\.claude\sessions, deren Prozess
# lebt. `claude stop <job>` beendet ihn, vorher scheitert ein `--resume` seiner Session.
function Get-Background([scriptblock]$Match) {
    foreach ($f in Get-ChildItem (Join-Path $HOME '.claude\sessions\*.json') -ErrorAction SilentlyContinue) {
        $s = Get-Content $f.FullName -Raw | ConvertFrom-Json
        if ($s.kind -eq 'bg' -and (Get-Process -Id $s.pid -ErrorAction SilentlyContinue) -and (& $Match $s)) { return $s }
    }
}
if ($args[0] -eq 'stop') {
    Write-Launch 'stop'
    $job = [string]$args[1]
    $s = Get-Background { param($x) $x.jobId -eq $job }
    if (-not $s) { "No job $job (Attrappe)"; exit 1 }
    Stop-Process -Id $s.pid -Force
    Remove-Item (Join-Path $HOME ".claude\sessions\$($s.pid).json") -ErrorAction SilentlyContinue
    exit 0
}
$slot = $env:AGENT_SLOT
if (-not $slot) { $slot = 'X0' }
Write-Launch $slot
# C:\probe\slow\<slot>.txt mit Sekunden: so lange erst nach dem Start loslegen (Umzug bleibt sichtbar "unterwegs").
if (Test-Path "C:\probe\slow\$slot.txt") { Start-Sleep ([int](Get-Content "C:\probe\slow\$slot.txt" -Raw).Trim()) }
$resume = [Array]::IndexOf($args, '--resume')
if ($resume -ge 0 -and (Test-Path "C:\probe\fail\$slot.txt")) {
    "No conversation found with session ID: $($args[$resume + 1]) (Attrappe)"
    exit 1
}
if ($resume -ge 0) {
    $sid = [string]$args[$resume + 1]
    if (Get-Background { param($x) $x.sessionId -eq $sid }) { 'That session is running in the background (Attrappe)'; exit 1 }
}
function Start-Quiet { Start-Process ping -ArgumentList '-n', '100000', '127.0.0.1' -WindowStyle Hidden }
Start-Quiet
$background = $false
$session = if ($resume -ge 0 -and $resume + 1 -lt $args.Count) { [string]$args[$resume + 1] } else { [guid]::NewGuid().ToString() }
$n = 0
[int]::TryParse(($slot -replace '\D', ''), [ref]$n) | Out-Null
# Markenfarben je Slot-Nummer: weit weg von Statusfarben, Glow-Gold und Desktop-Magenta.
$palette = @(@(30, 60, 230), @(200, 30, 30), @(20, 160, 160), @(120, 40, 200), @(110, 90, 20), @(0, 0, 0), @(60, 60, 140), @(150, 150, 150))
$c = $palette[($n - 1) % $palette.Count]
$e = [char]27
$mark = "$e[48;2;$($c[0]);$($c[1]);$($c[2])m"
# Ring blau (arbeitet); nur Slot 2 wartet (orange), damit die Sprung-Taste ein Ziel hat.
$status = if ($n -eq 2) { 'waiting' } else { 'thinking' }
$stateDir = Join-Path $env:LOCALAPPDATA 'claude-agent-deck\state'

$statusFile = "C:\probe\status\$slot.txt"
$cwd = (Get-Location).Path | ConvertTo-Json

function Write-State {
    $path = Join-Path $stateDir "$slot.json"
    $ts = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() / 1000.0
    $now = $status
    if (Test-Path "C:\probe\quiet\$slot.txt") { return }
    if (Test-Path $statusFile) { $now = (Get-Content $statusFile -Raw).Trim() }
    # `prompt` gesetzt: für das Deck hat dieser Agent ein Gespräch, das sich fortsetzen lässt.
    $json = '{"slot":"' + $slot + '","status":"' + $now + '","ts":' + $ts.ToString([Globalization.CultureInfo]::InvariantCulture) +
        ',"session_id":"' + $session + '","prompt":"Attrappe","cwd":' + $cwd + '}'
    try { [IO.File]::WriteAllText("$path.tmp", $json); Move-Item -LiteralPath "$path.tmp" -Destination $path -Force -ErrorAction Stop } catch {}
}

function Draw([int]$w, [int]$h) {
    $sb = [Text.StringBuilder]::new()
    [void]$sb.Append("$e[0m$e[2J$e[H")
    # Wie die Statuszeile von deck-statusline: der Kontoname, unter dem dieses claude läuft.
    $who = if ($env:AGENT_DECK_ACCOUNT) { "  ·  $env:AGENT_DECK_ACCOUNT" } else { '' }
    [void]$sb.Append("$e[1;3H$e[0m✻ Claude Code (Attrappe) $slot$who")
    [void]$sb.Append("$e[2;3H$e[2m  /help für Hilfe, ${w}x${h} Zeichen$e[0m")
    for ($i = 0; $i -lt [Math]::Min(12, $h - 14); $i++) {
        $line = "● Zeile ${i}: Lorem ipsum dolor sit amet, consectetur adipiscing elit"
        [void]$sb.Append("$e[$(7 + $i);3H" + $line.Substring(0, [Math]::Min($line.Length, $w - 4)))
    }
    # Marken: oben links (Zeile 4, Spalte 6) und unten rechts (fünf Zeilen über dem Ende),
    # beide gut 60 Pixel vom Rand: dort färbt der Glow eines Nachbarn nicht mehr.
    foreach ($row in 0, 1) {
        [void]$sb.Append("$e[$(4 + $row);6H$mark        $e[0m")
        [void]$sb.Append("$e[$($h - 5 + $row);$($w - 13)H$mark        $e[0m")
    }
    # Eingabefeld wie bei Claude.
    [void]$sb.Append("$e[$($h - 2);1H$e[2m" + ('─' * $w) + "$e[0m")
    [void]$sb.Append("$e[$($h - 1);1H> ")
    [Console]::Out.Write($sb.ToString())
    [Console]::Out.Flush()
}

# C:\probe\scrollback\<slot>.txt mit einer Zahl n: erst n nummerierte Zeilen im normalen
# Puffer, dann ohne alternativen Puffer weiter, damit das Terminal etwas zum Scrollen hat.
$scrollFile = "C:\probe\scrollback\$slot.txt"
if (Test-Path $scrollFile) {
    $lines = [int](Get-Content $scrollFile -Raw).Trim()
    [Console]::Out.Write(((1..$lines | ForEach-Object { "Verlauf $slot {0:d3} ----------------------------------------" -f $_ }) -join "`n") + "`n")
    [Console]::Out.Write("$e[?25l")
} else {
    [Console]::Out.Write("$e[?1049h$e[?25l")
}
$w = 0; $h = 0; $ready = $false; $beat = [Diagnostics.Stopwatch]::StartNew()
Write-State
while ($true) {
    $nw = [Console]::WindowWidth; $nh = [Console]::WindowHeight
    if ($nw -ne $w -or $nh -ne $h) {
        $w = $nw; $h = $nh
        if ($w -gt 20 -and $h -gt 12) { Draw $w $h }
        if (-not $ready) {
            $ready = $true
            New-Item -ItemType Directory -Force C:\probe\ready | Out-Null
            Set-Content "C:\probe\ready\$slot.txt" ([DateTime]::UtcNow.Ticks)
        }
    }
    if ($beat.ElapsedMilliseconds -gt 2000) {
        Write-State; $beat.Restart()
        if (-not $background -and (Test-Path "C:\probe\bg\$slot.txt")) { $background = $true; Start-Quiet }
    }
    Start-Sleep -Milliseconds 30
}
