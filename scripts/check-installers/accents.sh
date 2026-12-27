# Sourced by scripts/check-installers.sh, in its shell and in its order:
# passphrases, folders and sentences with accents, in both PowerShells.

# red_team: Windows PowerShell 5.1, which the documented commands start, reads
# a file without a mark in the ANSI code page and a program's answer in the
# window's, and writes `?` for what "ascii" lacks. Each piece is cut out of the
# script as written and run by every PowerShell there is: 5.1 on Windows, 7
# there and elsewhere (accents.ps1).

accents=$(mktemp -d)
accents_root=$accents
accents_repo=$(pwd)
if command -v cygpath >/dev/null 2>&1; then
    accents_root=$(cygpath -w "$accents")
    accents_repo=$(cygpath -w "$accents_repo")
fi
# What it says is kept in ASCII: 5.1 speaks the window's code page.
accents_ran=
for shell in powershell.exe pwsh; do
    # 5.1 from WSL would be given paths it cannot read.
    [ "$shell" = pwsh ] || command -v cygpath >/dev/null 2>&1 || continue
    command -v "$shell" >/dev/null 2>&1 || continue
    accents_ran="$accents_ran $shell"
    out=$($shell -NoProfile -ExecutionPolicy Bypass -File scripts/check-installers/accents.ps1 -Repo "$accents_repo" -Root "$accents_root" 2>&1 </dev/null | LC_ALL=C tr -cd '\n -~')
    if [ "$out" = checked ]; then
        say "red_team: accents survive provision.ps1, clean.ps1 and get.ps1 in $shell"
    else
        bad "red_team: accents in $shell:"
        printf '%s\n' "$out" | sed 's/^/       /'
    fi
done
[ -n "$accents_ran" ] || say "no PowerShell here; accents were not checked"
rm -rf "$accents"

# 5.1 is on no machine CI runs this on: the text says what only it would show.
if grep -n 'Get-Content.*\$config' install/clean.ps1 | grep -qv -e '-Encoding UTF8'; then
    bad "clean.ps1 reads a node's config without -Encoding UTF8, which powershell.exe 5.1 reads as ANSI"
fi
