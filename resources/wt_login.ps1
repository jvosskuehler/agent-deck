# Meldet ein Claude-Konto an: laeuft in einem eigenen Fenster von Windows Terminal, das das
# Agent Deck geoeffnet hat (app/src-tauri/src/accounts/accounts.rs, "Konto hinzufuegen" und
# "Anmelden"). Claude Code haelt je Konfigurationsordner eine Anmeldung; steht in der Spec
# ein Ordner, landet die Anmeldung dort, sonst beim Hauptkonto.
#
# -Spec ist Base64-JSON aus deck-core wt_spec::login_spec: { account, lang, config_dir? }.
param([Parameter(Mandatory = $true)][string]$Spec)

$s = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Spec)) | ConvertFrom-Json
$en = $s.lang -eq 'en'

# Saubere Umgebung wie im Startskript der Agenten: das Deck laeuft oft selbst unter einer
# Claude-Session und vererbt deren Variablen.
foreach ($n in 'CLAUDECODE', 'CLAUDE_CODE_CHILD_SESSION', 'CLAUDE_CODE_SESSION_ID',
               'CLAUDE_CODE_SESSION_ATTENDED', 'CLAUDE_CODE_ENTRYPOINT', 'CLAUDE_CODE_EXECPATH',
               'CLAUDE_CODE_MESSAGING_SOCKET', 'CLAUDE_CODE_MESSAGING_TOKEN', 'NO_COLOR',
               'AGENT_SLOT', 'AGENT_DECK_SHELL', 'AGENT_DECK_ACCOUNT', 'AGENT_DECK_ACCOUNT_ID') {
    Remove-Item "Env:$n" -ErrorAction SilentlyContinue
}
if ($s.config_dir) { $env:CLAUDE_CONFIG_DIR = $s.config_dir }

if ($en) { Write-Host "Agent Deck: sign in the account '$($s.account)'. The browser opens." }
else { Write-Host "Agent Deck: Konto '$($s.account)' anmelden. Der Browser geht auf." }
Write-Host ''
& claude auth login
Write-Host ''
if ($LASTEXITCODE -eq 0) {
    if ($en) { Write-Host 'Done. You can close this window.' }
    else { Write-Host 'Fertig. Dieses Fenster kann zu.' }
}
else {
    if ($en) { Write-Host 'The sign-in did not finish. Try again from the settings of Agent Deck.' }
    else { Write-Host 'Die Anmeldung wurde nicht abgeschlossen. In den Einstellungen des Agent Decks erneut versuchen.' }
}
