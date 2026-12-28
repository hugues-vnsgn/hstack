# The part that runs as the standard user.
param([string]$Git, [string]$Node, [string]$Out)

# No login. The trial only asks Claude Code for its version.
$install = Start-Process powershell.exe -PassThru -NoNewWindow `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', '"irm https://claude.ai/install.ps1 | iex"' `
    -RedirectStandardOutput "$Out\claude-install.txt" -RedirectStandardError "$Out\claude-install-errors.txt"
if (-not $install.WaitForExit(4 * 60 * 1000)) {
    taskkill /pid $install.Id /t /f
}

$arguments = 'run', '--git', $Git, '--node', $Node, '--addon', "$PSScriptRoot\pipefix.dll", '--out', "$Out\table.md"
$claude = "$env:USERPROFILE\.local\bin\claude.exe"
if (Test-Path $claude) {
    $arguments += '--claude', $claude
}
& "$PSScriptRoot\trial.exe" @arguments 2>&1 | Out-File "$Out\log.txt" -Encoding utf8
exit $LASTEXITCODE
