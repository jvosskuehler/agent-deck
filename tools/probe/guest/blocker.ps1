# Hält das Herunterfahren auf wie ein Programm mit ungesicherter Arbeit: ein kleines
# Fenster beantwortet WM_QUERYENDSESSION mit FALSE und nennt einen Grund
# (ShutdownBlockReasonCreate), nach -HoldS Sekunden gibt es frei und geht zu. Daneben hält
# es alle 50 ms fest, wann Terminalfenster, Windows Terminal und Deck verschwinden.
# Protokoll: C:\probe\out\restore\blocker.log (UTC mit Millisekunden, wie das Log des Decks). Start über
# restore.ps1 -Step blocker (eigene geplante Aufgabe in der Desktop-Sitzung).
param([int]$HoldS = 160)
$log = 'C:\probe\out\restore\blocker.log'
New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
Remove-Item $log -ErrorAction SilentlyContinue
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Windows.Forms.Primitives, System.Drawing, System.Drawing.Primitives, System.ComponentModel.Primitives, System.Diagnostics.Process, System.Threading.Thread, System.Threading, System.Runtime.InteropServices, System.Console @'
using System; using System.Diagnostics; using System.Runtime.InteropServices; using System.Text;
using System.Threading; using System.Windows.Forms;
public class ShutdownBlocker : Form {
    [DllImport("user32.dll")] static extern bool ShutdownBlockReasonCreate(IntPtr h, [MarshalAs(UnmanagedType.LPWStr)] string r);
    [DllImport("user32.dll")] static extern bool ShutdownBlockReasonDestroy(IntPtr h);
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    static string path; static readonly object gate = new object();
    public static void Log(string t) {
        lock (gate) { System.IO.File.AppendAllText(path, DateTime.UtcNow.ToString("HH:mm:ss.fff") + "Z " + t + Environment.NewLine); }
    }
    static int Terminals() {
        int n = 0;
        EnumWindows((h, l) => { var c = new StringBuilder(64); GetClassName(h, c, 64); if (c.ToString() == "CASCADIA_HOSTING_WINDOW_CLASS") n++; return true; }, IntPtr.Zero);
        return n;
    }
    static int Count(string name) { var p = Process.GetProcessesByName(name); foreach (var x in p) x.Dispose(); return p.Length; }
    static void Watch() {
        string last = "";
        while (true) {
            string now = "terminalfenster=" + Terminals() + " WindowsTerminal=" + Count("WindowsTerminal") + " OpenConsole=" + Count("OpenConsole") + " agent-deck=" + Count("agent-deck");
            if (now != last) { Log(now); last = now; }
            Thread.Sleep(50);
        }
    }
    readonly int holdS; bool asked, released;
    ShutdownBlocker(int holdS) {
        this.holdS = holdS;
        Text = "Messstand hält das Herunterfahren auf";
        Width = 420; Height = 120; StartPosition = FormStartPosition.Manual; Left = 40; Top = 900;
    }
    protected override void WndProc(ref Message m) {
        if (m.Msg == 0x0011) {
            Log("WM_QUERYENDSESSION an den Messstand (lParam=0x" + m.LParam.ToString("x") + ")" + (released ? ", frei" : ", hält auf"));
            if (!released && !asked) {
                asked = true;
                ShutdownBlockReasonCreate(Handle, "Messstand hält das Herunterfahren auf");
                var t = new System.Windows.Forms.Timer { Interval = holdS * 1000 };
                t.Tick += (s, e) => { t.Stop(); released = true; ShutdownBlockReasonDestroy(Handle); Log("freigegeben nach " + holdS + " s, Fenster geht zu"); Close(); };
                t.Start();
            }
            m.Result = released ? (IntPtr)1 : IntPtr.Zero;
            return;
        }
        if (m.Msg == 0x0016) Log("WM_ENDSESSION an den Messstand (wParam=" + m.WParam + ")");
        base.WndProc(ref m);
    }
    public static void Run(string logPath, int holdS) {
        path = logPath;
        Log("Messstand bereit, hält " + holdS + " s auf");
        new Thread(Watch) { IsBackground = false }.Start();
        Application.Run(new ShutdownBlocker(holdS));
        Log("Fenster zu, Beobachtung läuft weiter");
    }
}
'@
[ShutdownBlocker]::Run($log, $HoldS)
