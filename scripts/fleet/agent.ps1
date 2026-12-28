<#
.SYNOPSIS
    The one thing the fleet CI key may run on a Windows machine of the fleet:
    scripts/fleet/agent.sh, for the laptop.

.DESCRIPTION
    administrators_authorized_keys (or the user's authorized_keys):
      restrict,command="powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"C:\Users\<you>\.itsanas-fleet\agent.ps1\"" ssh-ed25519 AAAA... itsanas-fleet-ci

    Win32-OpenSSH runs this script whatever the caller asked, with the request
    in SSH_ORIGINAL_COMMAND, as sshd does on Linux. What it does is the kit's
    Windows half, scripts/acceptance.ps1, and nothing of its own: the same
    allowlist as agent.sh, the same names, the same refusals (exit 64).

    What a leaked key can do here: write files of about a mebibyte into the
    test account's folder (MaxFiles at most), delete files the kit wrote, read
    whether one is there and its digest, and read the test node's status
    snapshot. No C scan: the laptop's vault is not read from here (yet).

    Configuration: agent.json beside this script, written by setup.ps1
    (docs/FLEET-CI.md, "The laptop, once"):
      { "Folder": "C:\\Users\\you\\ITSaNAS-test", "Kit": "...\\acceptance.ps1",
        "Receipts": "...", "Homes": { "test": "C:\\Users\\you\\.itsanas-test" },
        "MaxFiles": 50 }
#>
$ErrorActionPreference = 'Stop'

$here = Split-Path -Parent $PSCommandPath
$confPath = if ($env:ITSANAS_FLEET_CONF) { $env:ITSANAS_FLEET_CONF } else { Join-Path $here 'agent.json' }

function Refuse([string] $Why) {
    Write-Output "REFUSED $Why"
    exit 64
}

if (-not (Test-Path -LiteralPath $confPath)) { Refuse "no configuration at $confPath" }
$conf = Get-Content -LiteralPath $confPath -Raw | ConvertFrom-Json
$folder = [string] $conf.Folder
$kit = if ($conf.Kit) { [string] $conf.Kit } else { Join-Path $here 'acceptance.ps1' }
$maxFiles = if ($conf.MaxFiles) { [int] $conf.MaxFiles } else { 50 }
if (-not $folder -or -not (Test-Path -LiteralPath $folder -PathType Container)) { Refuse "the test folder '$folder' does not exist" }
if (-not (Test-Path -LiteralPath $kit)) { Refuse "no acceptance kit at $kit" }
if ($conf.Receipts) { $env:ITSANAS_RECEIPTS = [string] $conf.Receipts }

# One request at a time, as agent.sh's flock: two runs at once (a click while
# the night's run is on) would each count the other's files. The handle is
# held until this script exits; .NET takes the same flock on Linux.
$lockDir = if ($conf.Receipts) { [string] $conf.Receipts } else { $here }
New-Item -ItemType Directory -Force -Path $lockDir | Out-Null
try {
    $lock = [System.IO.File]::Open((Join-Path $lockDir 'agent.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch {
    Refuse 'another request is running on this machine'
}

# The same wall as agent.sh: plain words or refused whole.
$request = [string] $env:SSH_ORIGINAL_COMMAND
if ($request.Length -gt 256) { Refuse 'request longer than 256 characters' }
if ($request -cmatch '[^A-Za-z0-9._: -]') { Refuse 'a character outside [A-Za-z0-9._: -]' }
$words = @($request -split ' ' | Where-Object { $_ -ne '' })
if ($words.Count -eq 0) { Refuse 'an empty request (try hello)' }
foreach ($word in $words) {
    if ($word.StartsWith('-')) { Refuse "a token starting with '-'" }
    if ($word.Contains('..')) { Refuse "a token containing '..'" }
    if ($word.Length -gt 64) { Refuse 'a token longer than 64 characters' }
}

function Is-Sha([string] $Text) { $Text -cmatch '^[0-9a-f]{64}$' }
function Is-Code([string] $Text) { $Text -cmatch '^[0-9a-f]{4}-?[0-9a-f]{4}$' }
function Is-KitName([string] $Text) {
    ($Text -cmatch '^acceptance-[A-Z]-[0-9]{8}T[0-9]{6}Z-[0-9]+\.bin$') -or ($Text -cmatch '^ITSANAS-CANARY-[0-9a-f]{24}\.txt$')
}
function Room-For-One-More {
    $made = @(Get-ChildItem -LiteralPath $folder -File | Where-Object { Is-KitName $_.Name }).Count
    if ($made -ge $maxFiles) { Refuse "already $maxFiles files from the kit in the test folder; F delete some" }
}
function Kit {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $kit @args
    exit $LASTEXITCODE
}
# Where pwsh runs this (CI, a test), powershell.exe may not exist.
if (-not (Get-Command powershell.exe -ErrorAction SilentlyContinue)) {
    function Kit { & pwsh -NoProfile -File $kit @args; exit $LASTEXITCODE }
}

$w = $words
$n = $w.Count
switch ("$($w[0]) $(if ($n -gt 1) { $w[1] })") {
    'hello ' {
        if ($n -ne 1) { Refuse 'usage: hello' }
        $sha = (Get-FileHash -LiteralPath $kit -Algorithm SHA256).Hash.ToLowerInvariant().Substring(0, 16)
        $accounts = @($conf.Homes.PSObject.Properties.Name) -join ' '
        Write-Output "hello $([System.Net.Dns]::GetHostName()) agent 1 accounts $accounts kit $sha"
        exit 0
    }
    { $_ -in 'B write', 'E write' } {
        if ($n -ne 2) { Refuse "usage: $($w[0]) write" }
        Room-For-One-More
        Kit $w[0] write $folder
    }
    'placement measured' {
        # As agent.sh: `measured` on the test node for a week before it is ever
        # the default (HANDOVER section 8 7(a)), then a restart asked through its home.
        if ($n -ne 2) { Refuse 'usage: placement measured' }
        $test = $conf.Homes.PSObject.Properties | Where-Object { $_.Name -ceq 'test' } | Select-Object -First 1
        if (-not $test) { Refuse 'no test account on this machine' }
        $config = Join-Path ([string] $test.Value) 'config'
        if (-not (Test-Path -LiteralPath $config -PathType Leaf)) { Refuse "the test node has no configuration at $config" }
        $lines = @(Get-Content -LiteralPath $config -Encoding UTF8)
        if ($lines -ccontains 'placement = measured') {
            Write-Output 'PLACEMENT measured, already'
            exit 0
        }
        $kept = @($lines | Where-Object { $_ -notmatch '^placement *=' }) + 'placement = measured'
        Set-Content -LiteralPath $config -Value $kept -Encoding ascii
        $pending = Join-Path ([string] $test.Value) 'lifecycle.new'
        Set-Content -LiteralPath $pending -Value 'restart' -Encoding ascii
        Move-Item -LiteralPath $pending -Destination (Join-Path ([string] $test.Value) 'lifecycle') -Force
        Write-Output 'PLACEMENT measured, set: the test node restarts on it'
        exit 0
    }
    'convert packs' {
        # M10: a store made before pack files, converted on a real node, which
        # had never been done. `itsanas convert-packs` hands it to the running
        # daemon (it stops its run, converts with the store closed, starts
        # again); a store already in packs is left alone, so a nightly run
        # converts once.
        if ($n -ne 2) { Refuse 'usage: convert packs' }
        $test = $conf.Homes.PSObject.Properties | Where-Object { $_.Name -ceq 'test' } | Select-Object -First 1
        if (-not $test) { Refuse 'no test account on this machine' }
        $testHome = [string] $test.Value
        $store = Join-Path $testHome 'store'
        $packed = Test-Path -LiteralPath (Join-Path (Join-Path $store 'packs') 'index.redb')
        $blobs = @(Get-ChildItem -LiteralPath (Join-Path $store 'blobs') -Recurse -File -Filter '*.blob' -ErrorAction SilentlyContinue).Count
        if ($packed -and $blobs -eq 0) {
            Write-Output 'PACKS already: the test node keeps its chunks in pack files'
            exit 0
        }
        $itsanas = Get-Command itsanas -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $itsanas) { Refuse 'no itsanas program on this machine' }
        $said = @(& $itsanas.Source --home $testHome convert-packs 2>&1 | ForEach-Object { "$_" })
        if ($LASTEXITCODE -ne 0) {
            Write-Output "FAILED $($said | Select-Object -Last 1)"
            exit 1
        }
        Write-Output "PACKS converted: $($said | Select-Object -Last 1)"
        exit 0
    }
    { $_ -in 'T ready', 'T trash', 'T held', 'T purge', 'T gone' } {
        # As agent.sh: a file of `test` deleted here waits in the account's
        # trash, then a delete for good reaches every machine (HANDOVER
        # section 8 10h).
        $step = $w[1]
        if ($step -eq 'ready') { if ($n -ne 2) { Refuse 'usage: T ready' } }
        elseif ($n -ne 3 -or -not (Is-KitName $w[2])) { Refuse "usage: T $step <kit file>" }
        $test = $conf.Homes.PSObject.Properties | Where-Object { $_.Name -ceq 'test' } | Select-Object -First 1
        if (-not $test) { Refuse 'no test account on this machine' }
        $testHome = [string] $test.Value
        $store = Join-Path $testHome 'store'
        if (-not (Test-Path -LiteralPath $store -PathType Container)) { Refuse "the test node has no store at $store" }
        $itsanas = Get-Command itsanas -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $itsanas) { Refuse 'no itsanas program on this machine: T is not offered by this agent' }
        $days = Join-Path $store 'trash-days'
        switch ($step) {
            'ready' { Write-Output "TREADY the test node's trash can be driven here"; exit 0 }
            'trash' {
                # On for this delete, so it waits in the trash rather than being
                # written at once as F's are.
                Set-Content -LiteralPath $days -Value '30' -Encoding ascii
                Kit F delete $folder $w[2]
            }
            'purge' {
                $said = @(& $itsanas.Source --home $testHome trash delete -- $w[2] 2>&1 | ForEach-Object { "$_" })
                $status = $LASTEXITCODE
                # Off again whatever happened: the next night's F must not wait 30 days.
                Set-Content -LiteralPath $days -Value '0' -Encoding ascii
                if ($status -ne 0) { Write-Output "FAILED $($said | Select-Object -Last 1)"; exit 1 }
                Write-Output "PURGED $($said | Select-Object -Last 1)"
                exit 0
            }
            default {
                $said = @(& $itsanas.Source --home $testHome trash list 2>&1 | ForEach-Object { "$_" })
                if ($LASTEXITCODE -ne 0) { Write-Output "FAIL  T $step  itsanas trash list: $($said | Select-Object -Last 1)"; exit 1 }
                # A word of a line equal to the name, so a longer name never matches.
                $listed = @($said | Where-Object { ($_ -split '\s+') -ccontains $w[2] }).Count -gt 0
                if ($step -eq 'held') {
                    if ($listed) { Write-Output "PASS  T held  $($w[2]) waits in the trash"; exit 0 }
                    Write-Output "FAIL  T held  $($w[2]) is not in the trash: the delete was not held"; exit 1
                }
                if (-not $listed) { Write-Output "PASS  T gone  $($w[2]) left the trash"; exit 0 }
                Write-Output "FAIL  T gone  $($w[2]) is still in the trash"; exit 1
            }
        }
    }
    'C plant' {
        if ($n -ne 2) { Refuse 'usage: C plant' }
        Room-For-One-More
        Kit C plant $folder
    }
    { $_ -in 'B check', 'E check' } {
        if ($n -eq 4 -and (Is-KitName $w[2]) -and (Is-Sha $w[3])) { Kit $w[0] check $folder $w[2] $w[3] }
        if ($n -eq 3 -and (Is-Code $w[2])) { Kit $w[0] check $folder $w[2] }
        Refuse "usage: $($w[0]) check <kit file> <sha256> | <code>"
    }
    { $_ -in 'F delete', 'F check' } {
        if ($n -ne 3 -or -not (Is-KitName $w[2])) { Refuse "usage: F $($w[1]) <kit file>" }
        # As agent.sh: F is about a delete reaching every machine, which the
        # trash would hold here, so the fleet's `test` home has it off.
        if ($w[1] -eq 'delete') {
            $test = $conf.Homes.PSObject.Properties | Where-Object { $_.Name -ceq 'test' } | Select-Object -First 1
            if ($test) {
                $store = Join-Path ([string] $test.Value) 'store'
                if (Test-Path -LiteralPath $store -PathType Container) {
                    Set-Content -LiteralPath (Join-Path $store 'trash-days') -Value '0' -Encoding ascii
                }
            }
        }
        Kit F $w[1] $folder $w[2]
    }
    'C scan' { Refuse 'C scan is not offered on Windows: the vault is not read from here' }
    default {
        if ($w[0] -eq 'status' -and $n -eq 2) {
            $entry = $conf.Homes.PSObject.Properties | Where-Object { $_.Name -ceq $w[1] } | Select-Object -First 1
            if (-not $entry) { Refuse "no account '$($w[1])' on this machine" }
            $snapshot = Join-Path ([string] $entry.Value) 'status.snapshot'
            if (-not (Test-Path -LiteralPath $snapshot)) {
                Write-Output "NOSNAPSHOT $($w[1]) has no status.snapshot: its daemon has not run here"
                exit 1
            }
            $lines = Get-Content -LiteralPath $snapshot -Encoding UTF8
            if ($lines[0] -match '^snapshot (\d+) every (\d+)') {
                Write-Output "snapshot $($Matches[1]) $($Matches[2]) now $([DateTimeOffset]::UtcNow.ToUnixTimeSeconds())"
            }
            $version = if ($lines[0] -match ' version ([0-9A-Za-z.+-]+)') { $Matches[1] } else { 'unknown' }
            Write-Output "version $version"
            # The copies the daemon counted, which its icon draws (MVP.md L).
            $copies = if ($lines[0] -match ' copies (\d+ of \d+( since \d+)?)') { $Matches[1] } else { 'none' }
            Write-Output "copies $copies"
            $lines | Where-Object { $_ -match '^  (username|device|files|live chunks)' }
            # The figures `measured` places by (HANDOVER section 8 7(a)), as agent.sh.
            $in = $false
            foreach ($line in $lines) {
                if ($line -ceq 'availability, as this machine measured it') { $in = $true; continue }
                if (-not $in) { continue }
                if ($line.StartsWith('  ')) { Write-Output "figure $($line.Substring(2))" } else { break }
            }
            exit 0
        }
        Refuse "unknown request '$request' (hello, B|E write|check, C plant, F delete|check, T ready|trash|held|purge|gone, status, placement measured, convert packs)"
    }
}
