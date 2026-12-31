<#
.SYNOPSIS
    Remove everything an ITSaNAS install put on this machine.

.DESCRIPTION
    Two scripts install things here — `windows.ps1` puts the programs in place,
    `provision.ps1` creates the account, the scheduled task, the tray icon's
    Startup shortcut and the file holding the passphrase — and until now nothing took them away. Uninstalling meant
    remembering six paths, two of them written by a script the person may never
    have read, and one of them a file holding a passphrase.

    An install that cannot be undone is not an install anybody should trust with
    a disk. It is also, in practice, how a machine ends up with two versions of
    the same daemon and a task pointing at a binary that is no longer there.

    **The account is not removed unless asked twice.** `keystore.bin` holds this
    machine's sealed copy of the master secret, and the store holds the only
    copy of anything not yet replicated elsewhere. That is losing data, not
    uninstalling a program, so it takes its own switch.

    The dry run is the default, because the first thing anybody does with an
    unfamiliar clean-up script is run it to see what it says.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File install\clean.ps1
    powershell -ExecutionPolicy Bypass -File install\clean.ps1 -Yes
    powershell -ExecutionPolicy Bypass -File install\clean.ps1 -Yes -PurgeAccount
    powershell -ExecutionPolicy Bypass -File install\clean.ps1 -Yes -PurgeAccount -PurgeFolder
#>
[CmdletBinding()]
param(
    [switch]$Yes,
    [switch]$PurgeAccount,
    # With -PurgeAccount: the account's synced folder too, and only a folder
    # holding the .itsanas-folder marker.
    [switch]$PurgeFolder,
    # Minutes -PurgeAccount waits for the owners to re-place what this machine
    # holds for them alone (`itsanas leave --drain-for`). 0 skips the drain.
    [ValidateRange(0, 120)][int]$DrainFor = 30,
    # One named instance only: its task, passphrase file, wrapper, logs and, with
    # -PurgeAccount, its node. The programs and the other nodes stay.
    [string]$Instance = '',
    # Remove an account without its passphrase: for a scripted wipe of one's
    # own machine only (scripts/fleet-reset.ps1).
    [switch]$WithoutPassphrase,
    [string]$NodeHome = $(if ($Instance) { "$env:USERPROFILE\.itsanas-$Instance" } elseif ($env:ITSANAS_HOME) { $env:ITSANAS_HOME } else { "$env:USERPROFILE\.itsanas" })
)

# Not `Stop`: several of the probes below are expected to fail on a machine that
# never had this installed, and a missing scheduled task is an answer rather
# than an error. The same reasoning as `provision.ps1`, which was bitten by it.
$ErrorActionPreference = 'Continue'

$programs = "$env:LOCALAPPDATA\Programs\itsanas"
$state = "$env:LOCALAPPDATA\itsanas"

# The account is about to go, and with it what this machine holds for other
# members: drain first (§8 0w (7)), with the task already stopped because one
# process at a time holds a node. `leave` never refuses to finish. The
# passphrase is read exactly as the task's wrapper reads it
# (`setup/service/texts.rs`): untrimmed, so one ending in a space still opens it.
function Invoke-DrainBeforePurge([string]$secretFile) {
    $exe = Join-Path $programs 'itsanas.exe'
    if (-not $PurgeAccount -or -not (Test-Path "$NodeHome\keystore.bin") -or -not (Test-Path $exe)) { return }
    if (Test-Path $secretFile) { $env:ITSANAS_PASSPHRASE = Get-Content $secretFile -Raw }
    & $exe --home $NodeHome leave --drain-for $DrainFor
    if ($LASTEXITCODE -ne 0) { Write-Warning "the drain did not run; the owners stop counting this machine after their next audits" }
    Remove-Item Env:ITSANAS_PASSPHRASE -ErrorAction SilentlyContinue
}
# Deleting an account takes its passphrase, typed (or ITSANAS_PASSPHRASE from
# the caller), never the task's file: on a PC several people share, one of
# them cleaning up must not remove another's node by mistake (Nicolas,
# 2026-10-14). Against someone with this Windows login it is no lock: they can
# delete the folder by hand; separate Windows accounts are.
function Assert-Passphrase {
    if (-not $PurgeAccount -or -not (Test-Path "$NodeHome\keystore.bin")) { return }
    if ($WithoutPassphrase) { Write-Warning "-WithoutPassphrase: removing $NodeHome without checking it is yours"; return }
    $exe = Join-Path $programs 'itsanas.exe'
    if (-not (Test-Path $exe)) {
        Write-Host "no itsanas.exe here to check the passphrase of $NodeHome with; nothing was removed."
        Write-Host 'Pass -WithoutPassphrase to remove it unchecked.'
        exit 1
    }
    & $exe --home $NodeHome check-passphrase
    if ($LASTEXITCODE -ne 0) {
        Write-Host "that is not the passphrase of ${NodeHome}: nothing was removed."
        Write-Host 'Lost it? Restore the account elsewhere from its 24 words; this node can then go with -WithoutPassphrase.'
        exit 1
    }
}
if ($PurgeFolder -and -not $PurgeAccount) {
    Write-Host "-PurgeFolder goes with -PurgeAccount: the folder of an account that stays is its own business"
    exit 2
}

# The synced folder of a node, for -PurgeFolder: its config's `folder = `
# line. Only a directory holding the marker is removed (Test-SyncedFolder), so
# a config pointing at a home directory or a drive root never empties it.
function Get-SyncedFolder([string]$nodeHome) {
    if (-not $PurgeFolder) { return $null }
    $config = Join-Path $nodeHome 'config'
    if (-not (Test-Path -LiteralPath $config)) { return $null }
    # The program writes it in UTF-8 without a mark, which Windows PowerShell
    # 5.1 would read as ANSI: a folder with an accent was never found.
    $line = Get-Content -LiteralPath $config -Encoding UTF8 | Where-Object { $_.StartsWith('folder = ') } | Select-Object -First 1
    if (-not $line) { return $null }
    return $line.Substring(9)
}

function Test-SyncedFolder([string]$folder) {
    return (Test-Path -LiteralPath (Join-Path $folder '.itsanas-folder'))
}

function Show-FolderPlan([string]$nodeHome) {
    if (-not $PurgeFolder) { return }
    $folder = Get-SyncedFolder $nodeHome
    if (-not $folder) { Plan "no synced folder is set for this node" }
    elseif (Test-SyncedFolder $folder) { Plan "REMOVE $folder - the synced folder and every file in it, on this machine" }
    else { Plan "keep $folder - it is gone, or holds no .itsanas-folder marker: remove it yourself if it is yours" }
}

function Remove-SyncedFolder([string]$nodeHome) {
    $folder = Get-SyncedFolder $nodeHome
    if (-not $folder) { return }
    if (-not (Test-SyncedFolder $folder)) {
        # The config that names it goes with the account: said while it is known.
        Write-Warning "$folder was left: it is gone, or holds no .itsanas-folder marker. Remove it yourself if it is yours."
        return
    }
    Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $folder) { Write-Warning "$folder could not be removed whole: files are left in it" }
    else { Write-Host "synced folder removed: $folder" }
}

$taskName = 'ITSaNAS'
# Where provision.ps1 puts the tray icon's logon shortcut: "ITSaNAS tray.lnk"
# for the default node, "ITSaNAS tray (NAME).lnk" for an instance. The name
# must stay the one provision.ps1 writes; scripts/check-installers.sh reads it
# from there and checks this removes that one and no sibling's.
$startup = if ($env:ITSANAS_STARTUP_DIR) { $env:ITSANAS_STARTUP_DIR } else { [Environment]::GetFolderPath('Startup') }
# The Start-menu entry the tray made, "ITSaNAS settings.lnk" or "ITSaNAS
# settings (NAME).lnk", and its mark in $state.
$entries = if ($env:ITSANAS_PROGRAMS_DIR) { $env:ITSANAS_PROGRAMS_DIR } else { [Environment]::GetFolderPath('Programs') }

function Plan([string]$line) { Write-Host "  $line" }

# Ending the task leaves its wrapper and the daemon running (lifecycle.rs):
# "removed" was printed over a node that went on syncing until sign-out. The
# daemon is asked to stop first, and what is left of this instance is ended.
function Stop-InstanceDaemon {
    if (-not (Get-Command Get-CimInstance -ErrorAction SilentlyContinue)) { return }
    $wrapper = "run-daemon-$Instance.ps1"
    $find = {
        $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
        $shells = @($all | Where-Object { $_.Name -match '^(powershell|pwsh|conhost)\.exe$' -and $_.CommandLine -and $_.CommandLine.Contains($wrapper) })
        $daemons = @($all | Where-Object { $_.Name -eq 'itsanas.exe' -and $shells.ProcessId -contains $_.ParentProcessId })
        , @($shells + $daemons)
    }
    $left = & $find
    if ($left.Count -eq 0) { return }
    if (Test-Path -LiteralPath $NodeHome) {
        [System.IO.File]::WriteAllText((Join-Path $NodeHome 'lifecycle'), 'stop')
        for ($i = 0; $i -lt 30 -and $left.Count -gt 0; $i++) { Start-Sleep -Seconds 1; $left = & $find }
    }
    foreach ($process in $left) { Stop-Process -Id $process.ProcessId -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath (Join-Path $NodeHome 'lifecycle') -Force -ErrorAction SilentlyContinue
}

if ($Instance) {
    if ($Instance -cnotmatch '^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$' -or $Instance -ceq 'passphrase') {
        Write-Host "-Instance must be lowercase letters, digits and inner dashes"
        exit 2
    }
    $taskName = "ITSaNAS-$Instance"
    $files = @("$state\passphrase-$Instance.txt", "$state\run-daemon-$Instance.ps1",
        "$state\daemon-$Instance.log", "$state\daemon-$Instance.log.1", "$state\stopped-$Instance", "$state\app-entry-$Instance")
    # This instance's icon at logon, by its literal name: a wildcard here would
    # take a sibling's. An icon already showing stays until logoff or its Quit.
    if ($startup) { $files += Join-Path $startup "ITSaNAS tray ($Instance).lnk" }
    if ($entries) { $files += Join-Path $entries "ITSaNAS settings ($Instance).lnk" }
    Write-Host "ITSaNAS clean-up, instance $Instance"
    Write-Host ""
    Write-Host "Only this instance. The programs and every other node on this machine"
    Write-Host "stay; run without -Instance to remove the whole install."
    Write-Host ""
    $task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    if ($task) { Plan "stop and remove the task '$taskName'" } else { Plan "no task named '$taskName'" }
    foreach ($file in $files) { if (Test-Path $file) { Plan "remove $file" } }
    if (Test-Path $NodeHome) {
        if ($PurgeAccount) { Plan "REMOVE $NodeHome - the sealed master secret and every chunk of this instance"; Show-FolderPlan $NodeHome }
        else { Plan "keep $NodeHome (pass -PurgeAccount to remove it)" }
    } else { Plan "no node at $NodeHome" }
    if (-not $Yes) {
        Write-Host ""
        Write-Host "Nothing was changed. Add -Yes to do it."
        exit 0
    }
    Assert-Passphrase
    if ($task) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
    }
    Stop-InstanceDaemon
    Invoke-DrainBeforePurge "$state\passphrase-$Instance.txt"
    foreach ($file in $files) { Remove-Item $file -Force -ErrorAction SilentlyContinue }
    if ($PurgeAccount -and (Test-Path $NodeHome)) {
        Remove-SyncedFolder $NodeHome
        Remove-Item $NodeHome -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host "instance $Instance removed"
    exit 0
}

Write-Host "ITSaNAS clean-up"
Write-Host ""

Write-Host "the scheduled task"
$task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($task) {
    Plan "stop and remove the task '$taskName' (state: $($task.State))"
} else {
    Plan "no task named '$taskName'"
}
$instanceTasks = @(Get-ScheduledTask -TaskName 'ITSaNAS-*' -ErrorAction SilentlyContinue)
foreach ($other in $instanceTasks) { Plan "stop and remove the instance task '$($other.TaskName)'" }
$running = @(Get-Process itsanas, itsanas-drive -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) { Plan "stop $($running.Count) running process(es)" }

Write-Host ""
Write-Host "the programs"
if (Test-Path $programs) { Plan "remove $programs" } else { Plan "nothing at $programs" }

Write-Host ""
Write-Host "the passphrase and the wrapper"
foreach ($file in @("$state\passphrase.txt", "$state\run-daemon.ps1", "$state\sampler.ps1")) {
    if (Test-Path $file) { Plan "remove $file" }
}
if (Test-Path $state) { Plan "remove the logs in $state" }

# Every node's icon goes: the programs go too, and with them the tray script
# each shortcut runs.
$trayLinks = @()
if ($startup) { $trayLinks = @(Get-ChildItem -LiteralPath $startup -Filter 'ITSaNAS tray*.lnk' -ErrorAction SilentlyContinue) }
if ($entries) { $trayLinks += @(Get-ChildItem -LiteralPath $entries -Filter 'ITSaNAS settings*.lnk' -ErrorAction SilentlyContinue) }
if ($trayLinks.Count -gt 0) {
    Write-Host ""
    Write-Host "the tray icons at logon and the Start-menu entries"
    foreach ($link in $trayLinks) { Plan "remove $($link.FullName)" }
}

Write-Host ""
Write-Host "the account"
if (Test-Path $NodeHome) {
    if ($PurgeAccount) {
        Plan "REMOVE $NodeHome - the sealed master secret and every chunk on this machine"
        Plan "anything here and nowhere else is gone for good"
        Show-FolderPlan $NodeHome
    } else {
        Plan "keep $NodeHome (pass -PurgeAccount to remove it)"
    }
} else {
    Plan "no node at $NodeHome"
}
foreach ($instanceHome in @(Get-ChildItem -Directory -Force "$env:USERPROFILE\.itsanas-*" -ErrorAction SilentlyContinue)) {
    Plan "keep $($instanceHome.FullName) (an instance: clean.ps1 -Instance NAME -PurgeAccount)"
}

if (-not $Yes) {
    Write-Host ""
    Write-Host "Nothing was changed. Add -Yes to do it."
    exit 0
}

# Before anything stops: a refused passphrase leaves the PC as it was.
Assert-Passphrase

Write-Host ""

# The task first. Removing a binary out from under a running daemon leaves a
# process with a deleted executable, which restarts into nothing.
if ($task) {
    Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
}
foreach ($other in $instanceTasks) {
    Stop-ScheduledTask -TaskName $other.TaskName -ErrorAction SilentlyContinue
    Unregister-ScheduledTask -TaskName $other.TaskName -Confirm:$false -ErrorAction SilentlyContinue
}
Get-Process itsanas, itsanas-drive -ErrorAction SilentlyContinue |
    Stop-Process -Force -ErrorAction SilentlyContinue
# The program that opens an invitation's link goes too.
Remove-Item -LiteralPath 'HKCU:\Software\Classes\itsanas' -Recurse -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2
Write-Host "task and processes stopped"
Invoke-DrainBeforePurge "$state\passphrase.txt"

if (Test-Path $programs) {
    Remove-Item $programs -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "programs removed"
}

if (Test-Path $state) {
    Remove-Item $state -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "passphrase, wrapper and logs removed"
}

foreach ($link in $trayLinks) { Remove-Item -LiteralPath $link.FullName -Force -ErrorAction SilentlyContinue }
if ($trayLinks.Count -gt 0) { Write-Host "tray icons no longer start at logon" }

if ($PurgeAccount -and (Test-Path $NodeHome)) {
    Remove-SyncedFolder $NodeHome
    Remove-Item $NodeHome -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "account removed from $NodeHome"
} elseif (Test-Path $NodeHome) {
    Write-Host "account left at $NodeHome"
}

# A daemon that is gone is still a holder in somebody else's ledger until they
# notice. Saying so is the difference between "I uninstalled it" and "my
# friend's replica count silently dropped".
Write-Host ""
Write-Host "Note: other members still count this machine as holding their data until"
Write-Host "their next audit withdraws it. If this was a host for somebody, tell them."
