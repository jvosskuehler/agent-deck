#!/bin/bash
# Bewegungen des Panels messen (guest/motion.ps1, host/motion.py): je Ablauf eine Aufnahme
# von außen, Ergebnis nach <ausgabe>/<label>/<ablauf>/ (motion.json, events, info, Video).
#
#   tools/probe/motion.sh <ausgabe> <label> [ablauf ...]     ohne Ablauf: alle
#   tools/probe/motion.sh ~/messung base panel tip
#
# Vorher einmal `motion.ps1 -Name setup` in der VM (siehe README). Läuft in Git Bash auf
# dem Arbeitsrechner; ssh/scp aus Windows-OpenSSH wie run.sh.
set -euo pipefail
dest=$1; label=$2; shift 2
names=("$@"); [ ${#names[@]} -eq 0 ] && names=(panel tip tiles reorder status accounts idle-open)
VM=${DECK_PROBE_VM:-deck-probe}
PORT=${DECK_PROBE_VNC:-5903}
PROBE_HOST=${DECK_PROBE_HOST:-gpu}
SSH=/c/Windows/System32/OpenSSH/ssh.exe
SCP="/c/Windows/System32/OpenSSH/scp.exe -O"
here=$(cd "$(dirname "$0")" && pwd)
PW='& "C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -File C:\probe\session.ps1 -File C:\probe\motion.ps1'

$SCP -q "$here"/guest/*.ps1 "$here"/guest/Probe.cs "$VM":C:/probe/
$SCP -q "$here"/host/*.py "$PROBE_HOST":deckprobe/
for name in "${names[@]}"; do
    tag="motion-$label-$name"
    out="$dest/$label/$name"
    mkdir -p "$out"
    # Leerlauf braucht kein Video, nur die Kosten.
    if [ "$name" != idle-open ]; then
        $SSH -n "$PROBE_HOST" "mkdir -p ~/deckprobe/runs/$tag; cd ~/deckprobe; rm -f runs/$tag/stop runs/$tag/video.mkv.json; setsid nohup ./venv/bin/python vncrec.py --port $PORT --seconds 90 --stop runs/$tag/stop --out runs/$tag/video.mkv > runs/$tag/rec.log 2>&1 < /dev/null &"
        sleep 1
    fi
    echo "== $tag $(date +%T)"
    $SSH "$VM" "$PW -Params '$name -Out C:\\probe\\out\\$tag' -Wait 150" | tr -d '\r'
    $SCP -q "$VM":C:/probe/out/$tag/events.jsonl "$VM":C:/probe/out/$tag/info.json "$out/"
    if [ "$name" != idle-open ]; then
        $SSH "$PROBE_HOST" "cd ~/deckprobe && touch runs/$tag/stop && for i in \$(seq 1 60); do [ -f runs/$tag/video.mkv.json ] && break; sleep 1; done"
        $SCP -q "$out/events.jsonl" "$PROBE_HOST":deckprobe/runs/$tag/
        $SSH "$PROBE_HOST" "cd ~/deckprobe && ./venv/bin/python motion.py runs/$tag > /dev/null && cat runs/$tag/motion.json" > "$out/motion.json"
        $SCP -q "$PROBE_HOST":deckprobe/runs/$tag/video.mkv "$out/video.mkv"
    fi
done
