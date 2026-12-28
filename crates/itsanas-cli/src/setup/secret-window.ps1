# The windows `itsanas setup` opens on Windows for the recovery words and the
# passphrase (crates/itsanas-cli/src/setup/secrets.rs).
#
# This text is constant and holds no secret: PowerShell may write a script to
# the event log, and the words must never be in one. They arrive as data on
# standard input, after this script, and the answers leave on standard output
# as hexadecimal UTF-8 -- a redirected console writes in its code page, which
# would change an accented passphrase into another one.
#
# Input lines: mode (show | new-passphrase | passphrase | phrase), then one
# extra line (the positions to ask back, or in Base64 the purpose, or for
# `phrase` why it is asked again), then in Base64 the words for `show`, or for
# `phrase` what was typed. Exit 0 with the answers, 2 when cancelled.
param([System.IO.TextReader]$In)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

$mode = $In.ReadLine()
$extra = $In.ReadLine()
$data = $In.ReadLine()

$font = New-Object System.Drawing.Font('Segoe UI', 12)
$bold = New-Object System.Drawing.Font('Segoe UI', 12, [System.Drawing.FontStyle]::Bold)
$words = New-Object System.Drawing.Font('Consolas', 16, [System.Drawing.FontStyle]::Bold)

function From-Base64([string]$Text) {
    if (-not $Text) { return '' }
    return [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Text))
}

function Write-Answer([string]$Value) {
    $hex = ([Text.Encoding]::UTF8.GetBytes($Value) | ForEach-Object { $_.ToString('x2') }) -join ''
    [Console]::Out.WriteLine($hex)
}

# The program that asks. Gone, nobody reads the answer: the window goes too, or
# it stays over the desktop and takes a passphrase for nothing.
$asker = $null
try {
    $asking = (Get-CimInstance Win32_Process -Filter "ProcessId=$PID").ParentProcessId
} catch { $asking = $null }
if ($asking) {
    try { $asker = [Diagnostics.Process]::GetProcessById($asking) } catch { exit 2 }
}

function Close-WithAsker {
    $from = $asker
    if (-not $from) { return }
    $timer = New-Object System.Windows.Forms.Timer
    $timer.Interval = 1000
    $timer.Add_Tick({
        if ($from.HasExited) {
            # Not a Cancel: a window opened from this one would keep both.
            [Environment]::Exit(2)
        }
    }.GetNewClosure())
    $timer.Start()
}

# On top, centred, in the taskbar, and given the focus: a window that opens
# behind the terminal that started it looks like a setup that hung.
function New-Window([string]$Title, [int]$Width, [int]$Height) {
    $form = New-Object System.Windows.Forms.Form
    $form.Text = $Title
    $form.ClientSize = New-Object System.Drawing.Size($Width, $Height)
    $form.StartPosition = 'CenterScreen'
    $form.TopMost = $true
    $form.ShowInTaskbar = $true
    $form.FormBorderStyle = 'FixedDialog'
    $form.MaximizeBox = $false
    $form.MinimizeBox = $false
    $form.Font = $font
    $form.Add_Shown({ $this.Activate(); $this.BringToFront() })
    Close-WithAsker
    return $form
}

function Add-Label($Form, [string]$Text, [int]$X, [int]$Y, [int]$Width, [int]$Height, $Font) {
    $label = New-Object System.Windows.Forms.Label
    $label.Text = $Text
    $label.Location = New-Object System.Drawing.Point($X, $Y)
    $label.Size = New-Object System.Drawing.Size($Width, $Height)
    if ($Font) { $label.Font = $Font }
    $Form.Controls.Add($label)
    return $label
}

function Add-Box($Form, [int]$X, [int]$Y, [int]$Width) {
    $box = New-Object System.Windows.Forms.TextBox
    $box.Location = New-Object System.Drawing.Point($X, $Y)
    $box.Size = New-Object System.Drawing.Size($Width, 30)
    $box.UseSystemPasswordChar = $true
    $Form.Controls.Add($box)
    return $box
}

function Add-Buttons($Form, [string]$Ok, [int]$Y) {
    $width = $Form.ClientSize.Width
    $okButton = New-Object System.Windows.Forms.Button
    $okButton.Text = $Ok
    $okButton.Size = New-Object System.Drawing.Size(240, 38)
    $okButton.Location = New-Object System.Drawing.Point(($width - 380), $Y)
    $okButton.DialogResult = [System.Windows.Forms.DialogResult]::OK
    $cancel = New-Object System.Windows.Forms.Button
    $cancel.Text = 'Cancel'
    $cancel.Size = New-Object System.Drawing.Size(120, 38)
    $cancel.Location = New-Object System.Drawing.Point(($width - 130), $Y)
    $cancel.DialogResult = [System.Windows.Forms.DialogResult]::Cancel
    $Form.Controls.Add($okButton)
    $Form.Controls.Add($cancel)
    $Form.AcceptButton = $okButton
    $Form.CancelButton = $cancel
    return $okButton
}

function Show-Words([string]$Phrase) {
    $list = @($Phrase -split '\s+' | Where-Object { $_ })
    $form = New-Window 'ITSaNAS - your recovery words' 760 560
    [void](Add-Label $form ('Keep these 24 words somewhere safe: a password manager (KeePass, ' +
        'Bitwarden...) is better than paper. Anyone with them can read your files. ' +
        'ITSaNAS will never ask for them in a web page.') 20 16 720 56 $bold)
    for ($index = 0; $index -lt $list.Count; $index++) {
        $column = $index % 4
        $row = [Math]::Floor($index / 4)
        $text = '{0,2}. {1}' -f ($index + 1), $list[$index]
        [void](Add-Label $form $text (20 + 182 * $column) (88 + 56 * $row) 178 40 $words)
    }
    # Copy and save, allowed (Nicolas, 2026-10-07): forced paper loses more
    # accounts than it protects. Both say the risk: malware reads the
    # clipboard and the disk. The clipboard is emptied after 60 s if it still
    # holds the words.
    $warning = Add-Label $form '' 20 418 720 36 $null
    $warning.ForeColor = [System.Drawing.Color]::DarkGoldenrod
    $copy = New-Object System.Windows.Forms.Button
    $copy.Text = 'Copy'
    $copy.Size = New-Object System.Drawing.Size(110, 34)
    $copy.Location = New-Object System.Drawing.Point(20, 460)
    $copy.Add_Click({
        [System.Windows.Forms.Clipboard]::SetText($Phrase)
        $warning.Text = 'Copied. Paste it into your password manager now: the clipboard is emptied in 60 seconds, and any program running as you can read it until then.'
        # This window's process ends when it closes, and a timer with it, so
        # the clearing is a separate hidden process. It is given only the
        # words' SHA-256, never the words: a command line is readable by
        # every program of this account.
        $sha = [System.Security.Cryptography.SHA256]::Create()
        $hash = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Phrase))) -replace '-', ''
        $clear = 'Start-Sleep -Seconds 60; Add-Type -AssemblyName System.Windows.Forms; ' +
            '$t = [System.Windows.Forms.Clipboard]::GetText(); $s = [System.Security.Cryptography.SHA256]::Create(); ' +
            "if (([BitConverter]::ToString(`$s.ComputeHash([Text.Encoding]::UTF8.GetBytes(`$t))) -replace '-', '') -eq '$hash') " +
            '{ [System.Windows.Forms.Clipboard]::Clear() }'
        Start-Process -WindowStyle Hidden -FilePath 'powershell.exe' -ArgumentList @('-NoProfile', '-STA', '-Command', $clear)
    })
    $form.Controls.Add($copy)
    $save = New-Object System.Windows.Forms.Button
    $save.Text = 'Save to a file...'
    $save.Size = New-Object System.Drawing.Size(150, 34)
    $save.Location = New-Object System.Drawing.Point(140, 460)
    $save.Add_Click({
        $dialog = New-Object System.Windows.Forms.SaveFileDialog
        $dialog.FileName = 'itsanas-recovery-words.txt'
        $dialog.Filter = 'Text (*.txt)|*.txt'
        if ($dialog.ShowDialog($form) -eq [System.Windows.Forms.DialogResult]::OK) {
            [System.IO.File]::WriteAllText($dialog.FileName, ($Phrase + [Environment]::NewLine))
            $warning.Text = 'Saved. Move it to a USB stick or a password manager: on this disk, anyone who takes the machine has your files.'
        }
    })
    $form.Controls.Add($save)
    [void](Add-Buttons $form 'I have kept them' 500)
    return ($form.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK)
}

function Ask-Back([int[]]$Positions) {
    $form = New-Window 'ITSaNAS - check your recovery words' 560 300
    [void](Add-Label $form 'From where you kept them, type the words at these positions.' 20 16 520 30 $null)
    $boxes = @()
    for ($index = 0; $index -lt $Positions.Count; $index++) {
        $y = 64 + 52 * $index
        [void](Add-Label $form ('Word number {0}:' -f $Positions[$index]) 20 ($y + 3) 200 30 $null)
        $boxes += Add-Box $form 230 $y 300
    }
    [void](Add-Buttons $form 'Check' 236)
    if ($form.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { return $null }
    return @($boxes | ForEach-Object { $_.Text })
}

# The rule for a new passphrase: MIN_PASSPHRASE_CHARS and MAX_PASSPHRASE_CHARS in
# crates/itsanas-node/src/node.rs, which a test holds these two to.
$MinPassphraseChars = 6
$MaxPassphraseChars = 128

function Ask-Secret([string]$Title, [string]$Prompt, [bool]$Twice) {
    # Copied here because a closure takes this function's variables and no
    # others: at the script's level these would read as nothing in the click.
    $min = $MinPassphraseChars
    $max = $MaxPassphraseChars
    # As tall as what it says: a name in it may take one more line.
    # Asked of a label, which wraps as the one shown does.
    $probe = New-Object System.Windows.Forms.Label
    $probe.Font = $font
    $probe.Text = $Prompt
    $more = [Math]::Max(0, $probe.GetPreferredSize((New-Object System.Drawing.Size(560, 0))).Height - 56)
    $form = New-Window $Title 600 ($more + $(if ($Twice) { 300 } else { 260 }))
    [void](Add-Label $form $Prompt 20 16 560 (56 + $more) $null)
    $first = Add-Box $form 20 (80 + $more) 560
    $second = $null
    if ($Twice) {
        [void](Add-Label $form 'The same again:' 20 (122 + $more) 300 26 $null)
        $second = Add-Box $form 20 (150 + $more) 560
        # A passphrase nobody can check as it is typed is the one written down
        # wrong; hidden stays the default, for whoever is looking over a shoulder.
        $show = New-Object System.Windows.Forms.CheckBox
        $show.Text = 'Show'
        $show.Location = New-Object System.Drawing.Point(20, (184 + $more))
        $show.Size = New-Object System.Drawing.Size(120, 26)
        $show.Add_CheckedChanged({
            $first.UseSystemPasswordChar = -not $show.Checked
            $second.UseSystemPasswordChar = -not $show.Checked
        }.GetNewClosure())
        $form.Controls.Add($show)
    }
    $problem = Add-Label $form '' 20 ($more + $(if ($Twice) { 212 } else { 186 })) 560 26 $null
    $problem.ForeColor = [System.Drawing.Color]::Firebrick
    $ok = Add-Buttons $form 'OK' ($more + $(if ($Twice) { 250 } else { 210 }))
    # Checked here, with the window still open, so a mistyped second copy
    # costs a retype rather than a whole new run of setup.
    $ok.Add_Click({
        # Characters as the core counts them: one outside the basic plane is
        # two units of .NET's Length, and three of them are not six.
        $characters = @($first.Text.ToCharArray() | Where-Object { -not [char]::IsLowSurrogate($_) }).Count
        if ($first.Text.Length -eq 0) {
            $problem.Text = 'It cannot be empty.'
            $form.DialogResult = [System.Windows.Forms.DialogResult]::None
        } elseif ($Twice -and ($characters -lt $min -or $characters -gt $max)) {
            $problem.Text = ('{0} to {1} characters; this one has {2}.' -f $min, $max, $characters)
            $form.DialogResult = [System.Windows.Forms.DialogResult]::None
        } elseif ($Twice -and -not [string]::Equals($first.Text, $second.Text, [StringComparison]::Ordinal)) {
            $problem.Text = 'The two did not match. Type them again.'
            $second.Text = ''
            $form.DialogResult = [System.Windows.Forms.DialogResult]::None
        }
    }.GetNewClosure())
    if ($form.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { return $null }
    return $first.Text
}

# The 24 words, as the engine counts them: the numbers of a numbered sheet
# ("7.") are not words.
function Find-Words([string]$Text) {
    return @([regex]::Matches($Text, '\S+') | Where-Object { $_.Value -notmatch '^\d+\.$' })
}

# Hidden on one line, or shown on several to be read against the sheet: a
# WinForms box of several lines hides nothing, so it is one or the other.
function Set-Shown($Box, [bool]$Shown) {
    $Box.UseSystemPasswordChar = -not $Shown
    $Box.Multiline = $Shown
    $Box.Height = $(if ($Shown) { 110 } else { 30 })
}

function Ask-Phrase([string]$Typed, [string]$Why) {
    $form = New-Window 'ITSaNAS - enter your recovery words' 680 340
    [void](Add-Label $form ('Your 24 recovery words, in order, separated by spaces. ' +
        'They stay on this machine.') 20 16 640 30 $null)
    $box = Add-Box $form 20 56 640
    $box.Text = $Typed
    $show = New-Object System.Windows.Forms.CheckBox
    $show.Text = 'Show the words'
    $show.Location = New-Object System.Drawing.Point(20, 176)
    $show.Size = New-Object System.Drawing.Size(220, 26)
    $form.Controls.Add($show)
    $counted = Add-Label $form '' 440 178 220 26 $null
    $counted.TextAlign = 'TopRight'
    $problem = Add-Label $form $Why 20 210 640 60 $null
    $problem.ForeColor = [System.Drawing.Color]::Firebrick
    # Functions made here are not seen from a click's closure; these are.
    $find = ${function:Find-Words}
    $shown = ${function:Set-Shown}
    $wrong = if ($Why -match '^word (\d+) ') { [int]$Matches[1] } else { 0 }
    # The word to correct is selected: typing replaces it, and it alone.
    $point = {
        $all = @(& $find $box.Text)
        if ($wrong -gt 0 -and $all.Count -ge $wrong) {
            $box.Select($all[$wrong - 1].Index, $all[$wrong - 1].Length)
        }
    }.GetNewClosure()
    $count = { $counted.Text = ('{0} of 24 words' -f @(& $find $box.Text).Count) }.GetNewClosure()
    $box.Add_TextChanged($count)
    $show.Add_CheckedChanged({
        & $shown $box $show.Checked
        [void]$box.Focus()
        & $point
    }.GetNewClosure())
    $form.Add_Shown({ [void]$box.Focus(); & $point }.GetNewClosure())
    & $count
    $ok = Add-Buttons $form 'OK' 286
    $ok.Add_Click({
        $has = @(& $find $box.Text).Count
        if ($has -ne 24) {
            $problem.Text = ('24 words are needed, in order; this has {0}.' -f $has)
            $form.DialogResult = [System.Windows.Forms.DialogResult]::None
        }
    }.GetNewClosure())
    if ($form.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { return $null }
    return $box.Text
}

switch ($mode) {
    'show' {
        $positions = @($extra -split ' ' | Where-Object { $_ } | ForEach-Object { [int]$_ })
        if (-not (Show-Words (From-Base64 $data))) { exit 2 }
        $typed = Ask-Back $positions
        if ($null -eq $typed) { exit 2 }
        foreach ($word in $typed) { Write-Answer $word }
    }
    'new-passphrase' {
        $value = Ask-Secret 'ITSaNAS - choose a passphrase' ('A passphrase for this machine''s keys. ' +
            ('{0} to {1} characters. Choose a long one, and write it down: it is asked when this machine starts ITSaNAS.' -f $MinPassphraseChars, $MaxPassphraseChars)) $true
        if ($null -eq $value) { exit 2 }
        Write-Answer $value
    }
    'passphrase' {
        $value = Ask-Secret 'ITSaNAS - your passphrase' (From-Base64 $extra) $false
        if ($null -eq $value) { exit 2 }
        Write-Answer $value
    }
    'phrase' {
        $value = Ask-Phrase (From-Base64 $data) (From-Base64 $extra)
        if ($null -eq $value) { exit 2 }
        Write-Answer $value
    }
    default { exit 3 }
}
exit 0
