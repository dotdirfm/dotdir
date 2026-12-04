$ErrorActionPreference = 'Stop'
Wait-Process -Id ([int]$env:DD_PID) -ErrorAction SilentlyContinue
if ((Get-FileHash -LiteralPath $env:DD_PACKAGE -Algorithm SHA256).Hash -ne $env:DD_SHA256) { throw 'Update checksum mismatch' }
$dir = Split-Path -LiteralPath $env:DD_TARGET
$argsForSetup = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS /DIR="' + $dir + '"'
$setup = Start-Process -FilePath $env:DD_PACKAGE -ArgumentList $argsForSetup -Wait -PassThru
if ($setup.ExitCode -ne 0) { throw "DotDir setup failed ($($setup.ExitCode))" }
Start-Process -FilePath $env:DD_TARGET
