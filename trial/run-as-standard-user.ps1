# Runs on a GitHub machine, where the job itself is an administrator. It makes a standard user and
# runs the trial as that user, because the question is what works without admin rights.
param([Parameter(Mandatory)][string]$Trial, [Parameter(Mandatory)][string]$Addon, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'

$in = 'C:\trial-in'
New-Item -ItemType Directory -Force $in, $Out | Out-Null
Copy-Item $Trial, $Addon, "$PSScriptRoot\user.ps1" $in

$name = 'hstack-trial'
$password = ConvertTo-SecureString ('aA1!' + [guid]::NewGuid()) -AsPlainText -Force
New-LocalUser -Name $name -Password $password | Out-Null
Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $name
icacls $Out /grant "${name}:(OI)(CI)M" | Out-Null

$git = (Get-Command git.exe).Source
$node = (Get-Command node.exe).Source
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
$start.Arguments = "-NoProfile -ExecutionPolicy Bypass -File $in\user.ps1 -Git `"$git`" -Node `"$node`" -Out $Out"
$start.UserName = $name
$start.Domain = $env:COMPUTERNAME
$start.Password = $password
$start.LoadUserProfile = $true
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.WorkingDirectory = $in
$process = [System.Diagnostics.Process]::Start($start)
if (-not $process.WaitForExit(18 * 60 * 1000)) {
    taskkill /pid $process.Id /t /f
    throw 'The trial took longer than 18 minutes. The table holds the rows that it finished.'
}
if ($process.ExitCode -ne 0) {
    throw "The trial ended with $($process.ExitCode)."
}
