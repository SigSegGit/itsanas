# A notification-area icon for one ITSaNAS node on Windows.
#
#   powershell -ExecutionPolicy Bypass -WindowStyle Hidden -File scripts\itsanas-tray.ps1 [-Instance NAME]
#
# install/provision.ps1 copies this beside itsanas.exe and starts it at each
# logon, one Startup-folder shortcut per node; clean.ps1 removes it. Its
# siblings draw the same menu elsewhere: scripts/itsanas-menubar.js (macOS)
# and scripts/itsanas-tray.py (Linux desktops).
#
# It shows what `itsanas status --brief` says and nothing else: healthy only
# while a daemon holds the store AND wrote a snapshot within two intervals.
# That rule lives in Rust, tested (red_team_a_silent_daemon_is_stale_never_healthy);
# this script only draws it. Why PowerShell and not a Rust crate: the tray
# crates (tray-icon, winit) pull GTK and Wayland dependencies that cargo deny
# rejects -- it judges every dependency edge on every target, so building
# them for Windows only does not help -- and calling Shell_NotifyIcon
# directly needs unsafe, which this workspace allows in one file. Windows
# ships NotifyIcon; nothing is added. (HANDOVER §8 f.)
#
# The menu is built from Get-Menu, a plain function of what the CLI said, so
# that `-Describe 'paused 60'` prints it without opening anything:
# scripts/check-installers.sh compares that text with the two other trays',
# state by state, which is how "the same menu everywhere" is held. Every entry
# runs `itsanas [--instance NAME] ...`; no logic of its own beyond drawing.
#
# Never wait on a long command here: this is the UI thread, and a frozen icon
# reads as a dead one. `itsanas settings` serves a page for as long as it is
# open, so it starts hidden and is left alone; `signout` starts hidden and is
# watched by a timer; `signin` asks for the passphrase, so it gets a window.

param(
    [string]$Instance = '',
    # Print the menu for this `status --brief` line and exit, opening nothing.
    [string]$Describe = '',
    # With -Describe: what `itsanas interval` would have said.
    [string]$Interval = '',
    # With -Describe: the brief of the poll before, for the notification.
    [string]$Previous = '',
    # With -Describe: seconds since the last notification, for the reminder.
    [int64]$SaidAgo = 0,
    # With -Describe: what `itsanas space --brief` would have said.
    [string]$Usage = '',
    # With -Describe: what `itsanas update --brief` would have said, now and at
    # the poll before.
    [string]$Update = '',
    [string]$PreviousUpdate = '',
    # What the Start-menu entry runs: open the settings, start the icon if it
    # does not run, and end.
    [switch]$Open,
    # Make the Start-menu entry and end: for the tests.
    [switch]$EntryOnly
)

$ErrorActionPreference = 'Stop'

$suffix = if ($Instance) { "-$Instance" } else { '' }
$taskName = "ITSaNAS$suffix"
$label = if ($Instance) { "ITSaNAS $Instance" } else { 'ITSaNAS' }

# The words of the two dialogs, the same on every platform (the other trays
# carry the same text): what a person loses, and what they keep.
$pauseWords = 'Nothing is lost: what you change here waits until syncing resumes, and what your other machines change waits for you. This machine keeps hosting for the others.'
$removeWords = "This hands what this machine keeps for other people to other machines (up to 30 minutes, in a window that shows the progress), then removes this machine from the account. ITSaNAS no longer starts here.`n`nYour synced folder stays. To delete this machine's ITSaNAS data afterwards, run install/clean with the purge option the window names."
$signoutWords = "This stops ITSaNAS on this machine and forgets the passphrase here, so it no longer starts by itself.`n`nYour files, and the data this machine keeps for other people, stay on this disk. While signed out it does not sync, and the others cannot check what it keeps for them.`n`nTo come back, choose Sign in... and type your passphrase."

# What a node whose files are not where they should be yet is told (MVP.md
# test L), in the menu and in the one notification it gets.
$exposedAdvice = 'Add a machine to this account, or keep its other machines on, so copies exist elsewhere.'
# What a node that has reached no other machine for hours is told
# (ARCHITECTURE §7), in the menu and in its one notification.
$heldAdvice = "Open Settings to let them go or put them back as they were."
$failingAdvice = "itsanas status says which."
$lowDiskAdvice = "Free some room: writes fail when the disk is full."
# A promise to others broken: said at once, and again every 12 hours while it
# lasts, since one notification is easy to miss (field report 2026-12-06).
$shortAdvice = "Free some room on this disk, or lower the pledge in Settings."
$unwritableAdvice = "Check this disk: itsanas status says why, and Settings says what to do."
$remindAfter = 43200
# One machine silent: said once, quietly, not again while it stays silent.
$unseenAdvice = "Turn it on, or check that it is online."
$isolatedAdvice = "Check that this machine is online, and that the account's other machines are on."

# ---------------------------------------------------------------- the model

function Format-Age($seconds) {
    if ($null -eq $seconds) { return '' }
    if ($seconds -lt 120) { return " ($seconds s ago)" }
    if ($seconds -lt 7200) { return " ($([math]::Floor($seconds / 60)) min ago)" }
    return " ($([math]::Floor($seconds / 3600)) h ago)"
}

# `status --brief` is "WORD [AGE]"; anything else is unknown.
function Split-Brief([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if (-not $parts[0]) { return @('unknown', $null) }
    $age = $null
    if ($parts.Count -gt 1 -and $parts[1] -match '^\d+$') { $age = [int64]$parts[1] }
    return @($parts[0], $age)
}

# `exposed AGE HAVE WANT`: the copies elsewhere and the copies wanted.
function Get-Copies([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 4 -and $parts[0] -eq 'exposed' -and $parts[2] -match '^\d+$' -and $parts[3] -match '^\d+$') {
        return @([int]$parts[2], [int]$parts[3])
    }
    return $null
}

# `isolated AGE SILENT`: how long no round has reached another machine.
function Get-Silent([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 3 -and $parts[0] -eq 'isolated' -and $parts[2] -match '^\d+$') {
        return [int64]$parts[2]
    }
    return $null
}

# `held AGE COUNT`: files of the folder that changed at once, held for an answer.
function Get-Held([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 3 -and $parts[0] -eq 'held' -and $parts[2] -match '^\d+$') {
        return [int64]$parts[2]
    }
    return $null
}

# `failing AGE COUNT`: machines that failed their last storage challenge.
function Get-Failing([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 3 -and $parts[0] -eq 'failing' -and $parts[2] -match '^\d+$') {
        return [int64]$parts[2]
    }
    return $null
}

# `lowdisk AGE FREE`: the free bytes of a disk below the reserve, in MB.
function Get-LowDisk([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 3 -and $parts[0] -eq 'lowdisk' -and $parts[2] -match '^\d+$') {
        return [int64][math]::Floor([int64]$parts[2] / 1048576)
    }
    return $null
}

# `unseen AGE SILENT MACHINE`: a machine of the account unheard for over 30 hours.
function Get-Unseen([string]$Brief) {
    $parts = "$Brief".Trim() -split '\s+'
    if ($parts.Count -ge 4 -and $parts[0] -eq 'unseen' -and $parts[2] -match '^\d+$') {
        return @([int64]$parts[2], ($parts[3..($parts.Count - 1)] -join ' '))
    }
    return $null
}

# Hours, then days: the shortest silence said is six hours.
function Format-Silence([int64]$Seconds) {
    if ($Seconds -lt 48 * 3600) { return "$([math]::Floor($Seconds / 3600)) h" }
    return "$([math]::Floor($Seconds / 86400)) days"
}

# The state as the status line and the tooltip say it.
function Get-StateWords([string]$Brief) {
    if ((Split-Brief $Brief)[0] -eq 'twin') { return "another disk holds this machine's identity: it writes nothing (itsanas status says what to do)" }
    if ((Split-Brief $Brief)[0] -eq 'catching-up') { return "back after a long silence, catching up with the account's other machines" }
    $held = Get-Held $Brief
    if ($null -ne $held) { return "$held files changed at once: Settings asks what to do" }
    $silent = Get-Silent $Brief
    if ($null -ne $silent) { return "not synced with any machine for $(Format-Silence $silent)" }
    if ((Split-Brief $Brief)[0] -eq 'unwritable') { return 'its vault cannot be written (itsanas status says why)' }
    $failing = Get-Failing $Brief
    if ($null -ne $failing) { return "$failing machine(s) failed a storage check (itsanas status says which)" }
    $low = Get-LowDisk $Brief
    if ($null -ne $low) { return "only $low MB free on its disk" }
    $unseen = Get-Unseen $Brief
    if ($null -ne $unseen) { return "$($unseen[1]) not seen for $(Format-Silence $unseen[0]): its files since then are not backed up here" }
    if ((Split-Brief $Brief)[0] -eq 'short') { return 'its disk no longer has room for what it promised to others' }
    $copies = Get-Copies $Brief
    if ($null -eq $copies) { return (Split-Brief $Brief)[0] }
    if ($copies[0] -eq 0) { return "only on this machine (0 of $($copies[1]) copies elsewhere)" }
    return "not safe yet ($($copies[0]) of $($copies[1]) copies elsewhere)"
}

# The notification when $Brief follows $Before, or $null: once when a node
# becomes exposed, again only if it loses a copy. An icon just started has no
# previous brief, so a person logging on is told once. The same for a node
# that reaches nobody: once, when it starts.
function Get-Notice([string]$Before, [string]$Brief, [string]$Label, [int64]$SaidAgo = 0, [string[]]$SilenceSaid = @()) {
    # One machine silent: said once, whatever the reminder below says.
    $unseen = Get-Unseen $Brief
    if ($null -ne $unseen) {
        if ($SilenceSaid -ccontains $unseen[1]) { return $null }
        return "${Label}: $(Get-StateWords $Brief). $unseenAdvice"
    }
    # Still wrong 12 hours after it was said: said again.
    if ($SaidAgo -ge $remindAfter) { $Before = '' }
    $held = Get-Held $Brief
    if ($null -ne $held) {
        if ($null -ne (Get-Held $Before)) { return $null }
        return "${Label}: $held files changed at once, and wait before going to your other machines. $heldAdvice"
    }
    $silent = Get-Silent $Brief
    if ($null -ne $silent) {
        if ($null -ne (Get-Silent $Before)) { return $null }
        return "${Label}: not synced with any machine for $(Format-Silence $silent). $isolatedAdvice"
    }
    $failing = Get-Failing $Brief
    if ($null -ne $failing) {
        # Not `$before`: names ignore case, so that is the [string] parameter,
        # and 9 machines then compare as more than 10.
        $failedBefore = Get-Failing $Before
        if ($null -ne $failedBefore -and $failedBefore -ge $failing) { return $null }
        return "${Label}: $failing machine(s) failed a storage check: what they hold no longer counts as a copy. $failingAdvice"
    }
    if ((Split-Brief $Brief)[0] -eq 'unwritable') {
        if ((Split-Brief $Before)[0] -eq 'unwritable') { return $null }
        return "${Label}: its disk refuses every write: what it keeps for others fails. $unwritableAdvice"
    }
    $low = Get-LowDisk $Brief
    if ($null -ne $low) {
        if ($null -ne (Get-LowDisk $Before)) { return $null }
        return "${Label}: only $low MB free on its disk. $lowDiskAdvice"
    }
    if ((Split-Brief $Brief)[0] -eq 'short') {
        if ((Split-Brief $Before)[0] -eq 'short') { return $null }
        return "${Label}: its disk no longer has room for what it promised to others. $shortAdvice"
    }
    $now = Get-Copies $Brief
    if ($null -eq $now) { return $null }
    $then = Get-Copies $Before
    if ($null -ne $then -and $then[0] -le $now[0]) { return $null }
    if ($now[0] -eq 0) { return "${Label}: your files are only on this machine. $exposedAdvice" }
    return "${Label}: your files are not safe yet, $($now[0]) of $($now[1]) copies elsewhere. $exposedAdvice"
}

function Get-Colour([string]$State, [string]$Brief = '') {
    # On this disk and nowhere else: the colour of a stopped node, because it
    # is the same loss when this disk goes.
    $copies = Get-Copies $Brief
    if ($State -eq 'exposed' -and ($null -eq $copies -or $copies[0] -eq 0)) { return 'red' }
    switch ($State) {
        'healthy' { return 'green' }
        'paused' { return 'blue' }
        'catching-up' { return 'blue' }
        'stopped' { return 'red' }
        'twin' { return 'red' }
        'departed' { return 'red' }
        'signed-out' { return 'grey' }
        default { return 'orange' }
    }
}

# `itsanas interval` says "every 5 min (set with ...)" or "auto: ...".
function Get-CurrentEvery([string]$Line) {
    if ($Line -match '^every (.+?) \(') { return $Matches[1] }
    if ($Line -like 'auto*') { return 'auto' }
    return ''
}

function New-Entry([string]$Kind, [string]$Text, $Action, [switch]$Confirm, [switch]$Checked) {
    return @{ Kind = $Kind; Text = $Text; Action = $Action; Confirm = [bool]$Confirm; Checked = [bool]$Checked; Children = @() }
}

function Get-Menu([string]$Brief, [string]$IntervalLine, [string]$UsageText = '') {
    $state, $age = Split-Brief $Brief
    $menu = @()
    $menu += New-Entry 'item' 'Open the synced folder' 'open-folder'
    $menu += New-Entry 'status' "${label}: $(Get-StateWords $Brief)$(Format-Age $age)" $null
    if ($null -ne (Get-Copies $Brief)) { $menu += New-Entry 'status' $exposedAdvice $null }
    if ($null -ne (Get-Silent $Brief)) { $menu += New-Entry 'status' $isolatedAdvice $null }
    if ($state -eq 'short') { $menu += New-Entry 'status' $shortAdvice $null }
    if ($state -eq 'unwritable') { $menu += New-Entry 'status' $unwritableAdvice $null }
    # What `itsanas space --brief` said, one status entry per line.
    foreach ($line in ($UsageText -split "`n")) {
        if ($line.Trim()) { $menu += New-Entry 'status' $line.Trim() $null }
    }
    $menu += New-Entry 'sep' '' $null
    if ($state -eq 'signed-out') {
        $menu += New-Entry 'item' 'Sign in...' @('signin')
    } else {
        if ($state -eq 'paused') {
            $menu += New-Entry 'item' 'Resume syncing' @('resume')
        } else {
            $pause = New-Entry 'menu' 'Pause syncing' $null
            $pause.Children = @(
                (New-Entry 'item' 'For 1 hour' @('pause', '--for', '1h') -Confirm),
                (New-Entry 'item' 'For 8 hours' @('pause', '--for', '8h') -Confirm),
                (New-Entry 'item' 'Until I resume' @('pause') -Confirm))
            $menu += $pause
        }
        $menu += New-Entry 'item' 'Sync now' @('sync-now')
        $current = Get-CurrentEvery $IntervalLine
        $every = New-Entry 'menu' 'Sync every' $null
        foreach ($choice in @(@('1 min', '1m', '1 min'), @('5 min', '5m', '5 min'), @('15 min', '15m', '15 min'),
                              @('1 hour', '1h', '1 h'), @('Automatic', 'auto', 'auto'))) {
            $every.Children += New-Entry 'item' $choice[0] @('interval', $choice[1]) -Checked:($current -eq $choice[2])
        }
        $menu += $every
        $menu += New-Entry 'sep' '' $null
        $menu += New-Entry 'item' 'Photos...' @('photos')
        $menu += New-Entry 'item' 'Settings...' @('settings')
        $menu += New-Entry 'item' 'Copy this account to a USB key...' @('settings', '--section', 'key')
        $menu += New-Entry 'item' 'Sign out...' @('signout') -Confirm
        $menu += New-Entry 'item' 'Remove this machine...' @('leave') -Confirm
    }
    $menu += New-Entry 'sep' '' $null
    $menu += New-Entry 'item' 'Open the log' 'open-log'
    $menu += New-Entry 'item' 'Restart' 'restart'
    $menu += New-Entry 'item' 'Quit the icon' 'quit'
    return ,$menu
}

# `itsanas update --brief`: the kind (ready, busy, fresh, updated) its first
# line begins with, and its lines, whose texts are drawn as they come.
function Get-UpdateLines([string]$Text) { return ,@($Text -split "`r?`n" | Where-Object { $_ }) }
function Get-UpdateKind([string]$Text) { return ("$((Get-UpdateLines $Text)[0])" -split ' ')[0] }

# What an update adds at the top of the menu: one press installs it.
function Get-UpdateEntries([string]$Text, [string]$Language) {
    $lines = Get-UpdateLines $Text
    if ($lines.Count -lt 2) { return ,@() }
    $entry = switch (Get-UpdateKind $Text) {
        'ready' { New-Entry 'item' $lines[1] @('update', '--lang', $Language) }
        'busy' { New-Entry 'status' $lines[1] $null }
        { $_ -in 'fresh', 'updated' } { New-Entry 'item' $lines[1] @('settings', '--section', 'news') }
    }
    if (-not $entry) { return ,@() }
    return ,@($entry, (New-Entry 'sep' '' $null))
}

# The notification of an update: once per version ready, and once for what is
# new (`fresh`, until this icon says it told).
function Get-UpdateNotice([string]$Before, [string]$Text) {
    $lines = Get-UpdateLines $Text
    if ((Get-UpdateKind $Text) -notin 'ready', 'fresh' -or $lines.Count -lt 3) { return $null }
    if ((Get-UpdateLines $Before)[0] -eq $lines[0]) { return $null }
    return $lines[2]
}

# The machines whose silence was said, once $Brief was told: forgotten when all
# is well again, kept through a pause or a sleep of this one.
function Get-SilenceSaid([string]$Brief, [string[]]$SilenceSaid) {
    $unseen = Get-Unseen $Brief
    if ($null -ne $unseen) { return @($SilenceSaid) + $unseen[1] | Select-Object -Unique }
    if ((Split-Brief $Brief)[0] -eq 'healthy') { return @() }
    return $SilenceSaid
}

function Get-CliArguments([string[]]$Arguments) {
    $all = @()
    if ($Instance) { $all += @('--instance', $Instance) }
    return $all + $Arguments
}

# One line per entry, in the format the other trays print (check-installers.sh).
function Write-Menu($Entries, [string]$Indent) {
    foreach ($entry in $Entries) {
        switch ($entry.Kind) {
            'sep' { "$Indent---" }
            'status' { "${Indent}status $($entry.Text)" }
            'menu' { "${Indent}menu $($entry.Text)"; Write-Menu $entry.Children "$Indent  " }
            default {
                $action = if ($entry.Action -is [array]) { 'itsanas ' + ((Get-CliArguments $entry.Action) -join ' ') } else { $entry.Action }
                $flags = ''
                if ($entry.Checked) { $flags += ' [checked]' }
                if ($entry.Confirm) { $flags += ' [confirm]' }
                "${Indent}item $($entry.Text) -> $action$flags"
            }
        }
    }
}

if ($PSBoundParameters.ContainsKey('Describe')) {
    $state, $age = Split-Brief $Describe
    "icon $(Get-Colour $state $Describe)"
    $said = Get-Notice $Previous $Describe $label $SaidAgo @(Get-SilenceSaid $Previous @())
    if ($said) { "notice $said" }
    $said = Get-UpdateNotice $PreviousUpdate $Update
    if ($said) { "notice $said" }
    Write-Menu (Get-UpdateEntries $Update 'en') ''
    Write-Menu (Get-Menu $Describe $Interval $Usage) ''
    exit 0
}

# ---------------------------------------------------------------- the icon

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$log = Join-Path $env:LOCALAPPDATA "itsanas\daemon$suffix.log"
$exe = Join-Path $PSScriptRoot 'itsanas.exe'
if (-not (Test-Path -LiteralPath $exe)) { $exe = Join-Path $env:LOCALAPPDATA 'Programs\itsanas\bin\itsanas.exe' }
if (-not (Test-Path -LiteralPath $exe)) { $exe = 'itsanas' }

# This node's entry in the Start menu, once: an entry a person deleted stays
# deleted (the mark), and one already there stays as it is. clean.ps1 and
# the Settings page's "Remove this machine" remove both. ITSANAS_PROGRAMS_DIR is for the tests only.
function New-StartEntry {
    $state = Join-Path $env:LOCALAPPDATA 'itsanas'
    $mark = Join-Path $state "app-entry$suffix"
    $programs = if ($env:ITSANAS_PROGRAMS_DIR) { $env:ITSANAS_PROGRAMS_DIR } else { [Environment]::GetFolderPath('Programs') }
    if (-not $programs -or (Test-Path -LiteralPath $mark)) { return }
    try {
        $path = Join-Path $programs $(if ($Instance) { "ITSaNAS settings ($Instance).lnk" } else { 'ITSaNAS settings.lnk' })
        if (-not (Test-Path -LiteralPath $path)) {
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut($path)
            $link.TargetPath = Join-Path $env:windir 'System32\conhost.exe'
            $link.Arguments = "$(Get-TrayArguments) -Open"
            $link.WorkingDirectory = $PSScriptRoot
            $link.Description = 'Opens the settings of ITSaNAS on this machine'
            $ico = Join-Path $PSScriptRoot 'itsanas.ico'
            if (Test-Path -LiteralPath $ico) { $link.IconLocation = $ico }
            $link.Save()
        }
        New-Item -ItemType Directory -Force -Path $state | Out-Null
        New-Item -ItemType File -Force -Path $mark | Out-Null
    } catch { }
}

# How this node's icon is started, the same words as its Startup shortcut.
function Get-TrayArguments {
    $words = "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$PSCommandPath`""
    if ($Instance) { $words += " -Instance $Instance" }
    return $words
}

if ($EntryOnly) { New-StartEntry; exit 0 }
if ($Open) {
    Start-Process -FilePath $exe -ArgumentList (Get-CliArguments @('settings')) -WindowStyle Hidden
    # conhost drops the quotes of a path without a space.
    $mine = '-File "?' + [regex]::Escape($PSCommandPath) + '"?' + $(if ($Instance) { " -Instance $Instance" }) + '\s*$'
    $runs = Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" | Where-Object { $_.CommandLine -match $mine }
    if (-not $runs) { Start-Process conhost.exe -ArgumentList (Get-TrayArguments) -WindowStyle Hidden }
    exit 0
}
New-StartEntry

function Invoke-Itsanas([string[]]$Arguments) {
    # @(...): with no -Instance a one-word command comes back from the function
    # as a lone string, and splatting a string passes it letter by letter
    # (`itsanas i n s t a n c e s`). Only the unnamed node's icon lost its
    # folder that way (Nicolas, 2026-10-14).
    $all = @(Get-CliArguments $Arguments)
    try { return (& $exe @all 2>$null) } catch { return $null }
}

# The ITSaNAS icon (itsanas.ico, copied beside itsanas.exe by setup and
# provision.ps1) with a small dot of the state's colour in its corner, drawn
# once per colour. Without the .ico (an old install), the dot alone, as before:
# a tray that shows nothing is worse than one that shows a plain dot.
# The account this icon is for, from `itsanas instances` ("NAME: account A, ..."):
# three accounts on one PC drew three identical icons, so a click could open
# the wrong person's folder (Nicolas, 2026-10-14). Its initial goes on the
# icon and its name in the tooltip and the dialogs.
$nodeName = if ($Instance) { $Instance } else { '(unnamed)' }
$nodeLine = @(Invoke-Itsanas @('instances')) | Where-Object { $_ -like "${nodeName}:*" } | Select-Object -First 1
$account = if ($nodeLine -and $nodeLine -match ': account ([^,\s]+),') { $Matches[1] } else { $Instance }
if ($account) { $label = "ITSaNAS $account" }
$initial = if ($account) { $account.Substring(0, 1).ToUpper() } else { '' }

$icoPath = Join-Path $PSScriptRoot 'itsanas.ico'
$base = $null
if (Test-Path -LiteralPath $icoPath) {
    try { $base = (New-Object System.Drawing.Icon $icoPath, 16, 16).ToBitmap() } catch { $base = $null }
}
$icons = @{}
foreach ($pair in @(@('green', 46, 160, 67), @('blue', 47, 111, 235), @('orange', 230, 140, 20),
                    @('red', 210, 45, 45), @('grey', 140, 140, 140))) {
    $bitmap = New-Object System.Drawing.Bitmap 16, 16
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $brush = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, $pair[1], $pair[2], $pair[3]))
    if ($base) {
        $graphics.DrawImage($base, 0, 0, 16, 16)
        # A white ring keeps the dot readable on any part of the icon.
        $graphics.FillEllipse([System.Drawing.Brushes]::White, 8, 8, 8, 8)
        $graphics.FillEllipse($brush, 9, 9, 6, 6)
    } else {
        $graphics.FillEllipse($brush, 1, 1, 14, 14)
    }
    if ($initial) {
        # The account's initial, top left, white on dark: legible at 16 px
        # and away from the state dot in the other corner.
        $graphics.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
        $graphics.FillRectangle((New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(230, 20, 40, 60))), 0, 0, 9, 10)
        $font = New-Object System.Drawing.Font 'Segoe UI', 6.5, ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Point)
        $graphics.DrawString($initial, $font, [System.Drawing.Brushes]::White, -1, -1)
        $font.Dispose()
    }
    $graphics.Dispose(); $brush.Dispose()
    $icons[$pair[0]] = [System.Drawing.Icon]::FromHandle($bitmap.GetHicon())
}

# The folder, from `itsanas instances`: "NAME: account A, home H, folder F reachable, ...".
function Get-SyncedFolder {
    $name = if ($Instance) { $Instance } else { '(unnamed)' }
    $line = @(Invoke-Itsanas @('instances')) | Where-Object { $_ -like "${name}:*" } | Select-Object -First 1
    if ($line -and $line -match ', folder (.+?) (reachable|UNREACHABLE),') { return $Matches[1] }
    return $null
}

$icon = New-Object System.Windows.Forms.NotifyIcon
$icon.Icon = $icons['orange']
$icon.Visible = $true

# What the commands said last. They are started and looked at by a timer, never
# waited on: on a busy machine each takes seconds, and the icon and its menu
# stood still for all three.
$script:said = @{ brief = ''; interval = ''; space = ''; update = '' }
$script:lastUpdate = ''
$language = (Get-UICulture).TwoLetterISOLanguageName
$startedAs = (Get-Item -LiteralPath $PSCommandPath).LastWriteTimeUtc
$script:reading = $null
$script:readAgain = $false
$script:polls = 0
$readPatience = 20

function Start-Reading([switch]$Everything) {
    if ($script:reading) { $script:readAgain = $true; return }
    $wanted = @{ brief = @('status', '--brief') }
    # These two change seldom: read every tenth time, when the menu opens and
    # after a choice, rather than two more processes every 30 s.
    if ($Everything -or $script:polls % 10 -eq 0) {
        $wanted.interval = @('interval')
        $wanted.space = @('space', '--brief')
    }
    if ($Everything -or $script:polls % 10 -eq 0 -or (Get-UpdateKind $script:said.update) -eq 'busy') {
        $wanted.update = @('update', '--brief', '--lang', $language)
    }
    $script:polls++
    $jobs = @{}
    foreach ($name in $wanted.Keys) {
        $out = [System.IO.Path]::GetTempFileName()
        $process = $null
        try {
            $process = Start-Process -FilePath $exe -ArgumentList (Get-CliArguments $wanted[$name]) -WindowStyle Hidden `
                -RedirectStandardOutput $out -RedirectStandardError "$out.err" -PassThru
        } catch { $process = $null }
        $jobs[$name] = @{ Process = $process; Out = $out }
    }
    $script:reading = @{ Jobs = $jobs; Since = [DateTime]::UtcNow }
}

function Test-Reading {
    if (-not $script:reading) { return }
    $late = ([DateTime]::UtcNow - $script:reading.Since).TotalSeconds -gt $readPatience
    $running = @($script:reading.Jobs.Values | Where-Object { $_.Process -and -not $_.Process.HasExited })
    if ($running -and -not $late) { return }
    foreach ($job in $running) { try { $job.Process.Kill(); $null = $job.Process.WaitForExit(1000) } catch { } }
    foreach ($name in @($script:reading.Jobs.Keys)) {
        $job = $script:reading.Jobs[$name]
        # Ended for being late: it said nothing, whatever it had begun to write.
        $script:said[$name] = if ($running -contains $job) { '' } else {
            (@(Get-Content -LiteralPath $job.Out -Encoding UTF8 -ErrorAction SilentlyContinue) -join "`n").Trim()
        }
        Remove-Item -LiteralPath $job.Out, "$($job.Out).err" -ErrorAction SilentlyContinue
    }
    $script:reading = $null
    Update-Icon
    Show-Update
    if ($script:readAgain) { $script:readAgain = $false; Start-Reading -Everything }
}

$script:lastBrief = ''
$script:lastSaidAt = 0
$script:silenceSaid = @()

# A Windows toast, kept in the notification centre: a balloon is not, and with
# "Do not disturb" on it was never seen at all (2026-12-01, a node with no
# copy elsewhere, on the laptop). The balloon stays for a Windows without the
# toast API.
function Show-Notice([string]$Text) {
    try {
        [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
        [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
        $xml = New-Object Windows.Data.Xml.Dom.XmlDocument
        $body = [System.Security.SecurityElement]::Escape($Text)
        $xml.LoadXml("<toast><visual><binding template=`"ToastGeneric`"><text>ITSaNAS</text><text>$body</text></binding></visual></toast>")
        $powershell = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
        [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($powershell).Show(
            (New-Object Windows.UI.Notifications.ToastNotification $xml))
    } catch {
        $icon.ShowBalloonTip(20000, 'ITSaNAS', $Text, [System.Windows.Forms.ToolTipIcon]::Warning)
    }
}

function Show-Update {
    $kind = Get-UpdateKind $script:said.update
    $told = Get-UpdateNotice $script:lastUpdate $script:said.update
    if ($kind -and $kind -ne 'busy') { $script:lastUpdate = $script:said.update }
    if ($told) { Show-Notice $told }
    if ($told -and $kind -eq 'fresh') {
        Start-Process -FilePath $exe -ArgumentList (Get-CliArguments @('update', '--told')) -WindowStyle Hidden
    }
}

# An update brought another version of this icon: it takes over.
function Test-OwnUpdate {
    if ($script:watched -or (Get-Item -LiteralPath $PSCommandPath).LastWriteTimeUtc -eq $startedAs) { return }
    Start-Process conhost.exe -ArgumentList (Get-TrayArguments) -WindowStyle Hidden
    $icon.Visible = $false
    [System.Windows.Forms.Application]::Exit()
}

function Update-Icon {
    $brief = ($script:said.brief -split "`n")[0]
    $state, $age = Split-Brief $brief
    $icon.Icon = $icons[(Get-Colour $state $brief)]
    # A tooltip is capped at 63 characters by Windows: cut at a word, said so,
    # not mid-word ("copies elsewhe", 2026-12-01).
    $text = "${label}: $(Get-StateWords $brief)$(Format-Age $age)"
    if ($text.Length -gt 63) {
        $cut = $text.Substring(0, 62)
        $space = $cut.LastIndexOf(' ')
        if ($space -gt 40) { $cut = $cut.Substring(0, $space) }
        $text = "$cut$([char]0x2026)"
    }
    $icon.Text = $text
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $said = Get-Notice $script:lastBrief $brief $label ($now - $script:lastSaidAt) $script:silenceSaid
    $script:silenceSaid = @(Get-SilenceSaid $brief $script:silenceSaid)
    # No answer (a command ended for being late) is no news: taken for a state,
    # the next answer told the same alert again.
    if ($brief) { $script:lastBrief = $brief }
    if ($said) { Show-Notice $said; $script:lastSaidAt = $now }
}

function Show-Message([string]$Text) {
    [System.Windows.Forms.MessageBox]::Show($Text, $label) | Out-Null
}

function Open-Folder {
    $folder = Get-SyncedFolder
    if ($folder -and (Test-Path -LiteralPath $folder)) {
        Start-Process explorer.exe $folder
    } else {
        Show-Message "No synced folder is set for $label, or it is not reachable. Set one in Settings..."
    }
}

# Started hidden, its output kept, and watched by a timer: the menu stays
# responsive, and the person still learns what happened.
$script:watched = $null
function Start-Watched([string[]]$Arguments, [string]$What) {
    $out = [System.IO.Path]::GetTempFileName()
    $none = [System.IO.Path]::GetTempFileName()
    $process = Start-Process -FilePath $exe -ArgumentList (Get-CliArguments $Arguments) -WindowStyle Hidden `
        -RedirectStandardOutput $out -RedirectStandardError "$out.err" -RedirectStandardInput $none -PassThru
    $script:watched = @{ Process = $process; Out = $out; None = $none; What = $What }
}

function Test-Watched {
    $job = $script:watched
    if (-not $job -or -not $job.Process.HasExited) { return }
    $said = ((Get-Content -LiteralPath $job.Out, "$($job.Out).err" -Encoding UTF8 -ErrorAction SilentlyContinue) -join "`n").Trim()
    Remove-Item -LiteralPath $job.Out, "$($job.Out).err", $job.None -ErrorAction SilentlyContinue
    $script:watched = $null
    # An update (no `What`) says it all itself.
    if (-not $job.What) { Show-Message $said } elseif ($job.Process.ExitCode -eq 0) { Show-Message "$($job.What) done.`n`n$said" } else { Show-Message "$($job.What) did not work:`n`n$said" }
    Start-Reading -Everything
}

# Sign in asks for the passphrase, so it runs where the person can type it.
function Start-InWindow([string[]]$Arguments) {
    $quoted = (@($exe) + (Get-CliArguments $Arguments) | ForEach-Object { "'" + ($_ -replace "'", "''") + "'" })
    $command = "& $($quoted -join ' '); Read-Host 'Press Enter to close this window'"
    # Encoded, because Windows PowerShell 5 joins -ArgumentList with spaces and
    # quotes nothing: a path with a space would split the command.
    $encoded = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($command))
    Start-Process powershell.exe -ArgumentList @('-NoProfile', '-EncodedCommand', $encoded)
}

function Confirm-Entry($entry) {
    if (-not $entry.Confirm) { return $true }
    if ($entry.Action[0] -eq 'signout') {
        $question = "Sign out of $label on this machine?`n`n$signoutWords"
    } elseif ($entry.Action[0] -eq 'leave') {
        $question = "Remove this machine from $label?`n`n$removeWords"
    } else {
        $lasts = switch ($entry.Text) { 'For 1 hour' { 'for 1 hour' } 'For 8 hours' { 'for 8 hours' } default { 'until you resume it' } }
        $question = "Pause syncing on this machine $lasts?`n`n$pauseWords"
    }
    $answer = [System.Windows.Forms.MessageBox]::Show($question, $label, [System.Windows.Forms.MessageBoxButtons]::OKCancel)
    return $answer -eq [System.Windows.Forms.DialogResult]::OK
}

function Invoke-Entry($entry) {
    if (-not (Confirm-Entry $entry)) { return }
    if ($entry.Action -is [array]) {
        switch ($entry.Action[0]) {
            { $_ -in 'settings', 'photos' } { Start-Process -FilePath $exe -ArgumentList (Get-CliArguments $entry.Action) -WindowStyle Hidden }
            'signin' { Start-InWindow @('signin') }
            'signout' { Start-Watched @('signout') 'Sign out' }
            'update' {
                if ($script:watched) { break }
                $started = (Get-UpdateLines $script:said.update)[3]
                if ($started) { Show-Notice $started }
                Start-Watched $entry.Action ''
            }
            'leave' {
                # The daemon holds the store open: it stops before the drain can.
                Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
                Start-InWindow @('leave')
            }
            'sync-now' {
                if (-not @(Invoke-Itsanas @('sync-now'))) { Show-Message "Not asked: syncing is paused, or no daemon is running for $label." }
            }
            default { Invoke-Itsanas $entry.Action | Out-Null }
        }
        Start-Reading -Everything
        return
    }
    switch ($entry.Action) {
        'open-folder' { Open-Folder }
        'open-log' { if (Test-Path -LiteralPath $log) { Start-Process notepad.exe $log } else { Show-Message "No log yet at $log" } }
        'restart' {
            try {
                # Signing in on a machine signed in is a restart, but asks: the
                # daemon is told instead, since ending its task leaves it and
                # its wrapper running (lifecycle.rs), beside the ones started.
                if ($nodeLine -match ', home (.+?), (no folder|folder )') {
                    $node = $Matches[1]
                    $before = @(Invoke-Itsanas @('instances')) | Where-Object { $_ -like "${nodeName}:*" } | Select-Object -First 1
                    if ($before -like '*daemon running') {
                        [System.IO.File]::WriteAllText((Join-Path $node 'lifecycle'), 'restart')
                    }
                }
                # A node stopped on purpose starts again when asked to.
                Remove-Item -LiteralPath (Join-Path $env:LOCALAPPDATA "itsanas\stopped$suffix") -Force -ErrorAction SilentlyContinue
                Start-ScheduledTask -TaskName $taskName
            } catch { Show-Message "No scheduled task $taskName to restart." }
            Start-Reading -Everything
        }
        'quit' { $icon.Visible = $false; [System.Windows.Forms.Application]::Exit() }
    }
}

# The entry rides on the item's Tag: GetNewClosure() would capture it, but
# would also hide this script's functions from the handler.
function Add-Entries($Items, $Entries) {
    foreach ($entry in $Entries) {
        switch ($entry.Kind) {
            'sep' { $Items.Add('-') | Out-Null }
            'status' { $item = $Items.Add($entry.Text); $item.Enabled = $false }
            'menu' {
                $sub = New-Object System.Windows.Forms.ToolStripMenuItem($entry.Text)
                Add-Entries $sub.DropDownItems $entry.Children
                $Items.Add($sub) | Out-Null
            }
            default {
                $item = $Items.Add($entry.Text, $null, { param($sender, $click) Invoke-Entry $sender.Tag })
                $item.Tag = $entry
                $item.Checked = $entry.Checked
            }
        }
    }
}

# Built each time it opens from what was last read, 30 seconds ago at most for
# the state, and read again for the next time.
$menu = New-Object System.Windows.Forms.ContextMenuStrip
$menu.add_Opening({
    param($sender, $opening)
    $menu.Items.Clear()
    # The space figures are here: the tooltip keeps its 63 characters for the state.
    Add-Entries $menu.Items (Get-UpdateEntries $script:said.update $language)
    Add-Entries $menu.Items (Get-Menu ($script:said.brief -split "`n")[0] ($script:said.interval -split "`n")[0] $script:said.space)
    Start-Reading -Everything
    # An empty strip is cancelled before it opens; give it the entries first.
    $opening.Cancel = $false
})
$menu.Items.Add('...') | Out-Null
$icon.ContextMenuStrip = $menu

$icon.add_MouseClick({
    param($source, $click)
    if ($click.Button -eq [System.Windows.Forms.MouseButtons]::Left) { Open-Folder }
})

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 30000
$timer.add_Tick({ Test-OwnUpdate; if (-not $script:reading) { Start-Reading } })
$timer.Start()
$watcher = New-Object System.Windows.Forms.Timer
$watcher.Interval = 1000
$watcher.add_Tick({ Test-Reading; Test-Watched })
$watcher.Start()
Start-Reading -Everything

[System.Windows.Forms.Application]::Run()
$icon.Dispose()
