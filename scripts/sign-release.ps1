<#
.SYNOPSIS
    Sign and publish the ITSaNAS release CI has just built. Double-click
    sign-release.cmd beside this file, or run it from PowerShell.

.DESCRIPTION
    The release workflow (.github/workflows/release.yml) builds the binaries on
    a v* tag and leaves a DRAFT release holding them and an unsigned
    manifest.txt. This script, on Nicolas's PC:

      1. makes the release key the first time (asks before doing it, and says
         where the offline copy goes);
      2. finds the newest draft release with `gh`;
      3. downloads its manifest.txt and binaries, refuses unless each binary
         matches the manifest and the manifest's version is the tag's
         (`itsanas-release check`, which prints each SHA-256), and shows what
         it is about to sign;
      4. signs it with `itsanas-release sign`, which asks the passphrase itself,
         hidden -- this script never sees, prints or stores it;
      5. uploads manifest.txt.sig and publishes the release;
      6. says what was published;
      7. copies it to the mirror on the coordinator's host
         (mirror-release.ps1), when ITSANAS_MIRROR is set.

    Nothing secret leaves this PC: CI never holds the key (decided 2026-10-06,
    docs/RELEASING.md).

.PARAMETER Key
    The sealed key file. Default: $env:ITSANAS_RELEASE_KEY, else
    %USERPROFILE%\itsanas-release-key\release-signing.key. Deliberately not
    under %USERPROFILE%\.itsanas-*: install\clean.ps1 deletes those.

.PARAMETER Tag
    Sign this draft instead of the newest one.

.PARAMETER Unattended
    Ask nothing: sign and publish without the question, with the passphrase
    given as -Passphrase (a SecureString) or in $env:ITSANAS_RELEASE_PASSPHRASE.
    Stops if there is none or no key file: a key is never made unattended.

.PARAMETER CheckOnly
    Do every step up to the key and stop: nothing is asked, signed or published.
    With -Tag of a version already out, it tries the script before the day a
    release waits for it.

.PARAMETER Commit
    The commit to release, which release.ps1 gives. Default: the one checked
    out here. The tag has to be on it, before the build is looked at and again
    before the signature: a tag is moved by whoever holds a GitHub token.

.PARAMETER Local
    Build the Android application here (about ten minutes) rather than sign the
    one the workflow built. Done without asking when its run has none.

.PARAMETER CheckKeyOnly
    Unattended, and only check that the passphrase opens the release key.
#>
param(
    [string] $Key = $(if ($env:ITSANAS_RELEASE_KEY) { $env:ITSANAS_RELEASE_KEY } else { "$env:USERPROFILE\itsanas-release-key\release-signing.key" }),
    [string] $Tag = '',
    [string] $Commit = '',
    [string] $Repo = $(if ($env:ITSANAS_REPO) { $env:ITSANAS_REPO } else { 'SigSegGit/itsanas' }),
    # Leave the Android application out of this release (a PC without the
    # Android SDK). Phones then see no update until the next one carries it.
    [switch] $NoApk,
    [switch] $Local,
    [switch] $Unattended,
    [switch] $CheckKeyOnly,
    [switch] $CheckOnly,
    [securestring] $Passphrase
)

$ErrorActionPreference = 'Stop'
$checkout = Split-Path -Parent $PSScriptRoot
if ($CheckKeyOnly) { $Unattended = $true }

# The passphrase never stays in the environment: everything this script
# starts (cargo, gradle, gh, their build scripts) would inherit it. It is
# taken out here and put back for the one itsanas-release call that needs it
# (Invoke-WithPassphrase). An attended run drops a stale one, so the tool
# asks at the terminal as it always did.
if ($Unattended -and -not $Passphrase -and $env:ITSANAS_RELEASE_PASSPHRASE) {
    $Passphrase = ConvertTo-SecureString $env:ITSANAS_RELEASE_PASSPHRASE -AsPlainText -Force
}
Remove-Item Env:ITSANAS_RELEASE_PASSPHRASE -ErrorAction SilentlyContinue

# One plain line and a way out, never a stack trace: this is double-clicked.
function Stop-Plain {
    param([string] $Message)
    Write-Host ''
    Write-Host "error: $Message" -ForegroundColor Red
    exit 1
}

# The question comes after release.ps1's twenty-minute wait, or after a
# previous run's "press a key" pause: twice it read a keypress made meanwhile
# as an empty answer and stopped (hand test, 2026-10-22). So the keys waiting
# in the console are dropped first, and an empty line asks again, three times
# at most, instead of meaning no.
function Confirm-Yes {
    param([string] $Question, [string] $Hint = 'type y for yes, n for no')
    try { $Host.UI.RawUI.FlushInputBuffer() } catch { }
    for ($asked = 1; $asked -le 3; $asked++) {
        $answer = "$(Read-Host "$Question [y/N]")".Trim()
        if ($answer -match '^(y|yes|o|oui)$') { return $true }
        if ($answer) { return $false }
        Write-Host $Hint
    }
    return $false
}

# The signing tool is built from this checkout, so the code that touches the
# key is the code in the repository, not a binary downloaded from anywhere.
# Called as a statement, never inside `( ... )`: captured, its output (the
# public key and the offline-copy advice) would vanish into a variable instead
# of reaching the screen. The caller reads $LASTEXITCODE afterwards.
function Invoke-ReleaseTool {
    param([string[]] $Arguments)
    & cargo run -q --release --manifest-path (Join-Path $checkout 'Cargo.toml') -p itsanas-release -- @Arguments
}

# Built first, with no passphrase anywhere; then the binary alone runs with
# it in its environment, removed again whatever happens.
function Invoke-WithPassphrase {
    param([string[]] $Arguments)
    & cargo build -q --release --manifest-path (Join-Path $checkout 'Cargo.toml') -p itsanas-release
    if ($LASTEXITCODE -ne 0) { return }
    $targetDir = $(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $checkout 'target' })
    $exe = Join-Path $targetDir 'release/itsanas-release'
    if ($env:OS -eq 'Windows_NT') { $exe += '.exe' }
    $plain = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($Passphrase)
    try {
        $env:ITSANAS_RELEASE_PASSPHRASE = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($plain)
        & $exe @Arguments
    } finally {
        Remove-Item Env:ITSANAS_RELEASE_PASSPHRASE -ErrorAction SilentlyContinue
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($plain)
    }
}

if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    Stop-Plain 'the GitHub command line (gh) is not installed: winget install GitHub.cli, then gh auth login'
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Stop-Plain 'cargo is not installed here: install Rust from https://rustup.rs and run this again'
}
# 'Continue' around it: gh writes its status to stderr, and Windows PowerShell
# 5.1 turns redirected native stderr into a terminating error under 'Stop' --
# a stack trace on a double-click, even when gh is logged in.
$ErrorActionPreference = 'Continue'
& gh auth status *> $null
$ghAuth = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($ghAuth -ne 0) {
    Stop-Plain 'gh is not logged in to GitHub: run  gh auth login  then this again'
}

# ------------------------------------------------------------ the key, once
if ($Unattended -and -not $Passphrase -and -not $CheckOnly) {
    Stop-Plain 'unattended, but no passphrase was given: nothing was signed'
}
if ($Unattended -and -not $CheckOnly -and -not (Test-Path -LiteralPath $Key)) {
    Stop-Plain "unattended, and there is no release key at ${Key}: a key is made by hand, never unattended"
}
if ($CheckKeyOnly) {
    Invoke-WithPassphrase @('check-key', '--key', $Key)
    if ($LASTEXITCODE -ne 0) { Stop-Plain 'the passphrase does not open the release key (the reason is just above)' }
    exit 0
}
if (-not $CheckOnly -and -not (Test-Path -LiteralPath $Key)) {
    Write-Host "There is no release key at $Key."
    Write-Host 'The release key signs every ITSaNAS version; nodes install only what it signed.'
    Write-Host 'It is made once, here, sealed under a passphrase you choose.'
    if (-not (Confirm-Yes 'Create it now?')) {
        Stop-Plain 'nothing was done. If your key file is elsewhere, set ITSANAS_RELEASE_KEY to its path.'
    }
    Invoke-ReleaseTool @('keygen', '--out', $Key)
    if ($LASTEXITCODE -ne 0) {
        Stop-Plain 'the key was not created (the reason is just above): run this again'
    }
    Write-Host ''
    Write-Host 'Do the offline copy now, before publishing anything: copy the file above to a'
    Write-Host 'USB stick, put the stick in a drawer, and keep the passphrase on paper elsewhere.'
    [void] (Read-Host 'Press Enter once the copy is made')
}

# ------------------------------------------------------- the draft to sign
if (-not $Tag) {
    $Tag = (& gh release list -R $Repo --limit 30 --json tagName,isDraft --jq '[.[] | select(.isDraft)][0].tagName // empty') | Select-Object -First 1
    if ($LASTEXITCODE -ne 0) { Stop-Plain "could not list the releases of ${Repo}: check your network and gh auth status" }
    if (-not $Tag) {
        Stop-Plain "no draft release in ${Repo}: push a v* tag and wait for the release workflow to finish"
    }
}

# What is signed is what is checked out here, never what GitHub says a tag is.
$here = "$(& git -C $checkout rev-parse HEAD)".Trim()
if ($CheckOnly -and -not $Commit) {
    $here = "$(& git -C $checkout rev-list -n1 "refs/tags/$Tag")".Trim()
}
if ($Commit -and $Commit -ne $here) { Stop-Plain "this checkout is on $here, not on $Commit`: nothing was signed" }
$Commit = $here
if ($Commit -notmatch '^[0-9a-f]{40}$') { Stop-Plain "no commit is known here for ${Tag}: git fetch --tags, then run this again" }
function Assert-Commit {
    if (-not $CheckOnly -and (& git -C $checkout status --porcelain)) {
        Stop-Plain "uncommitted changes in ${checkout}: nothing was signed"
    }
    $tagged = "$(& gh api "repos/$Repo/commits/$Tag" --jq .sha)".Trim()
    if ($LASTEXITCODE -ne 0) { Stop-Plain "could not read the commit of ${Tag}: nothing was signed" }
    if ($tagged -ne $Commit) {
        Stop-Plain "$Tag is on $tagged on GitHub and this checkout is on ${Commit}: somebody moved it, or this is not the tag's checkout (git switch --detach $Tag); nothing was signed"
    }
}
Assert-Commit

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("itsanas-sign-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    # Every binary too, not only the manifest: a draft is writable by anyone
    # with write access to the repository, so the manifest is signed only once
    # each binary it lists has been measured here and found identical.
    & gh release download $Tag -R $Repo -p manifest.txt -p 'ITSaNAS-*' -D $work
    if ($LASTEXITCODE -ne 0) { Stop-Plain "could not download release ${Tag}: did the release workflow finish? Look at its run on GitHub" }
    $manifest = Join-Path $work 'manifest.txt'
    Invoke-ReleaseTool @('check', '--dir', $work, '--tag', $Tag)
    if ($LASTEXITCODE -ne 0) {
        Stop-Plain "the draft $Tag does not match its own manifest (the reason is just above): do not sign it, nothing was signed"
    }
    # A manifest rewritten together with its binaries passes `check`: what is
    # signed is what the workflow's run for this tag's commit kept, byte for
    # byte, the Windows installer included. GitHub keeps a run's files
    # 30 days. Nor is anything published that was not looked at.
    $assets = @(& gh release view $Tag -R $Repo --json assets --jq '.assets[].name')
    if ($LASTEXITCODE -ne 0) { Stop-Plain "could not list the files of ${Tag}: nothing was signed" }
    $unknown = @($assets | Where-Object { $_ -notin 'manifest.txt', 'manifest.txt.sig' -and -not (Test-Path -LiteralPath (Join-Path $work $_)) })
    if ($unknown) { Stop-Plain "the draft $Tag has files no release has ($($unknown -join ', ')): nothing was signed" }
    $run = & gh run list -R $Repo --workflow release.yml --commit $Commit --branch $Tag --event push --status success --limit 1 --json databaseId --jq '.[0].databaseId // empty'
    if ($LASTEXITCODE -ne 0 -or -not $run) { Stop-Plain "no successful run of the release workflow for ${Tag}: nothing was signed" }
    $kept = Join-Path $work 'built'
    & gh run download $run -R $Repo -D $kept
    if ($LASTEXITCODE -ne 0) { Stop-Plain "the files of run $run are not there any more (GitHub keeps them 30 days): delete the draft, then run all the jobs of the release workflow again for $Tag; nothing was signed" }
    $same = @('same-as-built', '--dir', $work, '--run', $kept)
    if (-not $NoApk) { $same += '--apk-next' }
    Invoke-ReleaseTool $same
    if ($LASTEXITCODE -ne 0) {
        Stop-Plain "the draft $Tag is not what the workflow built (the reason is just above): do not sign it, nothing was signed"
    }
    if ($CheckOnly) {
        # -CheckOnly -Tag of a published version: every step up to the key, tried
        # before the day a release waits for it. Nothing was asked or written.
        Write-Host "$Tag is what the workflow built, byte for byte. Nothing was signed."
        return
    }
    $lines = Get-Content -LiteralPath $manifest
    $version = ($lines | Where-Object { $_ -like 'version *' } | Select-Object -First 1) -replace '^version ', ''

    # The Android application, signed here and not by the release workflow:
    # Android installs an update only when it is signed with the same key as
    # the installed app, and that key lives on this PC alone
    # (docs/ANDROID-RELEASE.md). The workflow built it, or this PC does
    # (-Local). Added to the manifest only after `check`
    # above found every desktop binary identical to the workflow's manifest,
    # so rewriting the manifest here measures nothing that was not already
    # checked; the APK is then signed with everything else.
    if (-not $NoApk) {
        $cargoVersion = (Select-String -LiteralPath (Join-Path $checkout 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
        if ($cargoVersion -ne $version) {
            Stop-Plain "this checkout is $cargoVersion and the draft is ${version}: switch to the tag's commit (git switch --detach $Tag), or pass -NoApk"
        }
        $unsigned = $(if (-not $Local) { Get-ChildItem -LiteralPath $kept -Recurse -File -Filter '*-unsigned.apk' | Select-Object -First 1 })
        if ($unsigned) {
            Write-Host "Signing the Android application $version the workflow built..."
        } else {
            if (-not $Local) { Write-Host "Run $run has no Android application: it is built here." }
            Write-Host "Building the Android application $version (a few minutes)..."
        }
        # Git's own bash, found by its path: under PowerShell a bare `bash` is
        # WSL's (System32\bash.exe), which on 2026-10-31 ate the backslashes of
        # the script's path and found nothing to run. Forward slashes for the
        # same reason.
        $gitRoot = Split-Path (Get-Command git).Source
        $gitBash = @(
            (Join-Path $env:ProgramFiles 'Git\bin\bash.exe'),
            (Join-Path $gitRoot '..\bin\bash.exe'),
            (Join-Path $gitRoot '..\..\bin\bash.exe')
        ) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        if (-not $gitBash) { Stop-Plain 'Git Bash (bash.exe of Git for Windows) was not found: install Git for Windows, or pass -NoApk' }
        # Refused without the key of the published ones, which a worktree has not.
        $env:ITSANAS_PUBLISH = '1'
        $signed = Join-Path $work "ITSaNAS-$version-Android.apk"
        $build = $(if ($unsigned) { @('sign', $unsigned.FullName.Replace('\', '/'), $signed.Replace('\', '/')) } else { @('release') })
        try { & $gitBash ((Join-Path $checkout 'scripts/build-apk.sh').Replace('\', '/')) @build }
        finally { Remove-Item Env:ITSANAS_PUBLISH }
        if ($LASTEXITCODE -ne 0) { Stop-Plain 'the Android application was not made (the reason is just above): fix it, or pass -NoApk; nothing was signed' }
        # One file, named for the program, the platform and the version: the
        # one a person downloads and the one the phones' updater fetches.
        if (-not $unsigned) {
            Copy-Item -LiteralPath (Join-Path $checkout 'android/app/build/outputs/apk/release/app-release.apk') -Destination $signed
        }
        Invoke-ReleaseTool @('manifest', '--version', $version, '--dir', $work)
        if ($LASTEXITCODE -ne 0) { Stop-Plain 'the manifest could not take the Android application: nothing was signed' }
        & gh release upload $Tag -R $Repo (Join-Path $work "ITSaNAS-$version-Android.apk") $manifest --clobber
        if ($LASTEXITCODE -ne 0) { Stop-Plain "the Android application could not be uploaded to ${Tag}: run this again, it is safe" }
        Invoke-ReleaseTool @('check', '--dir', $work, '--tag', $Tag)
        if ($LASTEXITCODE -ne 0) { Stop-Plain 'the manifest with the Android application does not match the files: nothing was signed' }
        $lines = Get-Content -LiteralPath $manifest
    }
    $targets = @($lines | Where-Object { $_ -like 'file *' } | ForEach-Object { ($_ -split ' ')[1] })

    Write-Host ''
    Write-Host "Draft ${Tag}: ITSaNAS $version, $($targets.Count) binaries:"
    $targets | ForEach-Object { Write-Host "  $_" }
    if ($Unattended) {
        Write-Host 'Unattended: signing and publishing without asking.'
    } elseif (-not (Confirm-Yes 'Sign it and publish it?' 'type y to sign and publish, n to stop')) {
        Stop-Plain 'nothing was signed or published'
    }

    # Once more, against what the workflow kept fetched anew: the Android build
    # ran other people's code on this PC since.
    Assert-Commit
    $again = Join-Path $work 'again'
    & gh run download $run -R $Repo -D $again
    if ($LASTEXITCODE -ne 0) { Stop-Plain "the files of run $run could not be fetched again: nothing was signed" }
    $same[4] = $again
    Invoke-ReleaseTool $same
    if ($LASTEXITCODE -ne 0) {
        Stop-Plain "what is about to be signed is not what the workflow built (the reason is just above): nothing was signed"
    }
    if (-not $NoApk -and $unsigned) {
        $twin = Get-ChildItem -LiteralPath $again -Recurse -File -Filter $unsigned.Name | Select-Object -First 1
        if (-not $twin -or (Get-FileHash -LiteralPath $twin.FullName).Hash -ne (Get-FileHash -LiteralPath $unsigned.FullName).Hash) {
            Stop-Plain 'the Android application signed here is not the one the workflow built: nothing was signed'
        }
    }
    # And the manifest itself, which is what the signature is of.
    Invoke-ReleaseTool @('check', '--dir', $work, '--tag', $Tag)
    if ($LASTEXITCODE -ne 0) { Stop-Plain 'the manifest does not match the files any more: nothing was signed' }

    if ($Unattended) {
        Invoke-WithPassphrase @('sign', $manifest, '--key', $Key)
    } else {
        Invoke-ReleaseTool @('sign', $manifest, '--key', $Key)
    }
    if ($LASTEXITCODE -ne 0) {
        Stop-Plain 'not signed (the reason is just above): nothing was published'
    }
    & gh release upload $Tag -R $Repo "$manifest.sig" --clobber
    if ($LASTEXITCODE -ne 0) { Stop-Plain "the signature could not be uploaded to ${Tag}: run this again, it is safe" }
    # The notes with this release's tag and version in each direct link.
    $notes = Join-Path $work 'notes.md'
    # No Android link when this release carries no APK (-NoApk).
    $text = (Get-Content -Raw -LiteralPath (Join-Path $checkout 'install/release-notes.md')).Replace('{tag}', $Tag).Replace('{version}', $version)
    if (-not ($lines | Where-Object { $_ -like 'file android-apk *' })) {
        $text = (($text -split "`n") | Where-Object { $_ -notlike '*-Android.apk*' }) -join "`n"
    }
    # Without a byte-order mark, which Windows PowerShell's utf8 would write.
    [System.IO.File]::WriteAllText($notes, $text, (New-Object System.Text.UTF8Encoding $false))
    & gh release edit $Tag -R $Repo --draft=false --notes-file $notes
    if ($LASTEXITCODE -ne 0) { Stop-Plain "signed and uploaded, but $Tag is still a draft: run this again, or publish it on GitHub" }

    Write-Host ''
    Write-Host "Published ITSaNAS $version ($Tag), signed, for: $($targets -join ', ')." -ForegroundColor Green
    Write-Host "Testers can now install it: see docs/RELEASING.md."
    # The copy for networks that cannot reach GitHub. Published already: a
    # failure here is said, and fixed by running mirror-release.ps1 again.
    & (Join-Path $PSScriptRoot 'mirror-release.ps1') -Tag $Tag -Repo $Repo
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
