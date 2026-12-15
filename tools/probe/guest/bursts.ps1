# Abläufe „mehrere neue Chats schnell hintereinander“ und „neuer Chat mitten in einem
# anderen Ablauf“ für scenario.ps1 (per Punkt geladen, nach deck.ps1).
#
# Jeder Klick geht wie ein Klick auf ＋ über `invoke` an die Oberfläche. Ins Ergebnis
# (info.json) kommen die Klickzeiten (ms auf der Uhr des Protokolls), die erwartete
# Endlage je Block und wann jede neue Attrappe das erste Mal gezeichnet hat. Ob am Ende
# so viele Fenster wie Klicks stehen und in Klickreihenfolge, rechnet host/analyze.py.

# Ausgangslage je Ablauf: Agenten im Heimat-Block, ein zweiter Block, Ablage an.
$BurstSetup = @{
    'burst'        = @{ count = 0 }
    'burst-half'   = @{ count = 2 }
    'burst-two'    = @{ count = 1; second = 1 }
    'open-open'    = @{ count = 2 }
    'close-open'   = @{ count = 3 }
    'reorder-open' = @{ count = 3 }
    'open-reorder' = @{ count = 3 }
    'open-standby' = @{ count = 3; park = 2 }
}

# Zweiter Block für `burst-two`: ein weiterer Ordner mit Repo, vor dem Start des Decks
# eingetragen (die Team-Ausgabe legt von sich aus nur den Heimat-Block an).
function Set-SecondBlock([bool]$On) {
    $hostsFile = Join-Path $DeckDir 'wt_hosts.json'
    $bindFile = Join-Path $DeckDir 'bindings.json'
    $h = Get-Content $hostsFile -Raw | ConvertFrom-Json
    $b = if (Test-Path $bindFile) { Get-Content $bindFile -Raw | ConvertFrom-Json } else { [pscustomobject]@{} }
    $has = [bool]$h.PSObject.Properties['B']
    if ($has -eq $On) { return $false }
    # Agenten des Blocks erst schließen: ohne Block schaute das Deck nicht mehr hin, und
    # ihre Fenster stünden in jedem späteren Ablauf herum.
    if (-not $On) {
        $reachable = try { [bool](Get-PanelTarget) } catch { $false }
        if (-not $reachable) { Start-Deck; Start-Sleep 3 }
        Set-AgentCount 'B' 0 | Out-Null
    }
    if ($On) {
        New-Item -ItemType Directory -Force C:\Repos\zweit\.git | Out-Null
        $h | Add-Member -NotePropertyName B -NotePropertyValue 'C:\Repos\zweit' -Force
        $b | Add-Member -NotePropertyName B -NotePropertyValue 'zweit' -Force
    } else {
        $h.PSObject.Properties.Remove('B'); $b.PSObject.Properties.Remove('B')
    }
    Get-Process agent-deck, deck-watchdog -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500
    [IO.File]::WriteAllText($hostsFile, ($h | ConvertTo-Json -Compress))
    [IO.File]::WriteAllText($bindFile, ($b | ConvertTo-Json -Compress))
    return $true
}

# Ausgangslage eines Burst-Ablaufs. Liefert die Slots, die danach sichtbar sein sollen.
function Initialize-Burst([string]$Name, [string]$L) {
    $cfg = $BurstSetup[$Name]
    $restart = Set-SecondBlock ([bool]$cfg.second)
    $reachable = try { [bool](Get-PanelTarget) } catch { $false }
    if ($restart -or -not $reachable) { Start-Deck; Start-Sleep 3 }
    # Geparkte erst zurück ins Raster: Set-AgentCount zählt nur sichtbare.
    if (Test-Path (Join-Path $DeckDir 'standby.json')) {
        Remove-Item (Join-Path $DeckDir 'standby.json'); Start-Deck; Start-Sleep 3
    }
    Set-AgentCount $L $cfg.count | Out-Null
    if ($cfg.second) { Set-AgentCount 'B' $cfg.second | Out-Null }
    if ($cfg.count -gt 0) {
        Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = @(1..$cfg.count | ForEach-Object { "$L$_" }) } | Out-Null
        Start-Sleep 2
        Invoke-Deck 'focus_slot' @{ slot = "${L}1" } | Out-Null
    }
    $want = @(if ($cfg.count -gt 0) { 1..$cfg.count | ForEach-Object { "$L$_" } })
    if ($cfg.second) { $want += @(1..$cfg.second | ForEach-Object { "B$_" }) }
    if ($cfg.park) {
        # Wegdrücken mit Strg+Alt+Links aus dem Fenster heraus (standby.ps1, `keys`).
        $p = "$L$($cfg.park)"
        Invoke-Deck 'focus_slot' @{ slot = $p } | Out-Null; Start-Sleep 1
        [Probe]::Keys(@(0x11, 0x12, 0x25)); Start-Sleep 3
        $want = @($want | Where-Object { $_ -ne $p })
        Invoke-Deck 'focus_slot' @{ slot = "${L}1" } | Out-Null
    }
    $want
}

# Ein Klick auf ＋ in Block `$Letter`; Zeit vor dem Aufruf auf der Uhr des Protokolls.
function Invoke-Plus([string]$Letter) {
    $t = [Probe]::Now()
    $utc = [DateTime]::UtcNow.Ticks
    Invoke-Deck 'create_agent' @{ letter = $Letter } | Out-Null
    [ordered]@{ letter = $Letter; t = [math]::Round($t, 1); utc = $utc }
}

# Klicks im Abstand `$GapMs` (ab Beginn des vorigen), so wie ein Mensch schnell klickt.
function Invoke-Clicks([string[]]$Letters, [int]$GapMs) {
    $out = @()
    foreach ($w in $Letters) {
        $start = [Probe]::Now()
        $out += Invoke-Plus $w
        $rest = $GapMs - ([Probe]::Now() - $start)
        if ($rest -gt 0) { Start-Sleep -Milliseconds ([int]$rest) }
    }
    $out
}

# Nächster freier Slot-Name je Block, wie das Deck ihn vergibt (größte Nummer + 1).
function Get-NextNumber([string]$Letter) {
    $nums = @(Get-ChildItem (Join-Path $DeckDir 'state') -Filter "$Letter*.wtpid" | ForEach-Object { [int]($_.BaseName.Substring(1)) })
    $nums += @([Probe]::AgentTitles() | Where-Object { $_ -match "^$Letter\d+$" } | ForEach-Object { [int]$_.Substring(1) })
    ($nums | Measure-Object -Maximum).Maximum + 1
}

# Der Ablauf selbst (Phase `run`, nach der Marke). Liefert die Felder für info.json.
function Invoke-Burst([string]$Name, [string]$L) {
    $rows = (Get-Agents)
    $lying = @($rows.Keys | Where-Object { $_ -like "$L*" } | Sort-Object { $rows[$_].T }, { $rows[$_].L })
    $next = @{ $L = (Get-NextNumber $L); 'B' = (Get-NextNumber 'B') }
    $newName = { param($w) $n = "$w$($next[$w])"; $next[$w]++; $n }
    $expect = [ordered]@{ $L = $lying }
    $clicks = @()
    [Probe]::Mark($Name) | Out-Null
    switch ($Name) {
        'burst' { $clicks = Invoke-Clicks @($L, $L, $L, $L, $L) 400 }
        'burst-half' { $clicks = Invoke-Clicks @($L, $L, $L, $L) 450 }
        'burst-two' {
            $expect['B'] = @('B1')
            $clicks = Invoke-Clicks @($L, 'B', $L, 'B', $L) 400
        }
        'open-open' { $clicks = Invoke-Clicks @($L, $L) 300 }
        'close-open' {
            $clicks = Invoke-Clicks @($L) 300
            Invoke-Deck 'close_slot' @{ slot = "${L}2" } | Out-Null
            $expect[$L] = @($lying | Where-Object { $_ -ne "${L}2" })
        }
        'reorder-open' {
            $clicks = Invoke-Clicks @($L) 300
            $order = @("${L}3", "${L}1", "${L}2")
            Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = $order } | Out-Null
            $expect[$L] = $order
        }
        'open-reorder' {
            $order = @("${L}3", "${L}1", "${L}2")
            Invoke-Deck 'reorder_tiles' @{ letter = $L; slots = $order } | Out-Null
            Start-Sleep -Milliseconds 100
            $clicks = Invoke-Clicks @($L) 0
            $expect[$L] = $order
        }
        'open-standby' { $clicks = Invoke-Clicks @($L) 0 }
    }
    foreach ($c in $clicks) {
        $c.slot = & $newName $c.letter
        $expect[$c.letter] = @($expect[$c.letter]) + $c.slot
    }
    $want = @($expect.Values | ForEach-Object { $_ }) | Where-Object { $_ }
    $settled = Wait-Agents $want 25
    Start-Sleep 4
    foreach ($c in $clicks) {
        $f = "C:\probe\ready\$($c.slot).txt"
        if (Test-Path $f) { $c.ready_ms = [math]::Round(([long](Get-Content $f) - $c.utc) / 10000) }
    }
    [ordered]@{ clicks = $clicks; expect = $expect; settled = $settled; titles = @([Probe]::AgentTitles()) }
}
