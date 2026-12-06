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
function global:PSConsoleHostReadLine {
    $line = & $global:DotDirRead
    if ($null -ne $line) {
        [Console]::Write("$([char]27)]633;DotDir;@KEY@;start;$($line.Replace([string][char]7,' '))$([char]7)")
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
