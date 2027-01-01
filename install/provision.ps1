# Take a Windows machine with nothing on it to a running ITSaNAS node.
#
#   $env:ITSANAS_PASSPHRASE = '...'
#   powershell -ExecutionPolicy Bypass -File install\provision.ps1 -Username nicolas -Pledge 100G -Keep 10G
#
# What this is, and why it is not `windows.ps1`
# ---------------------------------------------
#
# `install/windows.ps1` compiles and installs. That is all it does: it touches
# no keys, creates no account, and writes no secret. Getting from "installed" to
# "a node that is actually a member of something" was six more commands typed by
# hand, in an order nobody had written down, half of them needing values from
# another machine. This is that order, written down.
#
# It is the Windows half of `install/provision.sh`, and it carries the same
# lessons, each of which cost a broken run on real hardware:
#
#   * **The passphrase comes from the environment, never an argument.**
#     Arguments are visible to every process on the machine and land in shell
#     history.
#
#   * **The secret file is locked down before the secret goes into it**, not
#     after. The other order leaves a window in which it is readable by
#     everyone, and the window is exactly as long as the machine is slow.
#
#   * **Idempotence is decided by looking for the keystore, not by asking the
#     program.** `itsanas status` exits non-zero when there is no node *and*
#     when there is one that a running daemon holds open. Those are the two
#     cases the check exists to tell apart, and on Linux the first version got
#     it wrong: on a machine where provisioning had already succeeded -- which
#     is a machine whose daemon is running -- it decided there was no node.
#
#   * **The store has one writer.** Every step below opens it, so a running
#     daemon is stopped first and started again at the end.
#
#   * **The summary reports what happened.** Not what was meant to happen: the
#     Linux version printed "watch it with journalctl" on a machine where the
#     service had never been created.

[CmdletBinding()]
param(
    # The account this machine belongs to. Required unless -PhraseFile restores
    # an existing one.
    [string] $Username = '',

    # Restore an existing account from its 24 words instead of creating one.
    [string] $PhraseFile = '',

    # Space offered to other members, e.g. 100G.
    [string] $Pledge = '',

    # Space this machine may use for your own data, e.g. 10G (or 'all'). Bounded
    # by the free space on the disk the node sits on and by what -Pledge earns,
    # and refused here rather than a fortnight later by a coordinator.
    [string] $Keep = '',
    # Whether your other machines and your phone may change the space this one
    # offers, and pause it. Off unless chosen; later: itsanas tend allow on|off
    [ValidateSet('', 'on', 'off')]
    [string] $RemoteSettings = '',

    # The directory kept in step with the account.
    [string] $Folder = '',

    # Where members find each other, and the device id you pin it to.
    [string] $Coordinator = '',
    [string] $CoordinatorDevice = '',

    # An invitation, if the coordinator needs one.
    [string] $Invite = '',

    # Address this node serves on. Only needed when something already holds
    # 9797 here.
    [string] $Listen = '',

    # What to publish, when members outside this network reach this machine at
    # a forwarded port or a public IPv6 address. Leave it out on a laptop: a
    # machine that moves has no address another network can dial, and takes
    # part by dialling out.
    [string] $Announce = '',

    # A peer to sync with directly. Repeatable.
    [string[]] $Peer = @(),

    # A further node on this machine, usually for another account: its own home
    # (~\.itsanas-NAME), scheduled task (ITSaNAS-NAME), passphrase file and log.
    [string] $Instance = '',

    # Remove what a previous install put here, then stop. A dry run on its own;
    # add -Yes to do it, -PurgeAccount to take the node itself. It hands over to
    # clean.ps1, which is the only uninstaller.
    [switch] $Clean,
    [switch] $PurgeAccount,

    # Only meaningful with -Clean: without it the clean-up is a dry run.
    [switch] $Yes,

    # Do not register a scheduled task to start the daemon at logon.
    [switch] $NoTask,

    # Do not start the tray icon (scripts/itsanas-tray.ps1) at logon.
    [switch] $NoTray,

    # The binary is already here; only configure.
    [switch] $NoInstall
)


# Delegation, not a second implementation. There is one uninstaller and it lives
# in clean.ps1. Placed before every other check because -Clean is what somebody
# reaches for when the install is broken, and it must not first have to satisfy
# the checks that a working install would pass.
if ($Clean) {
    $cleaner = Join-Path $PSScriptRoot 'clean.ps1'
    if (-not (Test-Path -LiteralPath $cleaner)) {
        Write-Host ''
        Write-Host 'error -Clean needs the checkout'
        Write-Host '      Run install/clean.ps1 from a clone of the repository.'
        exit 1
    }
    $LASTEXITCODE = 0
    & $cleaner -Yes:$Yes -PurgeAccount:$PurgeAccount -Instance $Instance
    exit $LASTEXITCODE
}

$ErrorActionPreference = 'Stop'

$colour = -not $env:NO_COLOR -and $Host.UI.SupportsVirtualTerminal
function Write-Step { param($m) Write-Host ""; Write-Host "==> $m" }
function Write-Ok   { param($m) Write-Host "  ok   $m" }
function Write-Warn { param($m) Write-Host "  warn $m" }
function Write-Info { param($m) Write-Host "       $m" }
function Die {
    param([string] $Message, [string[]] $Detail = @())
    Write-Host ""
    Write-Host "error $Message"
    foreach ($line in $Detail) { Write-Host "      $line" }
    exit 1
}

# The passphrase file as `itsanas setup` writes it: UTF-8, with a mark when it
# holds an accent, or Windows PowerShell reads it back in the ANSI code page.
# Into a file that is there, which keeps its permissions.
function Write-PassphraseText([string] $Path, [string] $Text) {
    $mark = $Text -match '[^\x00-\x7F]'
    [System.IO.File]::WriteAllText($Path, $Text, (New-Object System.Text.UTF8Encoding $mark))
}

# SHA-256 without `Get-FileHash`.
#
# `Get-FileHash` lives in Microsoft.PowerShell.Utility and is normally
# autoloaded, and "normally" is doing a lot of work in that sentence: run under
# `powershell.exe -NoProfile` from a non-interactive parent, this script died
# with "Le terme Get-FileHash n'est pas reconnu". The check that proves the
# install works is not the place to depend on a module resolving. .NET is
# always there.
function Get-Sha256 {
    param([string] $Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
        } finally { $stream.Dispose() }
    } finally { $sha.Dispose() }
}

# Same reasoning as windows.ps1's -Prefix default: `Join-Path` refuses a null
# first argument, and the resulting message names a parameter called 'Path'
# and nothing about this script. LOCALAPPDATA is set for every interactive
# Windows session; when it is not -- a stripped service environment -- say so
# here rather than three lines later in somebody else's words.
if (-not $env:LOCALAPPDATA) {
    Die 'LOCALAPPDATA is not set' @(
        'This script installs into %LOCALAPPDATA%\Programs\itsanas and keeps the',
        'service passphrase in %LOCALAPPDATA%\itsanas. Neither has a fallback.',
        'Run it from an ordinary interactive session.'
    )
}

$binDir = Join-Path $env:LOCALAPPDATA 'Programs\itsanas\bin'
$bin = Join-Path $binDir 'itsanas.exe'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
# A named instance gets its own name on everything that would collide. The
# listen port is chosen by `itsanas init` and `login`, which look at the other
# nodes beside this one.
if ($Instance -and $Instance -cnotmatch '^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$') {
    Die '-Instance must be lowercase letters, digits and inner dashes' @(
        'It names a scheduled task, a directory and a file, so nothing that needs quoting.'
    )
}
# The same names as provision.sh and the CLI (config::instance_home), so an
# instance created here can be named there.
if ($Instance -ceq 'passphrase') {
    Die '-Instance passphrase is reserved' @(
        'provision.sh keeps the default node''s passphrase in ~/.itsanas-passphrase.'
    )
}
$suffix = if ($Instance) { "-$Instance" } else { '' }
$taskName = "ITSaNAS$suffix"
$secretDir = Join-Path $env:LOCALAPPDATA 'itsanas'
$secretFile = Join-Path $secretDir "passphrase$suffix.txt"
$instanceHome = ''
if ($Instance) {
    $instanceHome = Join-Path $env:USERPROFILE ".itsanas-$Instance"
    if ($env:ITSANAS_HOME -and $env:ITSANAS_HOME -ne $instanceHome) {
        Die 'ITSANAS_HOME and -Instance disagree' @("-Instance $Instance keeps its node in $instanceHome.")
    }
    $env:ITSANAS_HOME = $instanceHome
}

# ------------------------------------------------------------ what was asked

Write-Host "ITSaNAS provisioning for Windows"
Write-Step 'Checking what was asked for'

$passphrase = $env:ITSANAS_PASSPHRASE
if ([string]::IsNullOrWhiteSpace($passphrase)) {
    Die 'no passphrase' @(
        'It unlocks this machine''s keystore, and the daemon needs it at every',
        'start, so it has to be somewhere a background task can read it.',
        '',
        '  $env:ITSANAS_PASSPHRASE = ''a long one you have written down''',
        '',
        'It is taken from the environment and not from an argument because',
        'arguments are visible to every process on this machine.'
    )
}
Write-Ok 'passphrase supplied'

# Said before the build rather than after it. Only for an account about to be
# made: a node already here keeps the passphrase it has, whatever its length.
# The binary holds the whole rule (6 to 128 characters); this is the early word
# on the usual mistake.
$homeNow = if ($env:ITSANAS_HOME) { $env:ITSANAS_HOME } else { Join-Path $env:USERPROFILE '.itsanas' }
if ((-not (Test-Path -LiteralPath (Join-Path $homeNow 'keystore.bin'))) -and $passphrase.Length -lt 6) {
    Die 'ITSANAS_PASSPHRASE is too short for a new account' @('A new passphrase is 6 to 128 characters.')
}

if ($PhraseFile) {
    if (-not (Test-Path -LiteralPath $PhraseFile)) { Die "cannot read $PhraseFile" }
    Write-Ok "restoring an existing account from $PhraseFile"
    if (-not $Username) { Die '-PhraseFile also needs -Username' }
} elseif (-not $Username) {
    Die 'no -Username' @('This machine has to belong to an account. Pick a name.')
} else {
    Write-Ok "no phrase given, so this machine creates the account $Username"
}

# ------------------------------------------------------------------- install

if (-not $NoInstall) {
    Write-Step 'The binary'
    $installer = Join-Path $here 'windows.ps1'
    if (-not (Test-Path -LiteralPath $installer)) {
        Die "windows.ps1 is not next to this script" @(
            "Run this from a checkout, or install first and re-run with -NoInstall."
        )
    }
    # -NoSmoke because this script runs its own check at the end, against the
    # account it just made rather than against a throwaway one.
    & powershell -NoProfile -ExecutionPolicy Bypass -File $installer -Yes -NoSmoke
    if ($LASTEXITCODE -ne 0) { Die 'the installer failed' @('Its output is above.') }
}

if (-not (Test-Path -LiteralPath $bin)) {
    Die "no itsanas.exe at $bin" @('Run without -NoInstall, or install it first.')
}
Write-Ok "$(& $bin --version)"

# ------------------------------------------------- a node that already runs

Write-Step 'A node that is already running'

# redb allows exactly one writer, so with the daemon up every step below --
# init, pledge, folder, coordinator, register, status -- refuses with "already
# open in another process". That makes this script fail on precisely the
# machines it has already succeeded on, because the second run of an installer
# is the run where the daemon exists.
$wasRunning = $false
$task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
if ($null -ne $task -and $task.State -eq 'Running') {
    $wasRunning = $true
    # The stop file first: the task's five-minute repetition would otherwise
    # start the daemon again while this script works on the store.
    New-Item -ItemType Directory -Force -Path $secretDir | Out-Null
    Set-Content -LiteralPath (Join-Path $secretDir "stopped$suffix") -Value stopped
    Stop-ScheduledTask -TaskName $taskName
    Write-Ok "stopped the $taskName task so the store can be opened"
}
# Every itsanas process -- but only where this is the one node. The daemon's
# command line does not say which home it serves, so with several instances
# this used to stop the other accounts' daemons as well. There, only this
# instance's task is stopped, above; a hand-started daemon holding this store
# then shows as a refusal below rather than as somebody else's outage.
$otherNodes = @(Get-ScheduledTask -TaskName 'ITSaNAS*' -ErrorAction SilentlyContinue |
    Where-Object { $_.TaskName -ne $taskName })
$running = Get-Process -Name 'itsanas' -ErrorAction SilentlyContinue
if ($running -and ($Instance -or $otherNodes.Count -gt 0)) {
    Write-Info "other ITSaNAS nodes may run on this machine; only the $taskName task was stopped"
    $running = $null
}
if ($running) {
    $wasRunning = $true
    $running | Stop-Process -Force
    Write-Ok "stopped $($running.Count) running itsanas process(es)"
}
if (-not $wasRunning) { Write-Ok 'nothing is holding the node''s state' }

$env:ITSANAS_PASSPHRASE = $passphrase

# ------------------------------------------------------------- the account

Write-Step 'The account'

# The keystore, not `itsanas status`. See the header: status cannot tell "no
# node" from "node busy", which are the two cases this has to separate.
$nodeHome = if ($env:ITSANAS_HOME) { $env:ITSANAS_HOME } else { Join-Path $env:USERPROFILE '.itsanas' }
if (Test-Path -LiteralPath (Join-Path $nodeHome 'keystore.bin')) {
    Write-Ok 'a node already exists here; leaving it alone'
} elseif ($PhraseFile) {
    & $bin login --username $Username --phrase-file $PhraseFile
    if ($LASTEXITCODE -ne 0) {
        Die 'could not restore the account' @(
            'The phrase and the username have to match the ones used when the',
            'account was created.'
        )
    }
    Write-Ok "restored $Username on this machine"
} else {
    & $bin init --username $Username
    if ($LASTEXITCODE -ne 0) { Die 'could not create the account' @('The output is above.') }
    Write-Warn 'WRITE THOSE TWENTY-FOUR WORDS DOWN, ON PAPER, NOW'
    Write-Info 'They are the only way to recover this account on a new machine.'
    Write-Info 'They are not stored anywhere else and cannot be reissued.'
}

# ------------------------------------------------------------ configuration

Write-Step 'Configuring this machine'

# Both numbers go through `space --apply`, which is the one place the arithmetic
# lives: it knows the free space on the disk this node actually sits on, and it
# knows the 30/70 split that says what a pledge earns. Setting them
# separately here would be a third copy of a rule that already has two homes,
# and the failure mode of a third copy is a machine that accepts numbers the
# coordinator refuses a fortnight later.
if ($Pledge -or $Keep) {
    $ask = @('space')
    if ($Pledge) { $ask += @('--pledge', $Pledge) }
    if ($Keep) { $ask += @('--keep', $Keep) }
    & $bin @ask --apply
    if ($LASTEXITCODE -ne 0) {
        Die 'these numbers do not fit this machine' `
            'The reason is above. Lower -Keep, raise -Pledge, or free some disk.'
    }
} else {
    Write-Warn 'no -Pledge, so this node offers nothing and hosts nobody'
    Write-Info 'A node that pledges nothing is a client, not a member.'
}

if ($RemoteSettings) {
    & $bin tend allow $RemoteSettings.ToLowerInvariant()
    if ($LASTEXITCODE -ne 0) { Die "could not set the settings from your other machines to $RemoteSettings" }
}

# Before the coordinator step, not after: `register` publishes this address, so
# setting it afterwards leaves the directory handing other members a port this
# node does not answer on.
if ($Listen) {
    & $bin listen $Listen
    if ($LASTEXITCODE -ne 0) { Die "could not set the listen address to $Listen" }
}

# Same reason, one step further out. Nothing here can check that the address
# reaches this machine -- that is a router forward or an IPv6 firewall rule --
# so a wrong one makes this node unreachable without saying anything.
if ($Announce) {
    & $bin announce $Announce
    if ($LASTEXITCODE -ne 0) { Die "could not set the announced address to $Announce" }
}

if ($Folder) {
    # Say how much is there before ingesting it. Pointing this at a directory
    # that already holds a lot is a big action and the reader should see its
    # size first -- on the machine this was written against, an earlier run was
    # aimed at a folder holding an old 13 GB checkout and started storing all
    # of it.
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    $existing = Get-ChildItem -LiteralPath $Folder -Recurse -File -ErrorAction SilentlyContinue |
        Measure-Object -Property Length -Sum
    if ($existing.Count -gt 0) {
        Write-Warn ("$Folder already holds {0} files, {1:N1} GB" -f $existing.Count, ($existing.Sum / 1GB))
        Write-Info 'All of it will be stored and offered to your peers.'
    }
    & $bin folder $Folder
    if ($LASTEXITCODE -ne 0) { Die 'could not set the synced folder' }
}

foreach ($address in $Peer) {
    & $bin peer add $address
    if ($LASTEXITCODE -ne 0) { Write-Warn "could not add the peer $address" }
}

if ($Coordinator) {
    if ($CoordinatorDevice) {
        & $bin coordinator $Coordinator --device $CoordinatorDevice
    } else {
        Write-Warn 'a coordinator without -CoordinatorDevice is not pinned'
        Write-Info 'An address that resolves elsewhere would be trusted rather than refused.'
        & $bin coordinator $Coordinator
    }
    if ($LASTEXITCODE -ne 0) { Die 'could not set the coordinator' }

    if ($Invite) { & $bin register --invite $Invite } else { & $bin register }
    if ($LASTEXITCODE -ne 0) {
        Die 'the coordinator refused this account' @(
            'If it admits members by invitation, ask one of them for a code:',
            '  itsanas invite            on a machine that is already a member',
            'then re-run this with -Invite <code>.'
        )
    }
}

# ------------------------------------------------------------- the daemon

$taskOk = $false
$taskForeign = $false
$daemonIsTask = $false
if (-not $NoTask) {
    Write-Step 'The background task'

    New-Item -ItemType Directory -Force -Path $secretDir | Out-Null

    # Written beside the old one, locked down, filled in, and only then moved
    # into place.
    #
    # The obvious order -- truncate, set the permissions, write the secret -- is
    # what was here, and it destroyed the passphrase on this machine. The middle
    # step failed on a file an elevated run had created, the script stopped, and
    # what was left was an empty file where the credential used to be. A
    # provisioning script that can lose the secret it manages is worse than one
    # that refuses to run.
    #
    # Writing a new file first means the worst case is a stray `.new` beside an
    # untouched original.
    $pending = "$secretFile.new"
    $lockedDown = $false
    $aclError = ''
    $moveError = ''
    Set-Content -LiteralPath $pending -Value '' -NoNewline

    # Neither `icacls` nor `Set-Acl`, and both exclusions were earned.
    #
    # `icacls` is a native command, and this script runs with
    # $ErrorActionPreference = 'Stop', under which anything a native command
    # writes to standard error is a *terminating* error. It writes there when it
    # cannot re-permission a file, so the version that shelled out died
    # mid-step -- which is how the passphrase came to be destroyed. `*> $null`
    # does not help: PowerShell has classified the output as an error before the
    # redirection applies. Same trap as `schtasks` in `windows.ps1`.
    #
    # `Set-Acl` then failed too, and for a reason worth recording because it
    # was not the one guessed: under `powershell.exe -NoProfile` from a
    # non-interactive parent it reports that Microsoft.PowerShell.Security
    # "could not be loaded". The same context resolves Set-Content and
    # Move-Item without complaint, and the same context could not find
    # `Get-FileHash` earlier today. Module autoloading is not something the one
    # step that protects a credential should depend on.
    #
    # `FileInfo.SetAccessControl` is a method on a .NET type. It was measured in
    # exactly this context: it works, `Set-Acl` beside it does not, and the
    # resulting list is this account and nobody else.
    try {
        $acl = New-Object System.Security.AccessControl.FileSecurity
        # Protected, and do not copy the inherited rules across: the point is
        # that nobody but this account is on the list.
        $acl.SetAccessRuleProtection($true, $false)
        $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule(
            $env:USERNAME, 'FullControl', 'Allow')))
        # Windows PowerShell 5.1 (.NET Framework) has the method on FileInfo;
        # PowerShell 7 (.NET) moved it to FileSystemAclExtensions, and calling
        # the old one there failed every passphrase file (Nicolas, 2026-10-14).
        $info = [System.IO.FileInfo]$pending
        if ($info.PSObject.Methods.Name -contains 'SetAccessControl') {
            $info.SetAccessControl($acl)
        } else {
            [System.IO.FileSystemAclExtensions]::SetAccessControl($info, $acl)
        }
        $lockedDown = $true
    } catch {
        # Keep the reason. An empty catch here is what made this take an hour
        # to work out: the script could say the permissions were not set and
        # not say why, which is a worse position than not checking at all.
        $aclError = $_.Exception.Message
    }

    # Read back before it takes the place of the one that works.
    $held = $false
    try {
        Write-PassphraseText $pending $passphrase
        $held = (Get-Content -LiteralPath $pending -Raw -ErrorAction Stop) -ceq $passphrase
    } catch { }

    $inPlace = $false
    if ($lockedDown -and $held) {
        try {
            Move-Item -LiteralPath $pending -Destination $secretFile -Force -ErrorAction Stop
            $inPlace = $true
        } catch {
            $moveError = $_.Exception.Message
        }
    }

    # Read back what is actually there. This step used to print "readable only
    # by you" without checking anything, on a run where the permissions had in
    # fact been refused. The one file in this project whose protection must
    # never be asserted without looking is this one.
    $stored = ''
    try { $stored = (Get-Content -LiteralPath $secretFile -Raw -ErrorAction Stop) } catch { }

    if ($inPlace -and $stored -ceq $passphrase) {
        Write-Ok "$secretFile (readable only by $env:USERNAME)"
        Write-Info 'Anything running as you can read that file. That is the trade a'
        Write-Info 'background service makes; it is not a default this script hid.'
    } else {
        Remove-Item -LiteralPath $pending -Force -ErrorAction SilentlyContinue
        Write-Warn "could not replace $secretFile"
        if (-not $lockedDown) {
            Write-Info "Its permissions could not be set: $aclError"
        } elseif (-not $held) {
            Write-Info 'What was written beside it does not read back as the passphrase given.'
        } elseif ($moveError) {
            Write-Info "It could not be moved into place: $moveError"
            Write-Info 'That usually means the existing file was created by an elevated'
            Write-Info 'run and this session cannot replace it.'
        }
        if ($inPlace) {
            Write-Info 'It was replaced, and does not read back as the passphrase given.'
        } else {
            Write-Info 'The file you already had has been left alone, so the daemon keeps'
            Write-Info 'whatever passphrase it was working with.'
        }
        Write-Info ''
        Write-Info 'To repair it, as administrator:'
        Write-Info "  Remove-Item `"$secretFile`""
        Write-Info 'then run this again.'
    }

    $wrapper = Join-Path $secretDir "run-daemon$suffix.ps1"
    @(
        '# Started by the ITSaNAS scheduled task at logon. A daemon cannot be',
        '# prompted, so the passphrase comes from a file only this account can read.',
        ('$instanceSuffix = ''{0}''' -f $suffix),
        'if ($instanceSuffix) { $env:ITSANAS_HOME = "$env:USERPROFILE\.itsanas$instanceSuffix" }',
        '$env:ITSANAS_PASSPHRASE = Get-Content "$env:LOCALAPPDATA\itsanas\passphrase$instanceSuffix.txt" -Raw',
        '',
        '# Everything the daemon says, into a file somebody can read.',
        '#',
        '# The first version of this wrapper redirected nothing, so a task started',
        '# at logon wrote its output into a window that does not exist -- while the',
        '# summary at the end of provisioning told the reader to follow a log file',
        '# that would never gain another line. Measured, not guessed: the task was',
        '# running and its log had last been touched ninety seconds before the',
        '# daemon started. It is the same fault the Linux script had, describing an',
        '# observation that was not actually available.',
        '#',
        '# In LOCALAPPDATA rather than TEMP, because TEMP is a directory Windows',
        '# and every cleaner on the machine feel free to empty.',
        '$log = "$env:LOCALAPPDATA\itsanas\daemon$instanceSuffix.log"',
        '',
        '# Through Out-File rather than `*>> $log`, which writes UTF-16 on',
        '# Windows PowerShell. The log was legible in Notepad and came back as',
        '# spaced-out gibberish from grep, tail and every other tool anybody',
        '# would actually use to read a daemon log -- including the one this',
        '# script names in its own summary. A log nobody can read is a log',
        '# nobody reads.',
        '#',
        '# The daemon writes UTF-8. PowerShell decodes a native program''s output',
        '# with the console''s code page, the OEM one unless told otherwise, and',
        '# the log read as mojibake (hand test, 2026-10-22).',
        'try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }',
        '$OutputEncoding = [System.Text.Encoding]::UTF8',
        '',
        '# Restarts live here, not in the task: the task starts this script under',
        '# conhost --headless, which hides the window and also reports exit code 0',
        '# whatever happened, so the scheduler''s restart-on-failure never fires.',
        '# Exit 0 is a stop and ends the loop; 75 is a restart asked for (itsanas',
        '# update), done at once; anything else is a failure, started again after',
        '# a pause that grows to five minutes while the daemon keeps failing within',
        '# ten minutes of starting. At most 3 immediate restarts in 60 s: past',
        '# that, 75 is a failure too, so a daemon that asks at every start does not',
        '# restart every second for ever.',
        '# The wrapper''s own lines carry the time, so a log says when it was restarted.',
        '# A stop on purpose (exit 0 below, or itsanas ending the task to work on',
        '# its home or its program) leaves this file. The task''s five-minute',
        '# repetition then starts nothing until the next boot or the next start',
        '# asked for, which removes it.',
        '$stopFlag = "$env:LOCALAPPDATA\itsanas\stopped$instanceSuffix"',
        'if (Test-Path -LiteralPath $stopFlag) {',
        '    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime',
        '    if ((Get-Item -LiteralPath $stopFlag).LastWriteTime -gt $boot) { exit 0 }',
        '    Remove-Item -LiteralPath $stopFlag -Force',
        '}',
        '$pause = 10',
        '$asked = @()',
        '"$(Get-Date -Format s) wrapper started" | Out-File -LiteralPath $log -Encoding utf8 -Append',
        'while ($true) {',
        '    if (Test-Path -LiteralPath $stopFlag) { break }',
        '    # One rotation, before every start and not only the wrapper''s first, so',
        '    # a node left running for a year does not fill a disk with its own',
        '    # chatter (a wrapper that lived through weeks of restarts let its log',
        '    # reach 20 MB), and so the previous run is still readable after a restart.',
        '    if ((Test-Path $log) -and ((Get-Item $log).Length -gt 5MB)) {',
        '        Move-Item -LiteralPath $log -Destination "$log.1" -Force',
        '    }',
        '    $started = Get-Date',
        '    # 2>&1 with each line turned back into its text: redirected, a native',
        '    # program''s stderr line is an ErrorRecord, which Out-File writes as a',
        '    # NativeCommandError block.',
        '    & "$env:LOCALAPPDATA\Programs\itsanas\bin\itsanas.exe" daemon 2>&1 |',
        '        ForEach-Object { "$_" } |',
        '        Out-File -LiteralPath $log -Encoding utf8 -Append',
        '    $code = $LASTEXITCODE',
        '    if ($code -eq 0) { Set-Content -LiteralPath $stopFlag -Value stopped; break }',
        '    if ($code -eq 75) {',
        '        $now = Get-Date',
        '        $asked = @($asked | Where-Object { ($now - $_).TotalSeconds -lt 60 })',
        '        if ($asked.Count -lt 3) {',
        '            $asked += $now',
        '            "$(Get-Date -Format s) daemon asked to restart (exit 75); restarting now" |',
        '                Out-File -LiteralPath $log -Encoding utf8 -Append',
        '            $pause = 10',
        '            Start-Sleep -Seconds 1',
        '            continue',
        '        }',
        '        "$(Get-Date -Format s) daemon asked to restart (exit 75) more than 3 times in 60 s; pausing as after a failure" |',
        '            Out-File -LiteralPath $log -Encoding utf8 -Append',
        '    }',
        '    if (((Get-Date) - $started).TotalMinutes -ge 10) { $pause = 10 }',
        '    "$(Get-Date -Format s) daemon exited with $code; restarting in $pause s" |',
        '        Out-File -LiteralPath $log -Encoding utf8 -Append',
        '    Start-Sleep -Seconds $pause',
        '    $pause = [Math]::Min($pause * 2, 300)',
        '}'
    ) | Set-Content -LiteralPath $wrapper -Encoding utf8

    # Through `conhost.exe --headless`, which gives the daemon a console that is
    # never shown. `powershell.exe -WindowStyle Hidden` alone opened an untitled
    # black window at every logon on Windows 11 -- the flag is applied after the
    # console exists, and not at all when Windows Terminal is the default host.
    # Somebody closed that window as a stray and, with it, stopped the daemon
    # (exit 0xC000013A): the service looked like junk because it was visible.
    $action = New-ScheduledTaskAction -Execute 'conhost.exe' `
        -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$wrapper`""
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
    # Every five minutes after logon as well: the wrapper and its daemon were
    # once killed together with nothing written, and nothing started them
    # again until the next logon. A live wrapper is kept (IgnoreNew), so the
    # repetition only brings back a dead one.
    $trigger.Repetition = (New-ScheduledTaskTrigger -Once -At (Get-Date) `
        -RepetitionInterval (New-TimeSpan -Minutes 5)).Repetition
    # No time limit: the default of 72 hours stops the task, and the daemon
    # with it.
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries `
        -DontStopIfGoingOnBatteries -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
    $before = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue

    try {
        Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger `
            -Settings $settings -Force `
            -Description 'ITSaNAS peer-to-peer storage daemon' | Out-Null
        Remove-Item -LiteralPath (Join-Path $secretDir "stopped$suffix") -Force -ErrorAction SilentlyContinue
        Start-ScheduledTask -TaskName $taskName
        Start-Sleep -Seconds 3
        # The task's own state as well as a process: with several nodes here, some
        # itsanas process is running whether or not this one started.
        $taskOk = ((Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue).State -eq 'Running') -and
            ($null -ne (Get-Process -Name 'itsanas' -ErrorAction SilentlyContinue))
        if ($taskOk) {
            $daemonIsTask = $true
            Write-Ok "the $taskName task is registered and the daemon is running"
        } else {
            Write-Warn 'the task was registered but the daemon is not running'
            Write-Info "  Get-ScheduledTaskInfo -TaskName $taskName"
        }
    } catch {
        # A task created from an elevated PowerShell gets a security descriptor
        # that an ordinary session cannot modify or delete. Every later run of
        # this script then fails here with the two words "Access denied", which
        # say nothing about what happened or what to do -- and the machine is
        # left running the *previous* wrapper, so any improvement made here
        # silently does not apply. Seen on the machine this was written on.
        if ($null -ne $before) {
            $taskForeign = $true
            Write-Warn "the $taskName task exists and this account cannot replace it"
            Write-Info 'That happens when it was created from an elevated PowerShell:'
            Write-Info 'the task then has a security descriptor an ordinary session'
            Write-Info 'cannot modify. It keeps running whatever it was given before,'
            Write-Info 'which is not what this run just wrote.'
            Write-Info ''
            Write-Info 'In an administrator PowerShell:'
            Write-Info "  Unregister-ScheduledTask -TaskName $taskName -Confirm:`$false"
            Write-Info 'and run this again -- or run this script elevated.'
        } else {
            Write-Warn "could not register the task: $($_.Exception.Message)"
            Write-Info 'Run the daemon by hand with:  itsanas daemon'
        }
    }
}

# ------------------------------------------------------------------ the tray

# The icon, started at every logon of this user, for this node only.
#
# A shortcut in the user's Startup folder, not a second scheduled task: every
# task whose name starts with ITSaNAS is read as a node -- above (`ITSaNAS*`,
# "other nodes on this machine") and by clean.ps1 (`ITSaNAS-*`, the instance
# tasks) -- so a task for the icon would be taken for an instance, and
# `ITSaNAS-tray` *is* the task of an instance named tray. A shortcut needs no
# administrator, cannot collide with an instance name (a space and brackets
# are not allowed in one), and shows in Task Manager's Startup apps, where the
# person can switch it off without reading this.
#
# Through `conhost.exe --headless` for the reason the daemon's task is: with
# Windows Terminal as the default host, `-WindowStyle Hidden` alone leaves a
# black window that somebody closes. conhost.exe is a GUI-subsystem program,
# so Explorer starting it at logon opens no console of its own.
#
# The script is copied next to itsanas.exe: this script may run from a
# checkout that is later moved or deleted, and a shortcut into it would then
# point at nothing. clean.ps1 removes the copy with the programs.
$trayShortcutName = if ($Instance) { "ITSaNAS tray ($Instance).lnk" } else { 'ITSaNAS tray.lnk' }
if (-not $NoTray) {
    Write-Step 'The tray icon'
    $trayInstalled = Join-Path $binDir 'itsanas-tray.ps1'
    $traySource = @((Join-Path $here '..\scripts\itsanas-tray.ps1'), (Join-Path $here 'itsanas-tray.ps1')) |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if ($traySource) {
        try { Copy-Item -LiteralPath $traySource -Destination $trayInstalled -Force }
        catch { Write-Warn "could not copy $traySource beside itsanas.exe: $($_.Exception.Message)" }
    }
    # The tray draws its state dot over this icon; without it, a plain dot.
    $icoSource = @((Join-Path $here '..\docs\assets\itsanas.ico'), (Join-Path $here 'itsanas.ico')) |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if ($icoSource) {
        try { Copy-Item -LiteralPath $icoSource -Destination (Join-Path $binDir 'itsanas.ico') -Force }
        catch { Write-Warn "could not copy the tray's icon beside itsanas.exe: $($_.Exception.Message)" }
    }
    # ITSANAS_STARTUP_DIR only so scripts/check-installers.sh can run clean.ps1
    # against a throwaway folder; nothing documented sets it.
    $startup = if ($env:ITSANAS_STARTUP_DIR) { $env:ITSANAS_STARTUP_DIR } else { [Environment]::GetFolderPath('Startup') }
    $trayArguments = "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$trayInstalled`"$(if ($Instance) { " -Instance $Instance" })"
    if (-not (Test-Path -LiteralPath $trayInstalled)) {
        Write-Warn 'no itsanas-tray.ps1 beside this script or in the checkout; no icon'
        Write-Info 'Run this from a checkout to have one, or pass -NoTray.'
    } elseif (-not $startup) {
        Write-Warn 'this account has no Startup folder; no icon at logon'
    } else {
        try {
            $trayShortcut = Join-Path $startup $trayShortcutName
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut($trayShortcut)
            $link.TargetPath = Join-Path $env:windir 'System32\conhost.exe'
            $link.Arguments = $trayArguments
            $link.WorkingDirectory = $binDir
            $link.Description = "ITSaNAS tray icon$(if ($Instance) { " for $Instance" })"
            $link.Save()
            Write-Ok "the icon starts at each logon: $trayShortcut"
            Write-Info "To show it now:  Start-Process `"$trayShortcut`""
        } catch {
            Write-Warn "could not create the Startup shortcut: $($_.Exception.Message)"
        }
    }
}

# ------------------------------------------------------------------- check

Write-Step 'Does it work here?'

# A throwaway home, so this proves the binary works without touching the
# account that was just made.
$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("itsanas-smoke-" + [guid]::NewGuid())
try {
    $env:ITSANAS_HOME = Join-Path $scratch 'home'
    $env:ITSANAS_PASSPHRASE = 'a passphrase for a throwaway smoke test account'
    New-Item -ItemType Directory -Force -Path $scratch | Out-Null

    & $bin init --username smoketest 2>&1 | Out-Null
    $payload = Join-Path $scratch 'payload.bin'
    $bytes = New-Object byte[] (350 * 1024)
    (New-Object Random 42).NextBytes($bytes)
    [System.IO.File]::WriteAllBytes($payload, $bytes)

    & $bin put 'docs/smoke.bin' $payload 2>&1 | Out-Null
    $back = Join-Path $scratch 'back.bin'
    & $bin get 'docs/smoke.bin' $back 2>&1 | Out-Null

    $before = Get-Sha256 $payload
    $after = Get-Sha256 $back
    if ($before -eq $after) {
        Write-Ok 'stored a 350 KB file across chunks and read it back byte for byte'
    } else {
        Die 'a file did not come back the way it went in' @(
            'This is the interesting kind of failure and is worth reporting.'
        )
    }
} finally {
    Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    if ($Instance) { $env:ITSANAS_HOME = $instanceHome } else { Remove-Item Env:\ITSANAS_HOME -ErrorAction SilentlyContinue }
    $env:ITSANAS_PASSPHRASE = $passphrase
}

# -------------------------------------------------------------------- done

Write-Step 'Done'

# If this script stopped a daemon and did not start one, it owes the machine
# the state it found it in. -NoTask is the path that gets here.
if ($wasRunning -and -not $taskOk) {
    $env:ITSANAS_PASSPHRASE = $passphrase
    Start-Process -FilePath $bin -ArgumentList 'daemon' -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $secretDir 'daemon.log') `
        -RedirectStandardError (Join-Path $secretDir 'daemon.err')
    Start-Sleep -Seconds 3
    if (Get-Process -Name 'itsanas' -ErrorAction SilentlyContinue) {
        $taskOk = $true
        Write-Ok 'the daemon was running when this started and is running again'
    } else {
        Write-Warn 'the daemon was running when this started and is now stopped'
        Write-Info '  itsanas daemon'
    }
}

# What this prints is what the machine is, not what the script meant to do.
if ($taskOk) {
    Write-Host ""
    Write-Host "       Watch it:  Get-Content `$env:LOCALAPPDATA\itsanas\daemon.log -Wait -Tail 20"
    # Which command stops it depends on which thing started it. Printing the
    # task command for a daemon this script started by hand is the same kind of
    # lie as printing a log path nothing writes to.
    if ($daemonIsTask) {
        # The stop file too, or the task's five-minute repetition starts it again.
        Write-Host "       Stop it:   Set-Content `$env:LOCALAPPDATA\itsanas\stopped$suffix stopped; Stop-ScheduledTask -TaskName $taskName"
    } else {
        Write-Host "       Stop it:   Stop-Process -Name itsanas"
        Write-Host "                  (it is a plain process: this run put back the"
        Write-Host "                   daemon it stopped, and no task was registered)"
    }
    Write-Host "       Ask it:    itsanas status   (stop it first: one writer)"
} elseif ($taskForeign) {
    Write-Host ""
    Write-Host "       The $taskName task is still the one that was already here, running"
    Write-Host "       the wrapper it was given before this run. Replace it as"
    Write-Host "       administrator and run this again to pick up what changed:"
    Write-Host ""
    Write-Host "           Unregister-ScheduledTask -TaskName $taskName -Confirm:`$false"
} else {
    Write-Host ""
    Write-Host "       There is no background task running on this machine. Start the"
    Write-Host "       daemon by hand when you want the node up:"
    Write-Host ""
    Write-Host "           itsanas daemon"
}
Write-Host ""
Write-Host "       To rebuild this machine, keep the command you just ran. That is"
Write-Host "       the whole point of this script: it is the artefact, not the machine."
Write-Host ""
