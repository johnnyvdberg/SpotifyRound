#!/usr/bin/env bash
# On the Pi: run the in-app benchmark by itself, with the machine made ready for
# figures that can be trusted, and put everything back. No tap needed.
#
#   deploy/benchmark.sh                    the build in target/pi (deploy/fetch-pi-build.sh),
#                                          or the installed one if there is none
#   deploy/benchmark.sh --fetch            fetch CI's build of HEAD first
#   deploy/benchmark.sh --installed        the build the kiosk runs
#   deploy/benchmark.sh --against OLD.json compare with that report, not the last whole one
#   deploy/benchmark.sh BINARY
#
# It runs the benchmark AS the kiosk (a runtime drop-in on its service: the same
# display session, environment and compositor), so nothing else is on the GPU:
#
#   - refuses to start while the Pi throttles, and waits for other work to end;
#   - holds the lock the other benchmarks take, so two never run at once;
#   - turns the fan up to full speed, then waits for the Pi to cool;
#   - watches the temperature and the throttling flags, and stops at MAX_C or as
#     soon as the Pi throttles;
#   - prints the report's figures beside the last run's (deploy/benchmark-report.py),
#     and says so if anything makes them doubtful.
#
# The CPU governor is left as the kiosk has it, which is what is being measured.
# The fan and the kiosk are put back however it ends, also on Ctrl-C or a dropped
# connection; a reboot clears whatever is left. Needs sudo without a password
# (or type it at the start). Takes about ten minutes.
#
# KIOSK=cage-kiosk (the service), COOL_C=50, MAX_C=80, LIMIT_S=1800. CORES=DIR
# keeps a core dump there if the app crashes (large; the kernel's core_pattern
# has to be a plain file name).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
KIOSK=${KIOSK:-cage-kiosk}
COOL_C=${COOL_C:-50}
MAX_C=${MAX_C:-80}
LIMIT_S=${LIMIT_S:-1800}
CORES=${CORES:+$(realpath -e "$CORES")}
installed=$root/target/release/spotify-round

die() { echo "benchmark: $*" >&2; exit 1; }
say() { echo "$(date +%T) $*"; }

bin=''
against=()
while (($#)); do
    case $1 in
        --fetch) "$here/fetch-pi-build.sh"; bin=$root/target/pi/spotify-round ;;
        --installed) bin=$installed ;;
        --against) (($# > 1)) || die "--against needs a report"
            against=(--against "$(realpath -e "$2")"); shift ;;
        -h | --help) sed -n '2,/^set -e/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit ;;
        -*) die "unknown option $1 (see --help)" ;;
        *) bin=$1 ;;
    esac
    shift
done
if [[ -z $bin ]]; then
    bin=$root/target/pi/spotify-round
    [[ -x $bin ]] || bin=$installed
fi
bin=$(realpath -e "$bin")
[[ $bin != *[[:space:]]* ]] || die "the path $bin has a space in it"
[[ -x $bin ]] || die "$bin is not a program"
"$bin" benchmark --help > /dev/null 2>&1 || die "$bin is too old: it has no \`benchmark\` command"
commit=$(cat "$(dirname "$bin")/COMMIT" 2> /dev/null || true)

command -v vcgencmd > /dev/null || die "this is not a Raspberry Pi (no vcgencmd)"
systemctl cat "$KIOSK" > /dev/null 2>&1 || die "no service $KIOSK (set KIOSK=)"
# (`sudo -v` asks for a password even of those who need none for commands.)
sudo -n true 2> /dev/null || sudo -v || die "needs sudo"
zone=/sys/class/thermal/thermal_zone0
celsius() { echo $(($(< $zone/temp) / 1000)); }
throttled() { vcgencmd get_throttled | cut -d= -f2; }
# The low four bits are now; the rest is what has happened since the Pi started.
before=$(throttled)
(((before & 0xf) == 0)) || die "the Pi is throttling now ($before): check its power supply and cooling"
((before == 0)) || say "note: the Pi has throttled since it started ($before)"

exec 9> /tmp/nautilus-bench.lock
flock -n 9 || { say "waiting for another benchmark to end"; flock 9; }

# What is changed, to be put back.
dropin=/run/systemd/system/$KIOSK.service.d
conf=$dropin/benchmark.conf
was_active=$(systemctl is-active "$KIOSK" || true)
trips=()
restore() {
    trap - EXIT
    trap '' INT TERM HUP
    set +e
    for t in "${trips[@]}"; do echo "${t#* }" | sudo -n tee "${t%% *}" > /dev/null; done
    sudo -n rm -f "$conf"
    sudo -n rmdir "$dropin" 2> /dev/null
    sudo -n systemctl daemon-reload
    sudo -n systemctl reset-failed "$KIOSK" 2> /dev/null
    if [[ $was_active == active ]]; then
        sudo -n systemctl restart "$KIOSK"
        sleep 2
        say "the kiosk is $(systemctl is-active "$KIOSK") again, the fan back on its own steps"
    else
        sudo -n systemctl stop "$KIOSK"
        say "the kiosk is stopped, as it was"
    fi
}
trap restore EXIT
trap 'exit 130' INT TERM HUP

sudo -n systemctl stop "$KIOSK"

# The fan, full on from well below where the benchmark keeps the Pi.
at=35000
for type in "$zone"/trip_point_*_type; do
    [[ $(< "$type") == active ]] || continue
    trip=${type%_type}_temp
    trips+=("$trip $(< "$trip")")
    echo $at | sudo -n tee "$trip" > /dev/null 2>&1 || say "note: the fan's steps cannot be changed"
    at=$((at + 1000))
done
((${#trips[@]})) || say "note: no fan to turn up"

# Cool, and nothing else at work: the load of the last seconds, not the average
# of the last minute, which still has what this stopped in it.
busy() {
    local a b
    a=($(head -1 /proc/stat)); sleep 2; b=($(head -1 /proc/stat))
    local total=0 idle=$((b[4] - a[4] + b[5] - a[5])) i
    for i in 1 2 3 4 5 6 7 8; do total=$((total + b[i] - a[i])); done
    echo $((100 * (total - idle) / total))
}
say "cooling to $COOL_C °C (now $(celsius) °C)"
for ((i = 0; i < 90; i++)); do
    load=$(busy)
    (($(celsius) <= COOL_C && load <= 10)) && break
done
(($(celsius) <= COOL_C)) || say "note: still $(celsius) °C; starting all the same"
((load <= 10)) || {
    say "note: other programs keep the CPU ${load}% busy; the figures may suffer:"
    ps -eo pcpu,comm --sort=-pcpu | sed -n 2,4p
}

sudo -n mkdir -p "$dropin"
printf '[Service]\nExecStart=\nExecStart=/usr/bin/cage -- %s benchmark\nRestart=no\nUnsetEnvironment=%s\n' \
    "$bin" "SPOTIFY_ROUND_SCENE SPOTIFY_ROUND_SEED SPOTIFY_ROUND_FULL_SPEED SPOTIFY_ROUND_PROFILE" |
    sudo -n tee "$conf" > /dev/null
[[ -z $CORES ]] || printf 'LimitCORE=infinity\nWorkingDirectory=%s\n' "$CORES" | sudo -n tee -a "$conf" > /dev/null
sudo -n systemctl daemon-reload
started=$(date +%s)
sudo -n systemctl start "$KIOSK"
say "running ${commit:+commit ${commit:0:9}, }$bin"
say "this takes about ten minutes; leave the screen alone"

hottest=0
stopped=''
last=''
while [[ $(systemctl is-active "$KIOSK") =~ ^(active|activating|deactivating)$ ]]; do
    sleep 3
    sudo -n true # kept fresh, to put things back with
    c=$(celsius)
    ((c > hottest)) && hottest=$c
    now=$(throttled)
    if (((now & 0xf) != 0)); then stopped="the Pi throttled ($now)"; fi
    if ((c > MAX_C)); then stopped="the Pi reached $c °C"; fi
    if (($(date +%s) - started > LIMIT_S)); then stopped="it was not done in $LIMIT_S s"; fi
    if [[ -n $stopped ]]; then
        sudo -n systemctl stop "$KIOSK"
        break
    fi
    # The scene it is at, as it gets there.
    scene=$(journalctl -t cage --since "@$started" -o cat --no-pager 2> /dev/null |
        sed 's/\x1b\[[0-9;]*m//g' | grep -oE 'benchmark step scene=[A-Za-z]+' | tail -1 | cut -d= -f2 || true)
    if [[ -n $scene && $scene != "$last" ]]; then
        say "$scene ($c °C)"
        last=$scene
    fi
done
after=$(throttled)
# Read before the kiosk is started again; 128 and over is a signal (139 a crash).
code=$(systemctl show -p ExecMainStatus --value "$KIOSK")
[[ -z $stopped ]] || die "stopped: $stopped"

# Its report is beside the config of whoever the kiosk runs as.
user=$(systemctl show -p User --value "$KIOSK")
home=$(getent passwd "${user:-$USER}" | cut -d: -f6)
dir=${SPOTIFY_ROUND_CONFIG_DIR:-$home/.config/spotify-round}/diagnostics
report=$(find "$dir" -name 'bench-*.json' -newermt "@$started" 2> /dev/null | sort | tail -1)
if [[ -z $report ]]; then
    journalctl -t cage --since "@$started" -o cat --no-pager | tail -15 >&2
    die "it wrote no report and ended with status $code$( ((code < 128)) || echo " (it crashed: signal $((code - 128)))"); the last of its log is above"
fi
say "done; at most $hottest °C, throttling flags $after"
echo
status=0
python3 -I "$here/benchmark-report.py" "$report" "${against[@]}" || status=$?
[[ $after == "$before" ]] || { echo "DOUBTFUL: the Pi throttled during the run ($before, then $after)"; status=1; }
echo
exit $status
