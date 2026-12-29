# Sourced by scripts/check-installers.sh, in its shell and in its order:
# the tray icons: per instance on Windows, one menu on every platform, autostart.

# ----------------------------------------- the tray icon, per instance, on Windows
#
# HANDOVER §8 0f: provision.ps1 starts scripts/itsanas-tray.ps1 at logon through
# a Startup shortcut per node, and clean.ps1 -Instance NAME removes that one.
# provision.ps1 cannot run here (it installs, registers a task, opens a store),
# so the two expressions that decide the shortcut -- its name and its
# arguments -- are read out of the script as written and evaluated for
# instances a, b and the default node. Then clean.ps1 -Instance b -Yes runs for
# real against a throwaway LOCALAPPDATA, USERPROFILE and Startup folder holding
# the three shortcuts. The failures this catches: an icon started without
# -Instance shows the default node's state under another account's name, and
# a clean that globs takes a sibling's icon away. Instance names are prefixed
# zz-check- so the task lookup clean.ps1 makes on a Windows machine cannot
# match a real node. What this cannot see: that the icon draws.

if command -v pwsh >/dev/null 2>&1; then
    tray=$(mktemp -d)
    trayroot=$tray
    command -v cygpath >/dev/null 2>&1 && trayroot=$(cygpath -w "$tray")
    cat > "$tray/check.ps1" <<'PS'
param([string]$Repo, [string]$Root)
$ErrorActionPreference = 'Stop'
$tokens = $null; $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile(
    (Join-Path $Repo 'install/provision.ps1'), [ref]$tokens, [ref]$errors)
function Get-Right([string]$Name) {
    $found = @($ast.FindAll({ param($n)
        $n -is [System.Management.Automation.Language.AssignmentStatementAst] -and
        $n.Left.Extent.Text -eq "`$$Name" }, $true))
    if ($found.Count -ne 1) { throw "provision.ps1 assigns `$$Name $($found.Count) times, expected once" }
    return $found[0].Right.Extent.Text
}
$nameCode = Get-Right 'trayShortcutName'
$argsCode = Get-Right 'trayArguments'
$trayInstalled = 'C:\installed\itsanas-tray.ps1'
$failures = @()
$startup = Join-Path $Root 'startup'
New-Item -ItemType Directory -Force -Path $startup, (Join-Path $Root 'local'), (Join-Path $Root 'profile') | Out-Null
$names = @{}
foreach ($Instance in @('', 'zz-check-a', 'zz-check-b')) {
    $name = Invoke-Expression $nameCode
    $arguments = Invoke-Expression $argsCode
    $names[$Instance] = $name
    if ($arguments -notlike '--headless powershell.exe *') { $failures += "icon for '$Instance' is not started through conhost --headless: $arguments" }
    if ($arguments -notlike "* -File `"$trayInstalled`"*") { $failures += "icon for '$Instance' does not run the installed tray script: $arguments" }
    if ($Instance -and $arguments -notmatch " -Instance $([regex]::Escape($Instance))$") {
        $failures += "icon for instance $Instance is started without -Instance $Instance, so it shows another node: $arguments"
    }
    if (-not $Instance -and $arguments -match '-Instance') { $failures += "the default node's icon names an instance: $arguments" }
    Set-Content -LiteralPath (Join-Path $startup $name) -Value 'shortcut'
}
if (@($names.Values | Sort-Object -Unique).Count -ne 3) {
    $failures += "two nodes share one shortcut name, so one provision overwrites the other's icon: $($names.Values -join ', ')"
}
$env:LOCALAPPDATA = Join-Path $Root 'local'
$env:USERPROFILE = Join-Path $Root 'profile'
$env:ITSANAS_STARTUP_DIR = $startup
Remove-Item Env:\ITSANAS_HOME -ErrorAction SilentlyContinue
$out = & pwsh -NoProfile -File (Join-Path $Repo 'install/clean.ps1') -Instance zz-check-b -Yes 2>&1
if ($LASTEXITCODE -ne 0) { $failures += "clean.ps1 -Instance zz-check-b -Yes failed: $out" }
if (Test-Path -LiteralPath (Join-Path $startup $names['zz-check-b'])) {
    $failures += "clean.ps1 -Instance zz-check-b left its icon at logon ($($names['zz-check-b']))"
}
foreach ($kept in @('', 'zz-check-a')) {
    if (-not (Test-Path -LiteralPath (Join-Path $startup $names[$kept]))) {
        $failures += "clean.ps1 -Instance zz-check-b removed $($names[$kept]), a sibling's icon"
    }
}
$failures
PS
    repo=$(pwd)
    command -v cygpath >/dev/null 2>&1 && repo=$(cygpath -w "$repo")
    if ! trayout=$(pwsh -NoProfile -File "$trayroot/check.ps1" -Repo "$repo" -Root "$trayroot" 2>&1); then
        bad "the tray check could not run:"
        printf '%s\n' "$trayout" | sed 's/^/    /'
    elif [ -n "$trayout" ]; then
        printf '%s\n' "$trayout" | while IFS= read -r line; do bad "$line"; done
        failed=1
    else
        say "each node's tray icon starts with its own -Instance; clean.ps1 -Instance b removes only b's"
    fi
    rm -rf "$tray"
else
    say "pwsh is not here; the tray's logon shortcut was not checked"
fi

# --------------------------------- the tray icon on a Mac and a Linux desktop
#
# HANDOVER §8 0w (5). Three trays draw one menu: scripts/itsanas-tray.ps1
# (Windows), scripts/itsanas-menubar.js (macOS, JXA) and scripts/itsanas-tray.py
# (Linux desktops). Each prints its menu for a `status --brief` line without
# opening anything, and the three texts must be identical, state by state: a
# Sign out that confirms on one platform and not on another, or a Pause that
# lasts an hour here and forever there, is a person told one thing and given
# another. Then scripts/tray-autostart.sh writes and removes the login
# autostart in a throwaway HOME (launchctl and systemctl are loggers), and
# clean.sh --instance b must take b's icon and leave the default node's.
# What this cannot see: that the icon draws -- no Mac and no Linux desktop here.

PY=$(command -v python3 || command -v python || true)
if [ -n "$PY" ]; then
    if "$PY" -m py_compile scripts/itsanas-tray.py 2>/dev/null; then
        say "scripts/itsanas-tray.py compiles"
    else
        bad "scripts/itsanas-tray.py does not compile"
    fi
    # The icon asks itsanas for its state every 30 s. Run on the interface's
    # thread, a slow answer froze the icon and its menu. Stand-ins for GTK and
    # GLib, and a command that takes two seconds.
    if "$PY" - <<'PY'
import importlib.util, sys, threading, time

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("tray", "scripts/itsanas-tray.py")
tray = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tray)

class Anything:
    """Any object of the toolkit: every name and every call answers another."""
    def __getattr__(self, _name):
        return Anything()

    def __call__(self, *args, **kwargs):
        return Anything()

idle, popped = [], []

class Glib(Anything):
    def idle_add(self, call, *args):
        idle.append((threading.get_ident(), call, args))

class Slow(tray.Tray):
    def run(self, argv, timeout=20):
        time.sleep(2 if argv == ["status", "--brief"] else 0)
        return {"status": "healthy 3", "interval": "auto: x"}.get(argv[0], "")

    def draw(self, brief, interval):
        super().draw(brief, interval)
        self.menu.popup = lambda *args: popped.append(brief)

tray.load_appindicator, tray.write_icons = lambda: None, lambda: dict.fromkeys(tray.COLOURS, "")
here, began = threading.get_ident(), time.monotonic()
icon = Slow(Anything(), Glib(), "")
icon.popup(None, 3, 0)
waited = time.monotonic() - began
if waited > 1 or popped != [""]:
    sys.exit("the menu waited %.1f s for itsanas" % waited)
while not idle:
    time.sleep(0.05)
thread, call, args = idle.pop(0)
if thread == here or call(*args):
    sys.exit("what was read is not handed to the interface's thread once")
icon.popup(None, 3, 0)
if popped != ["", "healthy 3"]:
    sys.exit("the menu does not show what was read: %r" % popped)
PY
    then
        say "the Linux tray's menu opens at once while itsanas is slow to answer"
    else
        bad "the Linux tray's icon and menu wait for itsanas to answer"
    fi
    # An alert told once, then a command that says nothing, then the same state:
    # it is not told again.
    if "$PY" - <<'PY'
import importlib.util, sys

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("tray", "scripts/itsanas-tray.py")
tray = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tray)

class Anything:
    def __getattr__(self, _name):
        return Anything()

    def __call__(self, *args, **kwargs):
        return Anything()

told = []
tray.load_appindicator, tray.write_icons = lambda: None, lambda: dict.fromkeys(tray.COLOURS, "")
tray.shutil.which, tray.detach = lambda _name: "notify-send", told.append
icon = tray.Tray(Anything(), Anything(), "")
told.clear()
for brief in ("isolated 30 25200", "", "isolated 30 25230"):
    icon.draw(brief, "auto: x")
sys.exit(len(told) != 1)
PY
    then
        say "the Linux tray tells an alert once, whatever a late command did not say"
    else
        bad "the Linux tray tells the same alert again after a command that said nothing"
    fi
    rm -rf scripts/__pycache__
fi
if command -v node >/dev/null 2>&1; then
    if node --check scripts/itsanas-menubar.js 2>/dev/null; then
        say "scripts/itsanas-menubar.js parses as JavaScript"
    else
        bad "scripts/itsanas-menubar.js does not parse as JavaScript"
    fi
fi
if command -v pwsh >/dev/null 2>&1; then
    if pwsh -NoProfile -Command "
        \$errors = \$null
        \$null = [System.Management.Automation.Language.Parser]::ParseFile(
            (Resolve-Path 'scripts/itsanas-tray.ps1'), [ref]\$null, [ref]\$errors)
        if (\$errors) { \$errors | ForEach-Object { \$_.Message }; exit 1 }
    "; then
        say "scripts/itsanas-tray.ps1 parses"
    else
        bad "scripts/itsanas-tray.ps1 does not parse"
    fi
    # The same for the Windows one: its own Update-Icon, taken out of the
    # script, over stand-ins for what it draws with.
    if pwsh -NoProfile -Command "
        \$tree = [System.Management.Automation.Language.Parser]::ParseFile(
            (Resolve-Path 'scripts/itsanas-tray.ps1'), [ref]\$null, [ref]\$null)
        \$found = \$tree.Find({ \$args[0] -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
            \$args[0].Name -eq 'Update-Icon' }, \$true)
        Invoke-Expression \$found.Extent.Text
        function Split-Brief { 'state', 0 }
        function Get-Colour { 'orange' }
        function Get-StateWords { 'words' }
        function Get-SilenceSaid { '' }
        function Format-Age { '' }
        function Get-Notice(\$Before, \$Now) { if (\$Now -and \$Before -ne \$Now) { 'an alert' } }
        function Show-Notice { \$script:told++ }
        \$icon = [pscustomobject]@{ Icon = \$null; Text = '' }
        \$icons = @{ orange = 1 }
        \$label = 'ITSaNAS'
        \$script:lastBrief = ''; \$script:lastSaidAt = 0; \$script:told = 0
        foreach (\$brief in 'isolated 30', '', 'isolated 30') {
            \$script:said = @{ brief = \$brief }
            Update-Icon
        }
        exit [int](\$script:told -ne 1)
    "; then
        say "the Windows tray tells an alert once, whatever a late command did not say"
    else
        bad "the Windows tray tells the same alert again after a command that said nothing"
    fi
fi

tray_menu() {  # $1 tray, $2 instance, $3 brief, $4 interval line, $5 the brief before, $6 seconds since the last notice, $7 what `space --brief` said, $8 what `update --brief` said, $9 the one before
    case "$1" in
        py) "$PY" scripts/itsanas-tray.py ${2:+"$2"} --describe "$3" --interval "$4" --previous "${5:-}" --said-ago "${6:-0}" --usage "${7:-}" --update "${8:-}" --previous-update "${9:-}" ;;
        js) node scripts/itsanas-menubar.js ${2:+"$2"} --describe "$3" --interval "$4" --previous "${5:-}" --said-ago "${6:-0}" --usage "${7:-}" --update "${8:-}" --previous-update "${9:-}" ;;
        ps1) pwsh -NoProfile -File scripts/itsanas-tray.ps1 ${2:+-Instance "$2"} -Describe "$3" -Interval "$4" -Previous "${5:-}" -SaidAgo "${6:-0}" -Usage "${7:-}" -Update "${8:-}" -PreviousUpdate "${9:-}" ;;
    esac 2>&1 | tr -d '\r'
}
if [ -n "$PY" ]; then
    menus_ok=1
    others=""
    command -v node >/dev/null 2>&1 && others="$others js"
    command -v pwsh >/dev/null 2>&1 && others="$others ps1"
    briefs=('healthy 30' 'paused 4000' 'stale 900' 'stopped' 'departed' 'signed-out' '')
    briefs+=('held 30 40')
    briefs+=('exposed 30 0 2' 'exposed 30 1 2' 'isolated 30 25200' 'isolated 30 400000' 'unwritable 30' 'failing 30 2' 'lowdisk 30 104857600' 'short 30')
    briefs+=('unseen 30 110000 0a0a0a0a0a0a')
    briefs+=('catching-up 30 600' 'twin 30')
    for brief in "${briefs[@]}"; do
        for instance in '' b; do
            for every in 'every 15 min (set with `itsanas interval`)' 'auto: the daemon'"'"'s own setting'; do
                reference=$(tray_menu py "$instance" "$brief" "$every")
                for tray in $others; do
                    drawn=$(tray_menu "$tray" "$instance" "$brief" "$every")
                    if [ "$drawn" != "$reference" ]; then
                        bad "the $tray tray draws another menu than the Linux one for '$brief' (instance '$instance'):"
                        diff <(printf '%s\n' "$reference") <(printf '%s\n' "$drawn") | sed 's/^/    /'
                        menus_ok=0
                    fi
                done
            done
        done
    done
    # What this machine holds for others and what the account keeps, as
    # `itsanas space --brief` says it: one status line each, the same on every
    # tray, right under the state.
    hosting='Hosting 12.3 GB for 3 other accounts, of 50 GB offered (24 %)'
    own='Your files: 40 GB of 120 GB this account may use (33 %)'
    for usage in "$hosting"$'\n'"$own" 'Offering no space to others'$'\n'"$own" ''; do
        reference=$(tray_menu py '' 'healthy 30' 'auto: x' '' 0 "$usage")
        for tray in $others; do
            drawn=$(tray_menu "$tray" '' 'healthy 30' 'auto: x' '' 0 "$usage")
            if [ "$drawn" != "$reference" ]; then
                bad "the $tray tray draws another menu than the Linux one for the space lines '$usage':"
                diff <(printf '%s\n' "$reference") <(printf '%s\n' "$drawn") | sed 's/^/    /'
                menus_ok=0
            fi
        done
    done
    spaced=$(tray_menu py '' 'healthy 30' 'auto: x' '' 0 "$hosting"$'\n'"$own")
    if ! printf '%s\n' "$spaced" | sed -n '3,5p' | grep -qxF -- "status $hosting" \
        || ! printf '%s\n' "$spaced" | sed -n '3,5p' | grep -qxF -- "status $own"; then
        bad "the tray menu does not show the space lines under the state:"
        printf '%s\n' "$spaced" | sed 's/^/    /'
        menus_ok=0
    fi
    # An update: one press at the top of the menu, said once, then its news.
    # The texts are the command's (`itsanas update --brief`), drawn as they come.
    ready=$'ready 0.2.0\nITSaNAS 0.2.0 is ready\nPress it\nStarted'
    fresh=$'fresh 0.2.0\nWhat is new\nIt was updated'
    busy=$'busy\nDownloading 40 %'
    for tray in py $others; do
        while IFS='|' read -r before now said line; do
            drawn=$(tray_menu "$tray" '' 'healthy 30' 'auto: x' '' 0 '' "${!now}" "${before:+${!before}}")
            [ "$said" = "$(printf '%s\n' "$drawn" | sed -n 's/^notice //p')" ] \
                || { bad "the $tray tray says '$(printf '%s\n' "$drawn" | grep '^notice ')' where '$said' is due ($now after '$before')"; menus_ok=0; }
            [ "$(printf '%s\n' "$drawn" | grep -v '^notice ' | sed -n 2p)" = "$line" ] \
                || { bad "the $tray tray's menu does not begin with '$line'"; menus_ok=0; }
        done <<ROWS
|ready|Press it|item $(printf '%s\n' "$ready" | sed -n 2p) -> itsanas update --lang en
ready|ready||item $(printf '%s\n' "$ready" | sed -n 2p) -> itsanas update --lang en
ready|busy||status Downloading 40 %
ready|fresh|It was updated|item What is new -> itsanas settings --section news
fresh|fresh||item What is new -> itsanas settings --section news
ROWS
    done
    # And the one text they share says what HANDOVER §8 0w promises.
    healthy=$(tray_menu py b 'healthy 30' 'every 15 min (set with x)')
    for line in 'icon green' 'item Open the synced folder -> open-folder' \
                '  item For 1 hour -> itsanas --instance b pause --for 1h [confirm]' \
                '  item For 8 hours -> itsanas --instance b pause --for 8h [confirm]' \
                '  item Until I resume -> itsanas --instance b pause [confirm]' \
                '  item 15 min -> itsanas --instance b interval 15m [checked]' \
                'item Photos... -> itsanas --instance b photos' \
                'item Settings... -> itsanas --instance b settings' \
                'item Copy this account to a USB key... -> itsanas --instance b settings --section key' \
                'item Sign out... -> itsanas --instance b signout [confirm]' \
                'item Remove this machine... -> itsanas --instance b leave [confirm]' 'item Quit the icon -> quit'; do
        printf '%s\n' "$healthy" | grep -qxF -- "$line" \
            || { bad "the tray menu of a healthy node lacks: $line"; menus_ok=0; }
    done
    # MVP.md test L: files on this disk alone are red and say so, one copy of
    # two is orange, both with what to do; the notification comes once on
    # becoming exposed and again only when a copy is lost, the same on every
    # tray. A notification each poll is one nobody reads.
    for tray in py $others; do
        alone=$(tray_menu "$tray" '' 'exposed 30 0 2' 'auto: x')
        advice='Add a machine to this account, or keep its other machines on, so copies exist elsewhere.'
        wanted=('icon red' 'status ITSaNAS: only on this machine (0 of 2 copies elsewhere) (30 s ago)' "status $advice" "notice ITSaNAS: your files are only on this machine. $advice")
        for line in "${wanted[@]}"; do
            printf '%s\n' "$alone" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose files are on its disk alone lacks: $line"; menus_ok=0; }
        done
        one=$(tray_menu "$tray" '' 'exposed 30 1 2' 'auto: x' 'healthy 30')
        if ! printf '%s\n' "$one" | grep -qxF 'icon orange' || ! printf '%s\n' "$one" | grep -q '^notice .*1 of 2 copies elsewhere'; then
            bad "the $tray tray does not turn orange and say so when a safe node loses a copy"; menus_ok=0
        fi
        for pair in 'exposed 30 1 2|exposed 30 1 2' 'exposed 30 1 2|exposed 30 0 2' 'healthy 30|exposed 30 0 2'; do
            if tray_menu "$tray" '' "${pair%%|*}" 'auto: x' "${pair#*|}" | grep -q '^notice '; then
                bad "the $tray tray notifies again for '${pair%%|*}' after '${pair#*|}': an alarm every poll"; menus_ok=0
            fi
        done
        lost=$(tray_menu "$tray" '' 'exposed 30 0 2' 'auto: x' 'exposed 30 1 2')
        printf '%s\n' "$lost" | grep -q '^notice .*only on this machine' || { bad "the $tray tray says nothing when the last copy elsewhere goes"; menus_ok=0; }
        # ARCHITECTURE §7: a node whose rounds reach nobody for hours is
        # orange, says for how long and what to check, and is told once when
        # it starts, not at every poll after.
        isolated=$(tray_menu "$tray" '' 'isolated 30 25200' 'auto: x' 'healthy 30')
        advice="Check that this machine is online, and that the account's other machines are on."
        wanted=('icon orange' 'status ITSaNAS: not synced with any machine for 7 h (30 s ago)' "status $advice" "notice ITSaNAS: not synced with any machine for 7 h. $advice")
        for line in "${wanted[@]}"; do
            printf '%s\n' "$isolated" | grep -qxF -- "$line" || { bad "the $tray tray of a node that reached nobody for seven hours lacks: $line"; menus_ok=0; }
        done
        if tray_menu "$tray" '' 'isolated 30 28800' 'auto: x' 'isolated 30 25200' | grep -q '^notice '; then
            bad "the $tray tray notifies again for a node still reaching nobody: an alarm every poll"; menus_ok=0
        fi
        unwritable=$(tray_menu "$tray" '' 'unwritable 30' 'auto: x')
        for line in 'icon orange' 'status ITSaNAS: its vault cannot be written (itsanas status says why) (30 s ago)'; do
            printf '%s\n' "$unwritable" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose vault takes no write lacks: $line"; menus_ok=0; }
        done
        # Many files changed at once and held: said once, until answered.
        held=$(tray_menu "$tray" '' 'held 30 40' 'auto: x' 'healthy 30')
        wanted=('icon orange' 'status ITSaNAS: 40 files changed at once: Settings asks what to do (30 s ago)' 'notice ITSaNAS: 40 files changed at once, and wait before going to your other machines. Open Settings to let them go or put them back as they were.')
        for line in "${wanted[@]}"; do
            printf '%s\n' "$held" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose folder changed at once lacks: $line"; menus_ok=0; }
        done
        if tray_menu "$tray" '' 'held 30 41' 'auto: x' 'held 30 40' | grep -q '^notice '; then
            bad "the $tray tray notifies again while the same changes wait: an alarm every poll"; menus_ok=0
        fi
        # A machine that failed a storage check, and a disk below the reserve:
        # orange, said, and told once; a further machine failing is news.
        failing=$(tray_menu "$tray" '' 'failing 30 2' 'auto: x' 'healthy 30')
        wanted=('icon orange' 'status ITSaNAS: 2 machine(s) failed a storage check (itsanas status says which) (30 s ago)' 'notice ITSaNAS: 2 machine(s) failed a storage check: what they hold no longer counts as a copy. itsanas status says which.')
        for line in "${wanted[@]}"; do
            printf '%s\n' "$failing" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose machines failed a storage check lacks: $line"; menus_ok=0; }
        done
        if tray_menu "$tray" '' 'failing 30 2' 'auto: x' 'failing 30 2' | grep -q '^notice '; then
            bad "the $tray tray notifies again for the same failed machines: an alarm every poll"; menus_ok=0
        fi
        if ! tray_menu "$tray" '' 'failing 30 2' 'auto: x' 'failing 30 1' | grep -q '^notice '; then
            bad "the $tray tray says nothing when one more machine fails a storage check"; menus_ok=0
        fi
        # Compared as numbers: as strings, 9 machines read as more than 10.
        if ! tray_menu "$tray" '' 'failing 30 10' 'auto: x' 'failing 30 9' | grep -q '^notice '; then
            bad "the $tray tray says nothing when a tenth machine fails a storage check: the counts compare as strings"; menus_ok=0
        fi
        if tray_menu "$tray" '' 'failing 30 9' 'auto: x' 'failing 30 10' | grep -q '^notice '; then
            bad "the $tray tray notifies when a machine answers again: the counts compare as strings"; menus_ok=0
        fi
        low=$(tray_menu "$tray" '' 'lowdisk 30 104857600' 'auto: x' 'healthy 30')
        wanted=('icon orange' 'status ITSaNAS: only 100 MB free on its disk (30 s ago)' 'notice ITSaNAS: only 100 MB free on its disk. Free some room: writes fail when the disk is full.')
        for line in "${wanted[@]}"; do
            printf '%s\n' "$low" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose disk is below the reserve lacks: $line"; menus_ok=0; }
        done
        if tray_menu "$tray" '' 'lowdisk 30 94857600' 'auto: x' 'lowdisk 30 104857600' | grep -q '^notice '; then
            bad "the $tray tray notifies again for a disk still below the reserve: an alarm every poll"; menus_ok=0
        fi
        # A machine of the account unheard for over 30 hours: orange, named, and
        # what it means (its files since are on it alone).
        unseen=$(tray_menu "$tray" '' 'unseen 30 110000 0a0a0a0a0a0a' 'auto: x' 'healthy 30')
        for line in 'icon orange' 'status ITSaNAS: 0a0a0a0a0a0a not seen for 30 h: its files since then are not backed up here (30 s ago)'; do
            printf '%s\n' "$unseen" | grep -qxF -- "$line" || { bad "the $tray tray of a node with a machine unseen for over 30 hours lacks: $line"; menus_ok=0; }
        done
        # One silent machine is said once, and the 12-hour reminder of the
        # broken promises never repeats it; another machine's silence is news.
        if ! printf '%s\n' "$unseen" | grep -qxF -- 'notice ITSaNAS: 0a0a0a0a0a0a not seen for 30 h: its files since then are not backed up here. Turn it on, or check that it is online.'; then
            bad "the $tray tray says nothing when a machine of the account goes silent"; menus_ok=0
        fi
        if tray_menu "$tray" '' 'unseen 30 210000 0a0a0a0a0a0a' 'auto: x' 'unseen 30 110000 0a0a0a0a0a0a' 43200 | grep -q '^notice '; then
            bad "the $tray tray says the same silence again"; menus_ok=0
        fi
        if ! tray_menu "$tray" '' 'unseen 30 110000 old laptop' 'auto: x' 'unseen 30 110000 0a0a0a0a0a0a' | grep -q '^notice '; then
            bad "the $tray tray does not say that a second machine went silent"; menus_ok=0
        fi
        # A promise to others broken (field report 2026-12-06): said when it
        # starts, in the menu with what to do, not every poll, and again
        # after 12 hours while it lasts.
        short=$(tray_menu "$tray" '' 'short 30' 'auto: x' 'healthy 30')
        wanted=('icon orange' 'status ITSaNAS: its disk no longer has room for what it promised to others (30 s ago)'
                'status Free some room on this disk, or lower the pledge in Settings.'
                'notice ITSaNAS: its disk no longer has room for what it promised to others. Free some room on this disk, or lower the pledge in Settings.')
        for line in "${wanted[@]}"; do
            printf '%s\n' "$short" | grep -qxF -- "$line" || { bad "the $tray tray of a node short of its pledge lacks: $line"; menus_ok=0; }
        done
        unwritable=$(tray_menu "$tray" '' 'unwritable 30' 'auto: x' 'healthy 30')
        said=('status Check this disk: itsanas status says why, and Settings says what to do.'
              'notice ITSaNAS: its disk refuses every write: what it keeps for others fails. Check this disk: itsanas status says why, and Settings says what to do.')
        for line in "${said[@]}"; do
            printf '%s\n' "$unwritable" | grep -qxF -- "$line" || { bad "the $tray tray of a node whose disk refuses writes lacks: $line"; menus_ok=0; }
        done
        for word in short unwritable; do
            if tray_menu "$tray" '' "$word 30" 'auto: x' "$word 60" 600 | grep -q '^notice '; then
                bad "the $tray tray notifies '$word' again at the next poll: an alarm every poll"; menus_ok=0
            fi
            if ! tray_menu "$tray" '' "$word 30" 'auto: x' "$word 60" 43200 | grep -q '^notice '; then
                bad "the $tray tray never reminds of '$word' while it lasts: one missed notice and it goes unseen"; menus_ok=0
            fi
        done
    done
    paused=$(tray_menu py '' 'paused 60' 'auto: x')
    for line in 'icon blue' 'item Resume syncing -> itsanas resume' '  item Automatic -> itsanas interval auto [checked]'; do
        printf '%s\n' "$paused" | grep -qxF -- "$line" \
            || { bad "the tray menu of a paused node lacks: $line"; menus_ok=0; }
    done
    if printf '%s\n' "$paused" | grep -q 'Pause syncing'; then
        bad "a paused node's tray still offers Pause, and no Resume in its place"; menus_ok=0
    fi
    signed_out=$(tray_menu py '' 'signed-out' '')
    if ! printf '%s\n' "$signed_out" | grep -qxF 'item Sign in... -> itsanas signin' \
        || ! printf '%s\n' "$signed_out" | grep -qxF 'icon grey' \
        || printf '%s\n' "$signed_out" | grep -qE 'Sync now|Pause|Sign out'; then
        bad "a signed-out node's tray does not offer Sign in alone, in grey:"
        printf '%s\n' "$signed_out" | sed 's/^/    /'
        menus_ok=0
    fi
    [ "$menus_ok" -eq 1 ] && say "the three trays draw the same menu, in every state, for $(printf 'py%s' "$others" | tr ' ' ',')"
else
    say "python is not here; the trays' menus were not compared"
fi

traydesk=$(mktemp -d)
mkdir -p "$traydesk/home" "$traydesk/fake"
for tool in launchctl systemctl; do
    printf '#!/bin/sh\necho "%s $*" >> "%s/calls.log"\nexit 0\n' "$tool" "$traydesk" > "$traydesk/fake/$tool"
    chmod +x "$traydesk/fake/$tool"
done
tray_run() {  # [VAR=value ...] script args...
    env -u DISPLAY -u WAYLAND_DISPLAY HOME="$traydesk/home" PATH="$traydesk/fake:/usr/bin:/bin" \
        ITSANAS_BIN=/opt/itsanas/bin/itsanas "$@" </dev/null >"$traydesk/out" 2>&1
}
th="$traydesk/home"
desk_ok=1
tray_run ITSANAS_TRAY_OS=Linux sh scripts/tray-autostart.sh install b
if [ -e "$th/.config/autostart/itsanas-tray-b.desktop" ]; then
    bad "with no DISPLAY and no WAYLAND_DISPLAY (a Pi, a server) a tray autostart was written anyway"; desk_ok=0
fi
for name in '' b; do
    tray_run ITSANAS_TRAY_OS=Linux DISPLAY=:0 sh scripts/tray-autostart.sh install $name \
        || { bad "tray-autostart.sh install $name failed on a Linux desktop:"; sed 's/^/    /' "$traydesk/out"; desk_ok=0; }
    tray_run ITSANAS_TRAY_OS=Darwin sh scripts/tray-autostart.sh install $name \
        || { bad "tray-autostart.sh install $name failed on a Mac:"; sed 's/^/    /' "$traydesk/out"; desk_ok=0; }
done
desktop_b="$th/.config/autostart/itsanas-tray-b.desktop"
agent_b="$th/Library/LaunchAgents/net.itsanas.menubar.b.plist"
grep -q '^Exec=env ITSANAS_BIN="/opt/itsanas/bin/itsanas" python3 ".*/itsanas-tray.py" b$' "$desktop_b" 2>/dev/null \
    || { bad "instance b's Linux autostart does not run its own tray with its binary"; desk_ok=0; }
grep -q '^Exec=.*itsanas-tray.py"$' "$th/.config/autostart/itsanas-tray.desktop" 2>/dev/null \
    || { bad "the default node's Linux autostart is missing or names an instance"; desk_ok=0; }
grep -q '<string>b</string>' "$agent_b" 2>/dev/null && grep -q 'itsanas-menubar.js' "$agent_b" \
    || { bad "instance b's menu-bar LaunchAgent is missing or does not pass b"; desk_ok=0; }
[ -f "$th/Library/LaunchAgents/net.itsanas.menubar.plist" ] \
    || { bad "the default node's menu-bar LaunchAgent was not written"; desk_ok=0; }
[ -f "$th/.local/share/itsanas/itsanas-tray.py" ] && [ -f "$th/.local/share/itsanas/itsanas-menubar.js" ] \
    || { bad "the tray scripts were not copied out of the checkout"; desk_ok=0; }
if command -v plutil >/dev/null 2>&1 && ! plutil -lint "$agent_b" >/dev/null 2>&1; then
    bad "plutil rejects $agent_b"; desk_ok=0
fi
# The entry in the list of programs: made by the tray, for its own node, and
# never again once a person deleted it.
if [ -n "$PY" ]; then
    for name in '' b; do
        env HOME="$th" USERPROFILE="$th" ITSANAS_BIN=/opt/itsanas/bin/itsanas "$PY" scripts/itsanas-tray.py $name --entry-only
    done
    entries="$th/.local/share/applications"
    grep -q '^Exec=env ITSANAS_BIN="/opt/itsanas/bin/itsanas" python3 ".*itsanas-tray.py" b --open$' "$entries/itsanas-settings-b.desktop" 2>/dev/null \
        || case "$(uname -s)" in MINGW*|MSYS*) ;; *) bad "instance b's entry in the list of programs does not open b"; desk_ok=0 ;; esac
    if [ -f "$entries/itsanas-settings-b.desktop" ]; then
        rm -f "$entries/itsanas-settings-b.desktop"
        env HOME="$th" USERPROFILE="$th" "$PY" scripts/itsanas-tray.py b --entry-only
        [ -e "$entries/itsanas-settings-b.desktop" ] \
            && { bad "red_team: an entry a person deleted from the list of programs came back"; desk_ok=0; }
    fi
    # Back for the clean-up below, which must take it.
    mkdir -p "$entries" && : > "$entries/itsanas-settings-b.desktop"
fi
# The menu-bar item is shown at once, not from the next login only (a Mac
# with no icon at all, hand report 2026-12-07).
grep -q "^launchctl bootstrap gui/[0-9]* $agent_b\$" "$traydesk/calls.log" 2>/dev/null \
    || { bad "instance b's menu-bar item was written but not started"; desk_ok=0; }
# The application Launchpad lists, one per node, opening that node's Settings.
app_b="$th/Applications/ITSaNAS-b.app"
for app in "$th/Applications/ITSaNAS.app" "$app_b"; do
    grep -q '<string>net.itsanas.app' "$app/Contents/Info.plist" 2>/dev/null \
        && grep -q '<string>ITSaNAS</string>' "$app/Contents/Info.plist" \
        && [ -x "$app/Contents/MacOS/ITSaNAS" ] \
        || { bad "${app#"$th"/} is missing or is not a bundle that runs its launcher"; desk_ok=0; }
done
if command -v plutil >/dev/null 2>&1 && ! plutil -lint "$app_b/Contents/Info.plist" >/dev/null 2>&1; then
    bad "plutil rejects $app_b/Contents/Info.plist"; desk_ok=0
fi
grep -q -- '--instance' "$th/Applications/ITSaNAS.app/Contents/MacOS/ITSaNAS" 2>/dev/null \
    && { bad "the default node's application opens a named instance"; desk_ok=0; }
mkdir -p "$traydesk/bin"
printf '#!/bin/sh\necho "itsanas $*" >> "%s/app.log"\n' "$traydesk" > "$traydesk/bin/itsanas"
chmod +x "$traydesk/bin/itsanas"
env HOME="$th" PATH="$traydesk/fake:/usr/bin:/bin" ITSANAS_BIN="$traydesk/bin/itsanas" \
    sh "$app_b/Contents/MacOS/ITSaNAS" </dev/null >/dev/null 2>&1
tries=0
until grep -q 'settings' "$traydesk/app.log" 2>/dev/null || [ $tries -ge 30 ]; do
    sleep 0.1; tries=$((tries + 1))
done
grep -qx 'itsanas --instance b settings' "$traydesk/app.log" 2>/dev/null \
    || { bad "opening ITSaNAS-b.app did not open instance b's Settings"; desk_ok=0; }
grep -q "^launchctl kickstart gui/[0-9]*/net.itsanas.menubar.b\$" "$traydesk/calls.log" 2>/dev/null \
    || { bad "opening ITSaNAS-b.app does not start a menu-bar item quit from its menu (still loaded)"; desk_ok=0; }
# red_team: a ' in the program's path (macos.sh --prefix "Nico's apps") stays
# inside the launcher's quotes: neither a syntax error nor a command.
quote_home="$traydesk/home3"
quote_bin="$traydesk/it's x/itsanas"
mkdir -p "$quote_home" "$traydesk/it's x"
printf '#!/bin/sh\necho "itsanas $*" >> "%s/quote.log"\n' "$traydesk" > "$quote_bin"
chmod +x "$quote_bin"
env HOME="$quote_home" PATH="$traydesk/fake:/usr/bin:/bin" ITSANAS_TRAY_OS=Darwin ITSANAS_BIN="$quote_bin" \
    sh scripts/tray-autostart.sh install </dev/null >/dev/null 2>&1
env HOME="$quote_home" PATH="$traydesk/fake:/usr/bin:/bin" \
    sh "$quote_home/Applications/ITSaNAS.app/Contents/MacOS/ITSaNAS" </dev/null >/dev/null 2>&1
tries=0
until grep -q 'settings' "$traydesk/quote.log" 2>/dev/null || [ $tries -ge 30 ]; do
    sleep 0.1; tries=$((tries + 1))
done
grep -qx 'itsanas settings' "$traydesk/quote.log" 2>/dev/null \
    || { bad "red_team: a ' in ITSANAS_BIN broke the application's launcher"; desk_ok=0; }
# The daemon of an instance named menubar owns net.itsanas.menubar.plist on a
# Mac (testbed.sh): the default node's menu-bar item must not write over it,
# and cleaning that instance must not take the default node's item.
mkdir -p "$traydesk/home2/Library/LaunchAgents"
daemon_plist="$traydesk/home2/Library/LaunchAgents/net.itsanas.menubar.plist"
printf '<plist><string>itsanas daemon</string></plist>\n' > "$daemon_plist"
# And a program of the person's called ITSaNAS.app: never replaced nor removed.
mkdir -p "$traydesk/home2/Applications/ITSaNAS.app/Contents"
theirs="$traydesk/home2/Applications/ITSaNAS.app/Contents/Info.plist"
printf '<plist><dict>\n<key>CFBundleIdentifier</key>\n<string>com.example.mine</string>\n<key>Note</key>\n<string>net.itsanas.app</string>\n</dict></plist>\n' > "$theirs"
env HOME="$traydesk/home2" PATH="$traydesk/fake:/usr/bin:/bin" ITSANAS_TRAY_OS=Darwin \
    sh scripts/tray-autostart.sh install </dev/null >/dev/null 2>&1
grep -q 'itsanas daemon' "$daemon_plist" \
    || { bad "the default node's menu-bar item overwrote the LaunchAgent of an instance named menubar"; desk_ok=0; }
env HOME="$traydesk/home2" PATH="$traydesk/fake:/usr/bin:/bin" sh install/clean.sh --yes </dev/null >/dev/null 2>&1
grep -q 'com.example.mine' "$theirs" 2>/dev/null \
    || { bad "red_team: a program of the person's at ~/Applications/ITSaNAS.app was replaced or removed"; desk_ok=0; }
tray_run sh install/clean.sh --yes --instance b \
    || { bad "clean.sh --instance b failed:"; sed 's/^/    /' "$traydesk/out"; desk_ok=0; }
for gone in "$desktop_b" "$agent_b" "$app_b" "$th/.local/share/applications/itsanas-settings-b.desktop" "$th/.local/share/itsanas/app-entry-b"; do
    [ -e "$gone" ] && { bad "clean.sh --instance b left ${gone#"$th"/}: an icon for a node that is gone"; desk_ok=0; }
done
for kept in "$th/.config/autostart/itsanas-tray.desktop" "$th/Library/LaunchAgents/net.itsanas.menubar.plist" \
            "$th/.local/share/itsanas/itsanas-tray.py" "$th/Applications/ITSaNAS.app/Contents/MacOS/ITSaNAS"; do
    [ -e "$kept" ] || { bad "clean.sh --instance b removed ${kept#"$th"/}, which the default node's icon needs"; desk_ok=0; }
done
tray_run sh install/clean.sh --yes \
    || { bad "clean.sh --yes failed:"; sed 's/^/    /' "$traydesk/out"; desk_ok=0; }
left=$(find "$th/.config/autostart" "$th/Library/LaunchAgents" "$th/.local/share/itsanas" "$th/.local/share/applications" "$th/Applications" -type f 2>/dev/null)
if [ -n "$left" ]; then
    bad "clean.sh --yes left tray files behind, starting an icon for a program that is gone:"
    printf '%s\n' "$left" | sed 's/^/    /'
    desk_ok=0
fi
[ "$desk_ok" -eq 1 ] && say "tray autostart: written per instance on a Mac and a Linux desktop, none headless, the Mac's shown at once with its application, b cleaned alone, all cleaned, a program of the person's kept"
# red_team: ITSANAS_BIN comes from macos.sh --prefix or provision.sh. A newline
# in it would split the Exec line and add keys of its own; a % is a field code
# that makes the entry silently not start. Both must be refused, nothing written.
inject_ok=1
for evil in "$(printf '/x/a\nExec=evil')" '/x/100%/itsanas'; do
    rm -rf "$th/.config/autostart"
    if env -u WAYLAND_DISPLAY HOME="$th" PATH="$traydesk/fake:/usr/bin:/bin" DISPLAY=:0 \
        ITSANAS_TRAY_OS=Linux ITSANAS_BIN="$evil" sh scripts/tray-autostart.sh install b </dev/null >/dev/null 2>&1 \
        || [ -e "$th/.config/autostart/itsanas-tray-b.desktop" ]; then
        bad "red_team: tray-autostart.sh accepted ITSANAS_BIN=$(printf '%s' "$evil" | tr '\n' '|') and wrote a .desktop entry"; inject_ok=0
    fi
done
[ "$inject_ok" -eq 1 ] && say "red_team: a newline or % in ITSANAS_BIN is refused, no .desktop entry written"
rm -rf "$traydesk"
