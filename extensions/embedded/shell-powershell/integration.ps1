$global:DotDirCommands = $env:DOTDIR_COMMANDS
Remove-Item Env:DOTDIR_COMMANDS -ErrorAction SilentlyContinue
# Keep PSReadLine's editing, validation and history policy. A host without
# PSReadLine stays conventional because we cannot observe command submission.
if (!(Get-Command PSConsoleHostReadLine -ErrorAction SilentlyContinue)) {
    Import-Module PSReadLine -ErrorAction SilentlyContinue
}
if (!(Test-Path Function:PSConsoleHostReadLine)) { return }
$global:DotDirRead = $function:PSConsoleHostReadLine
$global:DotDirPrompt = $function:prompt
# Advertise support only to this session. Older or third-party hooks still
# receive the inline directory change from DotDir.
if ('@MODE@' -eq 'integrated') {
    [IO.File]::WriteAllText("$global:DotDirCommands.cwd-supported", '1')
}
function global:PSConsoleHostReadLine {
    $line = & $global:DotDirRead
    if ($null -ne $line) {
        [Console]::Write("$([char]27)]633;DotDir;@KEY@;start;$($line.Replace([string][char]7,' '))$([char]7)")
    }
    # Change location after PSReadLine has echoed and recorded the user command.
    # Never run it in the old directory if the requested switch fails.
    $request = "$global:DotDirCommands.cwd"
    if ('@MODE@' -eq 'integrated' -and [IO.File]::Exists($request)) {
        try {
            $pending = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($request)) -ErrorAction Stop
            [IO.File]::Delete($request)
            if ($pending.command -cne $line) {
                throw 'DotDir command changed before submission. Please retry.'
            }
            Microsoft.PowerShell.Management\Set-Location -LiteralPath $pending.cwd -ErrorAction Stop
        } catch {
            Write-Error $_
            return ''
        }
    }
    return $line
}
function global:prompt {
    $ok = $?
    $rc = if ($ok) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { 1 }
    [Console]::Write("$([char]27)]633;DotDir;@KEY@;$rc;$($PWD.Path)$([char]7)")
    if ('@MODE@' -eq 'integrated') {
        $names = (Get-Command -ListImported -CommandType Alias,Function,Cmdlet).Name
        [IO.File]::WriteAllLines($global:DotDirCommands, [string[]](@($env:PATH) + $names))
        [Console]::Write("$([char]27)]633;DotDir;@KEY@;ready$([char]7)")
        return "$([char]27)[0m"
    }
    & $global:DotDirPrompt
}
