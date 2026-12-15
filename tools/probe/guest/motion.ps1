# Bewegungen des Panels selbst messen (tools/probe/README.md, „Bewegungen“): Ein- und
# Ausklappen, Tooltip, Kacheln kommen und gehen, Umsortieren, Zustandswechsel, Kontenliste.
# In der Desktop-Sitzung (session.ps1). Schreibt <Out>\events.jsonl mit Marken und, als
# Notiz `roi`, die Fläche in echten Pixeln, in der sich etwas bewegen darf; die
# Auswertung macht host/motion.py am Video von außen.
#
#   motion.ps1 -Name setup                 zwei Konten, Agenten A1..A3, alle ruhig
#   motion.ps1 -Name panel -Out C:\probe\out\motion-base-panel
param(
    [Parameter(Mandatory = $true)][ValidateSet('setup', 'panel', 'tip', 'tiles', 'reorder', 'status', 'accounts', 'idle-open')][string]$Name,
    [string]$Out = "C:\probe\out\motion-$Name"
)
. C:\probe\accounts.ps1
$L = Get-HomeLetter
# Ein Punkt weit weg vom Panel (rechts angedockt), auf einem Agentenfenster.
$Away = @(300, 600)

function Get-DeckWindow([string]$Title) {
    [Probe]::Windows('Tauri Window')["Tauri Window|$Title"]
}

function Note-Roi([string]$What, $Rect, [int]$Pad = 40) {
    if (-not $Rect) { return }
    [Probe]::Note((@{ roi = $What; l = $Rect.L - $Pad; t = $Rect.T - $Pad; r = $Rect.R + $Pad; b = $Rect.B + $Pad } | ConvertTo-Json -Compress))
}

function Move-Cursor([int[]]$P) {
    [Probe]::PhysicalPixels()
    [Probe]::SetCursorPos($P[0], $P[1]) | Out-Null
}

function Close-Panel {
    Move-Cursor $Away
    Start-Sleep -Milliseconds 1200
}

if ($Name -eq 'setup') {
    foreach ($d in 'status', 'quiet', 'fail', 'bg') { Remove-Item "C:\probe\$d\*" -ErrorAction SilentlyContinue }
    [Probe]::SetResolution(1920, 1080) | Out-Null
    [Probe]::SetScaleStep(0) | Out-Null
    $reachable = try { [bool](Get-PanelTarget) } catch { $false }
    if (-not $reachable) { Start-Deck; Start-Sleep 3 }
    if (@((Get-DeckView).accounts).Count -lt 2) {
        $id = Invoke-Deck 'add_account'
        Start-Sleep 3
        Complete-SignIn $id 'b@example.org'
        Start-Sleep 6
        Set-FakeUsage 'main' 34 61 'a@example.org'
        Set-FakeUsage $id 12 40 'b@example.org'
    }
    # Das Terminal der Anmeldung bleibt nach dem Ende der Attrappe offen und zählte sonst
    # als Agent.
    if (-not ('W.U' -as [type])) {
        Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t); [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);'
    }
    foreach ($t in @((Get-Agents).Keys | Where-Object { $_ -like 'Claude *' })) {
        [W.U]::PostMessage([W.U]::FindWindow('CASCADIA_HOSTING_WINDOW_CLASS', $t), 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    }
    Start-Sleep 2
    Set-AgentCount $L 3
    Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = @("${L}1", "${L}2", "${L}3") }
    foreach ($s in 1..3) { Set-FakeStatus "$L$s" 'idle' }
    Invoke-Deck 'focus_slot' @{ slot = "${L}1" }
    Start-Sleep 4
    Close-Panel
    "setup: $((Get-Agents).Keys -join ','), Konten $(@((Get-DeckView).accounts).Count)"
    return
}

New-Item -ItemType Directory -Force $Out | Out-Null
Close-Panel
# Lage der Dinge vorher holen: Aufrufe über DevTools brauchen je 100 ms und mehr.
Open-Panel
$panel = Get-DeckWindow 'Agent Deck'
$tileA1 = Get-ElementPoint ".tile[data-slot=`"${L}1`"]"
$tileA2 = Get-ElementPoint ".tile[data-slot=`"${L}2`"]"
$bar = Get-ElementPoint '.bar-spacer'
$accBtn = try { Get-ElementPoint '.acc-btn' } catch { $null }
if ($Name -eq 'panel') { Close-Panel }
$grip = Get-DeckWindow 'Agent Deck Griff'
$before = Get-Cost
[Probe]::Start("$Out\events.jsonl")
[Probe]::Note((@{ utc_ticks = [DateTime]::UtcNow.Ticks; name = $Name } | ConvertTo-Json -Compress))
Note-Roi 'panel' $panel 60
Start-Sleep -Milliseconds 1500
[Probe]::Mark('start') | Out-Null
Start-Sleep -Milliseconds 700

switch ($Name) {
    'panel' {
        $g = if ($grip) { @([int](($grip.L + $grip.R) / 2), [int](($grip.T + $grip.B) / 2)) } else { $bar }
        foreach ($i in 1..3) {
            [Probe]::Mark("open$i") | Out-Null
            Move-Cursor $g
            Start-Sleep -Milliseconds 350
            Move-Cursor $bar
            Start-Sleep -Milliseconds 1100
            [Probe]::Mark("close$i") | Out-Null
            Move-Cursor $Away
            Start-Sleep -Milliseconds 1400
        }
    }
    'tip' {
        [Probe]::Mark('tip-on') | Out-Null
        Move-Cursor $tileA1
        Start-Sleep -Milliseconds 1400
        Note-Roi 'tooltip' (Get-DeckWindow 'Agent Deck Tooltip') 10
        [Probe]::Mark('tip-move') | Out-Null
        Move-Cursor $tileA2
        Start-Sleep -Milliseconds 1400
        Note-Roi 'tooltip' (Get-DeckWindow 'Agent Deck Tooltip') 10
        [Probe]::Mark('tip-off') | Out-Null
        Move-Cursor $bar
        Start-Sleep -Milliseconds 1000
    }
    'tiles' {
        [Probe]::Mark('tile-new') | Out-Null
        Invoke-Deck 'create_agent' @{ letter = $L } | Out-Null
        Start-Sleep 6
        Note-Roi 'panel' (Get-DeckWindow 'Agent Deck') 60
        $new = @((Get-Agents).Keys | Where-Object { $_ -like "$L*" -and $_ -notin "${L}1", "${L}2", "${L}3" }) | Select-Object -First 1
        [Probe]::Mark('tile-close') | Out-Null
        if ($new) { Invoke-Deck 'close_slot' @{ slot = $new } | Out-Null }
        Start-Sleep 6
    }
    'reorder' {
        [Probe]::Mark('reorder') | Out-Null
        Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = @("${L}3", "${L}1", "${L}2") } | Out-Null
        Start-Sleep 2.5
        [Probe]::Mark('reorder-back') | Out-Null
        Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = @("${L}1", "${L}2", "${L}3") } | Out-Null
        Start-Sleep 2.5
    }
    'status' {
        # Die Attrappe meldet im 2-s-Takt: der Wechsel fällt irgendwo in die ersten 2 s.
        [Probe]::Mark('to-done') | Out-Null
        Set-FakeStatus "${L}2" 'done'
        Start-Sleep 4.5
        [Probe]::Mark('to-idle') | Out-Null
        Set-FakeStatus "${L}2" 'idle'
        Start-Sleep 4.5
    }
    'accounts' {
        if (-not $accBtn) { throw 'Kontoknopf fehlt (nur ein Konto?)' }
        foreach ($i in 1..2) {
            [Probe]::Mark("acc-open$i") | Out-Null
            [Probe]::Click($accBtn[0], $accBtn[1], $false)
            Start-Sleep -Milliseconds 1300
            Note-Roi 'accounts' (Get-DeckWindow 'Agent Deck Konten') 10
            [Probe]::Mark("acc-close$i") | Out-Null
            [Probe]::Keys(@(0x1B))
            Start-Sleep -Milliseconds 1300
            Move-Cursor $bar
        }
    }
    'idle-open' {
        Start-Sleep 30
    }
}
[Probe]::Mark('end') | Out-Null
Start-Sleep -Milliseconds 500
[Probe]::Stop()
$after = Get-Cost
Close-Panel
[ordered]@{ name = $Name; before = $before; after = $after } | ConvertTo-Json -Depth 4 | Set-Content "$Out\info.json"
"motion ${Name} fertig"
