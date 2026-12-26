# Startet einen Claude-Agenten in einem Windows-Terminal-Pane, das das Agent Deck
# geoeffnet hat (app/src-tauri/src/terminal/wt_host.rs). Laeuft mit -NoExit: endet claude, bleibt die Shell im
# Pane stehen und laesst sich weiter benutzen.
#
# -Spec ist Base64-JSON aus deck-core wt_spec::launch_spec_for: { slot, state, args,
# account_id?, config_dir?, account? }.
param([Parameter(Mandatory = $true)][string]$Spec)

$s = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Spec)) | ConvertFrom-Json

# 1) Die PID-Datei ZUERST: an ihr erkennt das Deck, dass der Slot lebt. Startzeit dazu,
#    damit eine spaeter neu vergebene PID nicht als dieser Slot durchgeht.
$me = Get-Process -Id $PID
$created = $me.StartTime.ToFileTimeUtc()
$rec = @{ pid = $PID; created = $created; slot = $s.slot } | ConvertTo-Json -Compress
$path = Join-Path $s.state ($s.slot + '.wtpid')
[IO.Directory]::CreateDirectory($s.state) | Out-Null
[IO.File]::WriteAllText($path + '.tmp', $rec)
Move-Item -LiteralPath ($path + '.tmp') -Destination $path -Force

# 2) Den Slot fuer die Hooks (deck-report/deck-statusline lesen AGENT_SLOT). wt.exe kann einem
#    neuen Pane keine Umgebungsvariable mitgeben, darum steht das hier.
$env:AGENT_SLOT = $s.slot
# Herkunftsmarke (deck-core orphans::marker): jeder Prozess, den claude oder seine Werkzeuge
# starten, erbt sie, auch wenn die startende Shell sofort wieder endet. Daran erkennt das
# Deck nach dem Schliessen des Fensters Dev-Server, deren Eltern-Kette gerissen ist.
$env:AGENT_DECK_SHELL = "$PID.$created"

# 3) Saubere Umgebung. Das Deck laeuft oft selbst unter einer Claude-Session und vererbt
#    deren Variablen an jedes Pane: CLAUDE_CODE_CHILD_SESSION schaltet im neuen Agenten
#    das Speichern des Transcripts ab (dann findet --resume nichts), NO_COLOR (setzt
#    Claude fuer seine Werkzeug-Shells) nimmt ihm alle Farben. Die AGENT_DECK_*-Pfade gelten
#    fuer Agenten in WSL: wurde das Deck aus einem solchen gestartet, laese der Hook hier
#    sonst Claudes Ordner der Distro.
foreach ($n in 'CLAUDECODE', 'CLAUDE_CODE_CHILD_SESSION', 'CLAUDE_CODE_SESSION_ID',
               'CLAUDE_CODE_SESSION_ATTENDED', 'CLAUDE_CODE_ENTRYPOINT', 'CLAUDE_CODE_EXECPATH',
               'CLAUDE_CODE_MESSAGING_SOCKET', 'CLAUDE_CODE_MESSAGING_TOKEN', 'NO_COLOR',
               'AGENT_DECK_ACCOUNT', 'AGENT_DECK_ACCOUNT_ID', 'AGENT_DECK_DISTRO', 'AGENT_DECK_MNT',
               'AGENT_DECK_STATE', 'AGENT_DECK_CLAUDE_DIR') {
    Remove-Item "Env:$n" -ErrorAction SilentlyContinue
}
# Das Konto, unter dem dieser Agent laeuft (deck-core accounts): ein weiteres Konto hat
# einen eigenen Konfigurationsordner, den nur diese Variable Claude Code nennt. Fuer das
# Hauptkonto steht nichts in der Spec, dann bleibt alles, wie der Rechner es vorgibt.
# Der Name ist fuer die Statuszeile und kommt nur, wenn das Deck mehrere Konten kennt.
# Unter der Id schreibt die Statuszeile die Auslastung des Kontos mit (state\usage-live).
if ($s.config_dir) { $env:CLAUDE_CONFIG_DIR = $s.config_dir }
if ($s.account) { $env:AGENT_DECK_ACCOUNT = $s.account }
if ($s.account_id) { $env:AGENT_DECK_ACCOUNT_ID = $s.account_id }
# Windows Terminal kann 24-Bit-Farben, sagt es aber nicht an; ohne die Variable rechnet
# Claude seine Farben auf 256 herunter.
$env:COLORTERM = 'truecolor'

# Die Zeile mit Arbeitern und Subagents unter der Eingabe (app_paths.rs MOD_DIR). Eigene
# Ordner des Nutzers bleiben davor stehen.
$mod = Join-Path $PSScriptRoot 'mod\arbeiter-zeile'
if (Test-Path -LiteralPath $mod) {
    $dirs = @("$env:CLAUDE_CODE_PLUGIN_DIRS" -split ';' | Where-Object { $_ -and $_ -ne $mod }) + $mod
    $env:CLAUDE_CODE_PLUGIN_DIRS = $dirs -join ';'
}

# 4) claude mit den Argumenten aus dem Deck (Modell, beim Neustart --resume). Gibt es
#    auf diesem Rechner eine Settings-Datei nur fuer die Terminal-Agenten (etwa ein Theme
#    passend zum Profil "Agent Deck"), kommt sie per --settings dazu. Der Installer legt
#    sie an (deck-setup look, Theme "custom:papier"). Claudes Ordner wie ueberall im Deck:
#    CLAUDE_CONFIG_DIR, sonst ~\.claude.
$argv = @()
if ($s.args) { $argv = @($s.args) }
$claudeDir = $env:CLAUDE_CONFIG_DIR
if (-not $claudeDir) { $claudeDir = Join-Path $HOME '.claude' }
$wtSettings = Join-Path $claudeDir 'agent-deck-wt.settings.json'
if (Test-Path -LiteralPath $wtSettings) { $argv = @('--settings', $wtSettings) + $argv }
# Der Installer von Claude Code legt claude.exe nach ~\.local\bin, traegt den Ordner aber
# nicht immer in den PATH ein; der Installer des Decks nimmt es dort trotzdem an.
$claudeExe = 'claude'
if (-not (Get-Command claude -ErrorAction SilentlyContinue)) {
    $local = Join-Path $HOME '.local\bin\claude.exe'
    if (Test-Path -LiteralPath $local) { $claudeExe = $local }
}
# Wie claude endete, fuers Protokoll des Decks (deck-core claude::exit_reason). Eine alte
# Datei gilt nur fuer das claude davor.
$exitFile = Join-Path $s.state ($s.slot + '.exit')
Remove-Item -LiteralPath $exitFile -Force -ErrorAction SilentlyContinue
$begin = [DateTime]::UtcNow
$global:LASTEXITCODE = $null
& $claudeExe @argv
$ended = @{ code = $LASTEXITCODE; seconds = [Math]::Round(([DateTime]::UtcNow - $begin).TotalSeconds, 1) }
try { [IO.File]::WriteAllText($exitFile, ($ended | ConvertTo-Json -Compress)) } catch { }
