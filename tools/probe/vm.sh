# Welche Test-VM misst, für run.sh, reanalyze.sh und videos.sh (per Punkt geladen).
#
#   DECK_PROBE_HOST   SSH-Ziel des KVM-Hosts, auf dem die VM läuft (Vorgabe gpu)
#   DECK_PROBE_VM     VM (Vorgabe deck-probe)
#   DECK_PROBE_VNC    VNC-Port der VM; ohne Angabe fragt das Skript libvirt
#
# Arbeitsordner auf dem Host: ~/deckprobe für deck-probe, sonst ~/deckprobe-<VM>, mit
# der venv von ~/deckprobe. So messen zwei VMs gleichzeitig, ohne sich Läufe oder
# Auswerteskripte zu überschreiben.
PROBE_HOST=${DECK_PROBE_HOST:-gpu}
VM=${DECK_PROBE_VM:-deck-probe}
if [ "$VM" = deck-probe ]; then HOSTDIR=deckprobe; else HOSTDIR=deckprobe-$VM; fi
if [ -z "${DECK_PROBE_VNC:-}" ]; then
    # Die Nummer vergibt libvirt bei jedem Start neu (autoport): ":18" = 5918.
    display=$(/c/Windows/System32/OpenSSH/ssh.exe "$PROBE_HOST" "virsh -c qemu:///system vncdisplay $VM 2>/dev/null" | tr -d '\r' | sed -n 's/.*:\([0-9]*\)$/\1/p' | head -1)
    PORT=$((5900 + ${display:-3}))
else
    PORT=$DECK_PROBE_VNC
fi
/c/Windows/System32/OpenSSH/ssh.exe "$PROBE_HOST" "mkdir -p ~/$HOSTDIR/runs; [ -e ~/$HOSTDIR/venv ] || ln -s ~/deckprobe/venv ~/$HOSTDIR/venv" >/dev/null 2>&1 || true
