param([switch]$SkipRelaunch)
$ErrorActionPreference = 'Stop'
Wait-Process -Id ([int]$env:DD_PID) -ErrorAction SilentlyContinue
if ((Get-FileHash -LiteralPath $env:DD_PACKAGE -Algorithm SHA256).Hash -ne $env:DD_SHA256) { throw 'Update checksum mismatch' }
$dir = Split-Path -LiteralPath $env:DD_TARGET
$argsForSetup = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCLOSEAPPLICATIONS /NORESTARTAPPLICATIONS /DIR="' + $dir + '"'
$setup = Start-Process -FilePath $env:DD_PACKAGE -ArgumentList $argsForSetup -Wait -PassThru
if ($setup.ExitCode -ne 0) { throw "DotDir setup failed ($($setup.ExitCode))" }
if ($SkipRelaunch) { return }
$app = Start-Process -FilePath $env:DD_TARGET -WindowStyle Normal -PassThru
# Only restore an iconic window. Leave maximized windows and foreground focus alone.
for ($attempt = 0; $attempt -lt 100; $attempt++) {
    $app.Refresh()
    if ($app.HasExited) { break }
    $handle = $app.MainWindowHandle
    if ($handle -ne [IntPtr]::Zero) {
        Add-Type -Name UpdateWindow -Namespace DotDir -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool IsIconic(System.IntPtr hwnd);
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool ShowWindowAsync(System.IntPtr hwnd, int command);
'@
        if ([DotDir.UpdateWindow]::IsIconic($handle)) {
            [void][DotDir.UpdateWindow]::ShowWindowAsync($handle, 9) # SW_RESTORE
        }
        break
    }
    Start-Sleep -Milliseconds 100
}
