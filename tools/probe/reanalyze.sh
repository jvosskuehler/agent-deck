#!/bin/bash
# Alle Läufe eines Stands auf dem KVM-Host neu auswerten (nach einer Änderung an
# host/analyze*.py) und die metrics.json zurückholen.
#
#   tools/probe/reanalyze.sh <label>
set -euo pipefail
label=$1
SSH=/c/Windows/System32/OpenSSH/ssh.exe
SCP="/c/Windows/System32/OpenSSH/scp.exe -O"
here=$(cd "$(dirname "$0")" && pwd)
. "$here/vm.sh"
repo=$(cd "$here/../.." && pwd)
$SCP -q "$here"/host/*.py "$PROBE_HOST":$HOSTDIR/
runs=$($SSH "$PROBE_HOST" "cd ~/$HOSTDIR/runs && ls -d $label-* 2>/dev/null" | tr -d '\r')
# Nacheinander: jede Auswertung nimmt schon bis zu 24 Kerne, und eine laufende Aufnahme
# (vncrec.py) soll ihren Takt halten.
for r in $runs; do
    $SSH "$PROBE_HOST" "cd ~/$HOSTDIR && nice ./venv/bin/python analyze.py runs/$r > /dev/null 2>&1 || echo 'Auswertung $r gescheitert' >&2"
done
for r in $runs; do
    name=${r#"$label-"}
    mkdir -p "$repo/docs/messung/$label/$name"
    $SCP -q "$PROBE_HOST":$HOSTDIR/runs/$r/metrics.json "$repo/docs/messung/$label/$name/metrics.json"
done
python "$here/host/table.py" "$repo/docs/messung/$label"
