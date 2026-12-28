# Adds Desktop and Start menu shortcuts for the Runout.exe beside this script, then starts it.
$exe = Join-Path $PSScriptRoot 'Runout.exe'
if (-not (Test-Path $exe)) { throw "Runout.exe is not next to this script. Download it from the latest release." }
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs')) {
    $link = $shell.CreateShortcut((Join-Path $folder 'Runout.lnk'))
    $link.TargetPath = $exe
    $link.WorkingDirectory = Split-Path $exe
    $link.Description = 'Spotify listening tracker'
    $link.Save()
}
Start-Process $exe
