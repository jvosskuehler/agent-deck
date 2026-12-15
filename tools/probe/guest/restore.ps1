# Chats nach einem Neustart des Rechners wiederherstellen, in der Test-VM durchspielen
# (Desktop-Sitzung, über session.ps1). Neu gestartet wird von außen (`shutdown /r`,
# `shutdown /s` und wieder einschalten, `virsh destroy`); dieses Skript stellt die Lage her,
# schließt einzelne Chats wie ein Mensch und hält nach jedem Schritt fest, was da ist.
#
#   restore.ps1 -Step setup                 zwei Blöcke, acht Chats, zweites Konto, zwei weggelegt
#   restore.ps1 -Step close-tile -Arg A4    über die Kachel schließen
#   restore.ps1 -Step close-x -Arg B4       Klick ins Fenster und Alt+F4 (wie das Fensterkreuz)
#   restore.ps1 -Step restart-deck          nur das Deck neu starten (Fenster leben weiter)
#   restore.ps1 -Step report -Arg <name>    Foto nach C:\probe\out\restore\<name>.png und Befund
#   restore.ps1 -Step setup -PerBlock 3     sechs Chats statt acht
#   restore.ps1 -Step new-during            beim Anmelden (RunOnce): zwei neue Agenten, während die Reihe läuft
#   restore.ps1 -Step blocker -Arg 160      ein Fenster hält das Herunterfahren 160 s auf (blocker.ps1)
param([Parameter(Mandatory = $true)][string]$Step, [string]$Arg = '', [int]$PerBlock = 4)
. C:\probe\accounts.ps1
$Out = 'C:\probe\out\restore'
New-Item -ItemType Directory -Force $Out | Out-Null
if (-not ('RestoreProbe' -as [type])) {
    Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class RestoreProbe {
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    /// Alle Agentenfenster, auch versteckte: "Titel=sichtbar|versteckt".
    public static List<string> Terminals() {
        var o = new List<string>();
        EnumWindows((h, l) => {
            var c = new StringBuilder(256); GetClassName(h, c, 256);
            if (c.ToString() == "CASCADIA_HOSTING_WINDOW_CLASS") {
                var t = new StringBuilder(256); GetWindowText(h, t, 256);
                o.Add(t + "=" + (IsWindowVisible(h) ? "sichtbar" : "versteckt"));
            }
            return true;
        }, IntPtr.Zero);
        o.Sort();
        return o;
    }
}
'@
}

function Read-Json([string]$Name) { Get-Content (Join-Path $DeckDir $Name) -Raw -ErrorAction SilentlyContinue }

function Report([string]$Name) {
    Save-Shot "$Out\$Name.png"
    "== $Name $(Get-Date -Format o)"
    "deck: $(@(Get-Process agent-deck -ErrorAction SilentlyContinue).Count) Prozess(e)"
    "fenster: $([RestoreProbe]::Terminals() -join ' ')"
    $a = Get-Agents
    "lage: $(($a.Keys | Sort-Object | ForEach-Object { $r = $a[$_]; "$_=$($r.L),$($r.T),$($r.R),$($r.B)" }) -join ' ')"
    "ablage: $(Read-Json 'standby.json')"
    "konten: $(Read-Json 'slot_account.json')"
    "bloecke: $(Read-Json 'wt_hosts.json')"
    "abbild: $(Read-Json 'restore.json')"
    'aufrufe der Attrappe (Slot utc args config_dir):'
    Get-ChildItem C:\probe\launch -Filter '*.jsonl' -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object {
        $slot = $_.BaseName
        Get-Content $_.FullName | ForEach-Object { $l = $_ | ConvertFrom-Json; "  $slot $($l.utc) [$($l.args -join ' ')] $($l.config_dir)" }
    }
    'log (Wiederherstellen, Sitzung, Agenten):'
    Get-Content (Join-Path $DeckDir 'agent-deck.log') -Tail 400 -ErrorAction SilentlyContinue |
        Where-Object { $_ -match 'Sitzung|wiederhergestellt|Wiederherstellen|Abbild|beim Start|geöffnet|versteckt|beendet|fortgesetzt|Ablage aktiv|Fortsetzen|Name vergeben|schon offen|Konto' } |
        Select-Object -Last 80 | ForEach-Object { "  $_" }
}

function Slots { foreach ($l in 'A', 'B') { for ($i = 1; $i -le $PerBlock; $i++) { "$l$i" } } }

function Wait-Slot([string]$Slot, [int]$TimeoutS = 30) {
    $until = (Get-Date).AddSeconds($TimeoutS)
    while ((Get-Date) -lt $until) {
        if ((Get-Agents).ContainsKey($Slot)) { return }
        Start-Sleep -Milliseconds 300
    }
    throw "Fenster $Slot kam nicht"
}

switch ($Step) {
    'setup' {
        foreach ($d in 'launch', 'status', 'quiet', 'fail', 'bg') { Remove-Item "C:\probe\$d\*" -ErrorAction SilentlyContinue }
        $f = Join-Path $DeckDir 'deck_settings.json'
        $s = Get-Content $f -Raw | ConvertFrom-Json
        $s | Add-Member -NotePropertyName standby_shelf -NotePropertyValue $true -Force
        $s | Add-Member -NotePropertyName dock_edge -NotePropertyValue 'top' -Force
        [IO.File]::WriteAllText($f, ($s | ConvertTo-Json -Depth 8 -Compress))
        # Zweiter Block über einem Repo, wie ihn eine Erweiterung anlegen würde.
        [IO.File]::WriteAllText((Join-Path $DeckDir 'wt_hosts.json'), '{"A":"C:\\Repos","B":"C:\\Repos\\demo"}')
        [IO.File]::WriteAllText((Join-Path $DeckDir 'bindings.json'), '{"A":"Repos","B":"demo"}')
        [Probe]::SetResolution(1920, 1080) | Out-Null
        Start-Deck; Start-Sleep 3
        $id = Invoke-Deck 'add_account'
        Start-Sleep 3
        Complete-SignIn $id 'b@example.org'
        Start-Sleep 6
        foreach ($l in 'A', 'B') {
            for ($i = 1; $i -le $PerBlock; $i++) { Invoke-Deck 'create_agent' @{ letter = $l }; Start-Sleep 4 }
        }
        foreach ($slot in Slots) { Wait-Slot $slot 60 }
        & $PSCommandPath -Step arrange -Arg $id -PerBlock $PerBlock
    }
    # Zustände, zweites Konto für B2, A2 nach links und B3 nach rechts weglegen.
    'arrange' {
        $id = if ($Arg) { $Arg } else { 'a2' }
        foreach ($slot in Slots) { Set-FakeStatus $slot 'idle' }
        Set-FakeStatus 'A1' 'thinking'
        Set-FakeStatus 'B1' 'waiting'
        Invoke-Deck 'set_agent_account' @{ slot = 'B2'; id = $id }
        Start-Sleep 15
        # Weglegen per Taste: Strg+Alt+links bzw. rechts für den Agenten vorn.
        foreach ($p in @(@('A2', 0x25), @('B3', 0x27))) {
            Invoke-Deck 'focus_slot' @{ slot = $p[0] }; Start-Sleep 1
            [Probe]::Keys([uint16[]]@(0x11, 0x12, $p[1])); Start-Sleep 3
        }
        [Probe]::SetCursorPos(960, 700) | Out-Null
        Start-Sleep 3
        Report 'setup'
    }
    'close-tile' { Invoke-Deck 'close_slot' @{ slot = $Arg }; Start-Sleep 4; Report "close-tile-$Arg" }
    'close-x' {
        $r = (Get-Agents)[$Arg]
        if (-not $r) { throw "Fenster $Arg nicht sichtbar" }
        # Die Blöcke liegen übereinander: erst nach vorn holen, sonst trifft der Klick ein
        # anderes Fenster. Ohne Titelleiste dann hinein klicken und Alt+F4 wie am Kreuz.
        Invoke-Deck 'focus_slot' @{ slot = $Arg }; Start-Sleep 1
        [Probe]::Click([int](($r.L + $r.R) / 2), [int](($r.T + $r.B) / 2), $false)
        Start-Sleep -Milliseconds 500
        [Probe]::Keys([uint16[]]@(0x12, 0x73))
        Start-Sleep 4
        Report "close-x-$Arg"
    }
    'restart-deck' { Start-Deck; Start-Sleep 20; Report 'restart-deck' }
    'report' { Report $Arg }
    # Läuft beim Anmelden ohne session.ps1: Ausgabe in Dateien. Die Reihe läuft, sobald die
    # Attrappe das erste `--resume` dieses Starts schreibt.
    'new-during' {
        $log = "$Out\new-during.txt"
        function Mark([string]$t) { Add-Content $log "$(Get-Date -Format 'HH:mm:ss.fff') $t" }
        $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime()
        Mark "angemeldet, Start von Windows $($boot.ToString('o'))"
        # Zeigen und Verstecken der Terminals mitschreiben (weggelegte sollen versteckt aufgehen).
        [Probe]::Start((Join-Path $Out 'fund1-events.jsonl'))
        # Ohne Autostart-Eintrag startet dieser Ablauf das Deck selbst: Windows führt RunOnce
        # so spät aus, dass die Reihe sonst schon fertig wäre.
        if (-not (Get-Process agent-deck -ErrorAction SilentlyContinue)) {
            Start-Process $DeckExe -WorkingDirectory (Split-Path $DeckExe)
            Mark 'Deck gestartet'
        }
        $until = (Get-Date).AddSeconds(180)
        $resumed = $null
        while (-not $resumed -and (Get-Date) -lt $until) {
            $resumed = Get-ChildItem C:\probe\launch -Filter '*.jsonl' -ErrorAction SilentlyContinue | ForEach-Object {
                Get-Content $_.FullName | ForEach-Object { $_ | ConvertFrom-Json } |
                    Where-Object { ([DateTime]$_.utc).ToUniversalTime() -gt $boot -and $_.args -contains '--resume' }
            } | Select-Object -First 1
            if (-not $resumed) { Start-Sleep -Milliseconds 200 }
        }
        if (-not $resumed) { Mark 'kein --resume gesehen'; return }
        Mark "erstes --resume (Attrappe $($resumed.utc)), fenster: $([RestoreProbe]::Terminals() -join ' ')"
        foreach ($l in 'A', 'B') {
            $until = (Get-Date).AddSeconds(20)
            while ($true) {
                try { Invoke-Deck 'create_agent' @{ letter = $l }; Mark "neuer Agent in $l angefordert"; break }
                catch { if ((Get-Date) -gt $until) { Mark "neuer Agent in $l gescheitert: $_"; break }; Start-Sleep -Milliseconds 300 }
            }
        }
        Mark "fenster: $([RestoreProbe]::Terminals() -join ' ')"
        Start-Sleep 60
        Report 'fund1' *> "$Out\fund1.txt"
        [Probe]::Stop()
        Mark 'Befund geschrieben'
    }
    # Herunterfahren wie über das Startmenü: ohne EWX_FORCE darf ein Programm es aufhalten.
    # `shutdown /s /t 0` über SSH kommt als ENDSESSION_CRITICAL an, das hält niemand auf.
    'shutdown-soft' {
        Add-Type @'
using System; using System.Runtime.InteropServices;
public static class SoftShutdown {
    [StructLayout(LayoutKind.Sequential, Pack = 1)] struct Priv { public int Count; public long Luid; public int Attr; }
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr p, int access, out IntPtr t);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool LookupPrivilegeValue(string s, string n, out long l);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool AdjustTokenPrivileges(IntPtr t, bool all, ref Priv p, int len, IntPtr a, IntPtr b);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("user32.dll", SetLastError = true)] static extern bool ExitWindowsEx(uint flags, uint reason);
    public static bool Run() {
        IntPtr t; OpenProcessToken(GetCurrentProcess(), 0x28, out t);
        var p = new Priv { Count = 1, Attr = 2 }; LookupPrivilegeValue(null, "SeShutdownPrivilege", out p.Luid);
        AdjustTokenPrivileges(t, false, ref p, 0, IntPtr.Zero, IntPtr.Zero);
        return ExitWindowsEx(0x1 | 0x8, 0x80000000);
    }
}
'@
        "ExitWindowsEx: $([SoftShutdown]::Run()) $(Get-Date -Format o)"
    }
    'blocker' {
        $cmd = 'C:\probe\start-blocker.cmd'
        Set-Content $cmd "@`"C:\Program Files\PowerShell\7\pwsh.exe`" -NoProfile -ExecutionPolicy Bypass -File C:\probe\blocker.ps1 -HoldS $Arg" -Encoding ASCII
        schtasks /Create /F /TN deckprobe-blocker /SC ONCE /ST 23:59 /IT /RU Administrator /TR $cmd | Out-Null
        schtasks /Run /TN deckprobe-blocker | Out-Null
        Start-Sleep 5
        "blocker: $(@(Get-Process pwsh | Where-Object { $_.MainWindowTitle -like 'Messstand*' }).Count) Fenster"
    }
    default { throw "unbekannter Schritt $Step" }
}
