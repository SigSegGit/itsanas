# Run by accents.sh, in Windows PowerShell 5.1 and PowerShell 7: one line per
# fault, then `checked`. ASCII: 5.1 reads a file without a mark as ANSI.
param([string]$Repo, [string]$Root)
$ErrorActionPreference = 'Stop'
$onWindows = $env:OS -eq 'Windows_NT'
$summer = [string][char]0xC9 + 't' + [char]0xE9
$utf8 = New-Object System.Text.UTF8Encoding $false

function Get-Script([string]$Name) { [System.IO.File]::ReadAllText((Join-Path $Repo "install/$Name"), $utf8) }
function Get-Functions([string]$Text) {
    $ast = [System.Management.Automation.Language.Parser]::ParseInput($Text, [ref]$null, [ref]$null)
    @($ast.FindAll({ param($n) $n -is [System.Management.Automation.Language.FunctionDefinitionAst] }, $false) |
        ForEach-Object { $_.Extent.Text }) -join "`n"
}

# provision.ps1, from the new passphrase file to the wrapper after it.
$text = Get-Script 'provision.ps1'
$from = $text.IndexOf('$pending = "$secretFile.new"')
$block = $text.Substring($from, $text.IndexOf('$wrapper = Join-Path $secretDir', $from) - $from)
# No Windows permissions elsewhere: the rest of the block is what is checked.
if (-not $onWindows) { $block = $block.Replace('$aclError = $_.Exception.Message', '$lockedDown = $true') }
$writer = Get-Functions $text
$told = New-Object System.Collections.Generic.List[string]
foreach ($case in @(@("$summer 2026", $true), @('plain words', $true), @("$summer 2026", $false))) {
    $passphrase, $works = $case
    . ([scriptblock]::Create($writer))
    function Write-Ok([string]$Said) { $told.Add("ok $Said") }
    function Write-Info([string]$Said) { $told.Add($Said) }
    function Write-Warn([string]$Said) { $told.Add("warn $Said") }
    $secretFile = Join-Path $Root 'passphrase.txt'
    [System.IO.File]::WriteAllText($secretFile, 'the one that works', $utf8)
    # A disk that keeps something else than what was written.
    if (-not $works) {
        function Write-PassphraseText([string]$Path, [string]$Text) { [System.IO.File]::WriteAllText($Path, '?t?') }
    }
    $told.Clear()
    . ([scriptblock]::Create($block))
    $holds = Get-Content -LiteralPath $secretFile -Raw
    $wanted = if ($works) { $passphrase } else { 'the one that works' }
    if ($holds -cne $wanted) { "provision.ps1 left another passphrase than the one $(if ($works) { 'given' } else { 'that worked' })" }
    if ($works -ne [bool]($told -like 'ok *')) { "provision.ps1 says the wrong thing of the passphrase file: $told" }
    if (Test-Path -LiteralPath "$secretFile.new") { 'provision.ps1 left passphrase.txt.new behind' }
    # What the program reads: UTF-8, with a mark or none.
    if ([System.IO.File]::ReadAllText($secretFile, $utf8) -cne $wanted) { 'the program would read another passphrase' }
}

# clean.ps1, a dry run: the folder of an account, named in UTF-8 by the program.
$node = Join-Path $Root 'node'
$synced = Join-Path $Root $summer
New-Item -ItemType Directory -Force -Path $node, $synced | Out-Null
[System.IO.File]::WriteAllText((Join-Path $synced '.itsanas-folder'), 'x')
[System.IO.File]::WriteAllText((Join-Path $node 'config'), "username = camille`nfolder = $synced`n", $utf8)
$env:LOCALAPPDATA = Join-Path $Root 'local'
$env:USERPROFILE = Join-Path $Root 'profile'
$env:ITSANAS_STARTUP_DIR = $Root
$own = (Get-Process -Id $PID).Path
function Get-Plan {
    # In a process of its own: clean.ps1 ends with `exit`.
    $file = Join-Path $Root 'plan.ps1'
    $clean = Join-Path $Repo 'install/clean.ps1'
    $lines = "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding `$false",
        "& '$clean' -Instance zz-check-e -NodeHome '$node' -PurgeAccount -PurgeFolder"
    [System.IO.File]::WriteAllText($file, ($lines -join "`n"), (New-Object System.Text.UTF8Encoding $true))
    $was = [Console]::OutputEncoding
    try { [Console]::OutputEncoding = $utf8 } catch { }
    $said = @(& $own -NoProfile -ExecutionPolicy Bypass -File $file 2>&1 | ForEach-Object { "$_" }) -join "`n"
    try { [Console]::OutputEncoding = $was } catch { }
    $said
}
$plan = Get-Plan
if (-not $plan.Contains("REMOVE $synced ")) { "clean.ps1 -PurgeFolder does not find a folder with an accent: $plan" }
Remove-Item -Force -LiteralPath (Join-Path $synced '.itsanas-folder')
$plan = Get-Plan
if ($plan.Contains("REMOVE $synced ") -or -not $plan.Contains($synced)) { "clean.ps1 -PurgeFolder does not name the folder it leaves: $plan" }

# get.ps1: the one sentence that says how the update went, in UTF-8.
$text = Get-Script 'get.ps1'
. ([scriptblock]::Create((Get-Functions $text)))
$ast = [System.Management.Automation.Language.Parser]::ParseInput($text, [ref]$null, [ref]$null)
$ask = @($ast.FindAll({ param($n)
    $n -is [System.Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq '$said' }, $true))
if ($ask.Count -ne 1) { throw "get.ps1 assigns `$said $($ask.Count) times, expected once" }
[System.IO.File]::WriteAllText((Join-Path $Root 'sentence'), "install$([char]0xE9)", $utf8)
if ($onWindows) {
    $exe = Join-Path $Root 'said.cmd'
    [System.IO.File]::WriteAllText($exe, "@type `"%~dp0sentence`"`r`n")
} else {
    $exe = Join-Path $Root 'said'
    [System.IO.File]::WriteAllText($exe, "#!/bin/sh`ncat `"`$(dirname `"`$0`")/sentence`"`n")
    chmod +x $exe
}
# The code page of a French window.
try { [Console]::OutputEncoding = [System.Text.Encoding]::GetEncoding(850) }
catch { [Console]::OutputEncoding = [System.Text.Encoding]::GetEncoding('iso-8859-1') }
$window = [Console]::OutputEncoding.CodePage
Invoke-Expression $ask[0].Extent.Text
if ("$said" -cne "install$([char]0xE9)") { "get.ps1 garbles what the program says of the update: $($said.Length) characters for 8" }
if ($LASTEXITCODE -ne 0) { "get.ps1 loses how the update ended: $LASTEXITCODE" }
if ([Console]::OutputEncoding.CodePage -ne $window) { "get.ps1 leaves the person's window in another code page" }
'checked'
