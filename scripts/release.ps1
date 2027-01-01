<#
.SYNOPSIS
    From an open PR (or main as it is) to a signed, published release, in one
    command. Nicolas's PC, PowerShell.

.DESCRIPTION
    Run it and leave: the only questions come at the very end, from
    sign-release.ps1 (confirm, then the key's passphrase), and the PC beeps
    when they do.

      1. goes to the checkout this script lives in; refuses uncommitted
         changes rather than guess what to do with them;
      2. with -Pr: marks that PR ready, turns on GitHub's auto-merge and
         waits until GitHub has merged it (a red required check stops
         everything);
      3. brings local main up to origin/main;
      4. takes the tag from Cargo.toml's [workspace.package] version, so the
         Release workflow's version check cannot refuse it. Refuses a
         version already published: bump it in the PR first;
      5. cleans what a failed attempt left: a tag of that version on another
         commit (pushed before its PR merged) and its draft release;
      6. pushes the tag, waits for the Release workflow to finish;
      7. runs sign-release.ps1 on that tag.

.PARAMETER Pr
    The PR to merge first (usually the one bumping the version). Without it,
    main is released as it is.

.EXAMPLE
    itsanas-release -Pr 271
#>
param(
    [int] $Pr = 0,
    # Ask nothing at the end: the passphrase comes as -Passphrase (a
    # SecureString) or in $env:ITSANAS_RELEASE_PASSPHRASE, is checked against
    # the key before anything is tagged, and leaves the environment at once
    # (sign-release.ps1 -Unattended).
    [switch] $Unattended,
    [securestring] $Passphrase,
    # The commit of main somebody read: unattended, no other is released.
    [string] $Commit = '',
    # Build the Android application on this PC rather than take the workflow's.
    [switch] $Local,
    [string] $Repo = $(if ($env:ITSANAS_REPO) { $env:ITSANAS_REPO } else { 'SigSegGit/itsanas' })
)

# 'Continue', not 'Stop': Windows PowerShell 5 turns a native command's
# stderr into a terminating error under 'Stop', even redirected. Every
# native call's exit code is checked instead.
$ErrorActionPreference = 'Continue'

function Stop-Plain {
    param([string] $Message)
    Write-Host ''
    Write-Host "release: $Message" -ForegroundColor Red
    [console]::Beep(400, 600)
    exit 1
}

function Say {
    param([string] $Message)
    Write-Host ''
    Write-Host "== $Message" -ForegroundColor Cyan
}

# A native command's failure does not stop PowerShell 5 by itself.
function Invoke-Checked {
    param([string] $What, [scriptblock] $Command)
    & $Command
    if ($LASTEXITCODE -ne 0) { Stop-Plain $What }
}

# A job no runner took (GitHub's macOS capacity, 2026-12-07) ends the run
# cancelled, which is not the code's fault: those jobs run again, three times
# at most. A job that failed stops the release: a runner that ran it found a
# bug. Returns whether the run ended green.
function Wait-ReleaseRun {
    param([string] $Run, [string] $Repo)
    for ($attempt = 1; ; $attempt++) {
        gh run watch $Run -R $Repo --exit-status --interval 30 | Out-Host
        if ($LASTEXITCODE -eq 0) { return $true }
        $jobs = (gh run view $Run -R $Repo --json jobs | ConvertFrom-Json).jobs
        $failed = @($jobs | Where-Object { $_.conclusion -eq 'failure' })
        $lost = @($jobs | Where-Object { $_.conclusion -eq 'cancelled' })
        if ($failed.Count -gt 0 -or $lost.Count -eq 0 -or $attempt -gt 3) { return $false }
        Say "No runner took $(($lost | ForEach-Object { $_.name }) -join ', '): running them again ($attempt of 3)"
        gh run rerun $Run -R $Repo --failed | Out-Host
        if ($LASTEXITCODE -ne 0) { return $false }
        Start-Sleep -Seconds 10
    }
}

Set-Location (Split-Path -Parent $PSScriptRoot)
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    Stop-Plain 'gh is not installed: winget install GitHub.cli, then gh auth login'
}
if (git status --porcelain) {
    git status --short
    Stop-Plain "uncommitted changes in $(Get-Location): commit or stash them first"
}

if ($Unattended -and -not $Passphrase -and $env:ITSANAS_RELEASE_PASSPHRASE) {
    $Passphrase = ConvertTo-SecureString $env:ITSANAS_RELEASE_PASSPHRASE -AsPlainText -Force
}
# Out of the environment before anything starts: cargo, gh and every build
# script would inherit it.
Remove-Item Env:ITSANAS_RELEASE_PASSPHRASE -ErrorAction SilentlyContinue
if ($Unattended) {
    if (-not $Passphrase) { Stop-Plain 'unattended, but no passphrase was given: nothing was tagged' }
    # Checked first: a wrong passphrase found after the 20-minute build would
    # leave a tagged, unsigned draft and nobody awake to type it.
    Say 'Unattended: checking the passphrase opens the release key'
    & (Join-Path $PSScriptRoot 'sign-release.ps1') -CheckKeyOnly -Passphrase $Passphrase -Repo $Repo
    if ($LASTEXITCODE -ne 0) { Stop-Plain 'the passphrase does not open the release key: nothing was tagged' }
}

if ($Pr -gt 0) {
    # GitHub merges it once `No warnings anywhere in this run` passes (main
    # requires that check, auto-merge is allowed): enable that, then wait for
    # the merge rather than judge the checks here.
    Say "PR #${Pr}: auto-merge on, waiting for its CI and the merge"
    gh pr ready $Pr -R $Repo 2>$null | Out-Null
    Invoke-Checked "PR #${Pr}: auto-merge could not be enabled" { gh pr merge $Pr -R $Repo --auto --squash }
    while ($true) {
        $state = gh pr view $Pr -R $Repo --json state -q .state
        if ($state -eq 'MERGED') { break }
        if ($state -eq 'CLOSED') { Stop-Plain "PR #$Pr was closed without merging" }
        # A failed required check leaves the PR open and blocked for good.
        if (gh pr checks $Pr -R $Repo --required 2>$null | Select-String -Pattern '\bfail' -Quiet) {
            Stop-Plain "PR #${Pr}: CI failed, nothing merged (gh pr checks $Pr -R $Repo)"
        }
        Start-Sleep -Seconds 30
    }
}

Say 'Updating main'
Invoke-Checked 'git fetch failed' { git fetch --prune --prune-tags --tags --force origin }
Invoke-Checked 'git checkout main failed' { git checkout -q main }
Invoke-Checked 'local main has commits origin/main does not: push or drop them' { git merge -q --ff-only origin/main }

$cargo = Get-Content Cargo.toml -Raw
if ($cargo -notmatch '(?ms)^\[workspace\.package\][^\[]*?^version\s*=\s*"(\d+\.\d+\.\d+)"') {
    Stop-Plain 'no version found under [workspace.package] in Cargo.toml'
}
$version = $Matches[1]
$tag = "v$version"
$head = (git rev-parse HEAD).Trim()
Write-Host "main is $(git log -1 --format='%h %s'); version $version, tag $tag"

# What this signature vouches for: every change since the last version, and
# those that decide what is built or how it is installed. Nobody reviews a
# merge here, so whoever holds a token can put one in.
$last = "$(gh release view -R $Repo --json tagName -q .tagName 2>$null)".Trim()
if ($last) {
    Say "What changed since $last"
    git --no-pager log --format='%h  %an / %cn  %s' "$last..HEAD" | Out-Host
    $watched = @(git diff --name-only "$last..HEAD" -- .github scripts install android/gradle android/build.gradle.kts android/app/build.gradle.kts Cargo.lock '*/build.rs')
    if ($watched) {
        Write-Host ''
        Write-Host 'Of these, what builds, signs or installs:' -ForegroundColor Yellow
        $watched | ForEach-Object { Write-Host "  $_" }
    }
}
if ($Unattended -and $Commit -ne $head) {
    Stop-Plain "unattended, main is at ${head}: read what changed above, then pass -Commit $head"
}

# What people read after the update: a version with nothing to say is not
# tagged (the Release workflow refuses it too, twenty minutes later).
if (Get-Command python -ErrorAction SilentlyContinue) {
    $env:PYTHONUTF8 = '1'
    Invoke-Checked "$version says nothing of what it brings: write its lines in crates/itsanas-cli/src/news.txt" { python scripts/check-news.py }
}

$draft = (gh release view $tag -R $Repo --json isDraft -q .isDraft 2>$null)
if ($draft -eq 'false') {
    Stop-Plain "$tag is already published: bump the version in Cargo.toml (in the PR) first"
}
git rev-parse -q --verify "refs/tags/$tag" *> $null
$tagExists = ($LASTEXITCODE -eq 0)
$pushedAt = ''
if ($tagExists -and (git rev-list -n1 $tag).Trim() -ne $head) {
    Say "Cleaning: $tag points to $(git log -1 --format='%h %s' $tag), not main"
    if ($draft -eq 'true') { Invoke-Checked "could not delete the draft release $tag" { gh release delete $tag -R $Repo --yes } }
    git push -q origin ":refs/tags/$tag" 2>$null
    git tag -d $tag | Out-Null
    $tagExists = $false
}
if (-not $tagExists) {
    Say "Tagging $tag"
    Invoke-Checked 'git tag failed' { git tag $tag }
    $pushedAt = (Get-Date).ToUniversalTime().AddSeconds(-30).ToString('yyyy-MM-ddTHH:mm:ssZ')
    Invoke-Checked 'pushing the tag failed' { git push -q origin $tag }
}

Say "Waiting for the Release workflow on $tag (about 20 minutes)"
$run = ''
for ($i = 0; $i -lt 60 -and -not $run; $i++) {
    # Filtered here, not with gh's -q: Windows PowerShell 5 strips the double
    # quotes inside a native command's argument, so a jq string literal
    # (the date) arrived unquoted and jq refused it.
    $runs = gh run list -R $Repo --workflow release.yml --branch $tag --limit 5 --json databaseId,createdAt | ConvertFrom-Json
    $run = @($runs | Where-Object { -not $pushedAt -or ([datetime]$_.createdAt).ToUniversalTime() -ge [datetime]::Parse($pushedAt).ToUniversalTime() } |
        Select-Object -First 1 | ForEach-Object { $_.databaseId })[0]
    if (-not $run) { Start-Sleep -Seconds 5 }
}
if (-not $run) { Stop-Plain "no Release run started for $tag after 5 minutes: https://github.com/$Repo/actions" }
if (-not (Wait-ReleaseRun -Run $run -Repo $Repo)) {
    Stop-Plain "the Release workflow failed: gh run view $run -R $Repo --log-failed"
}

Say "Signing and publishing $tag"
[console]::Beep(880, 300); [console]::Beep(1320, 300)
& (Join-Path $PSScriptRoot 'sign-release.ps1') -Tag $tag -Commit $head -Repo $Repo -Local:$Local -Unattended:$Unattended -Passphrase $Passphrase
