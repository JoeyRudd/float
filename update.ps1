# Builds Float from this folder and updates the installed copy.
#
#     .\update.ps1
#
# The running Float quits, and the new one starts. Settings are kept.

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$inno = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $inno) { throw 'Install Inno Setup 6 first: https://jrsoftware.org/isinfo.php' }

cargo build --release --locked
if ($LASTEXITCODE) { throw 'The build failed.' }
& $inno /Qp installer\float.iss
if ($LASTEXITCODE) { throw 'The installer could not be made.' }

# The installer asks a running Float to quit.
$setup = Start-Process target\float-setup.exe '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
if ($setup.ExitCode) { throw "Installing failed with code $($setup.ExitCode)." }
Start-Process "$env:LOCALAPPDATA\Programs\Float\float.exe"
'Float is up to date and running.'
