#Requires -Version 7
# Same-version repair exercises the real helper without publishing a test build.
param([string]$Exe='target/release/ptools.exe')
$ErrorActionPreference='Stop'
$target=Join-Path (Split-Path -Parent $PSScriptRoot) ('artifacts/renamed-'+[guid]::NewGuid().ToString('N'))
$work=Join-Path $target '.ptools/update-1-1'
$data=Join-Path $target 'isolated data'
$name='ptools (1).exe'
$installed=Join-Path $target $name
$neighbor=Join-Path $target 'ptools.exe'
$helper=Join-Path $work 'update-helper.exe'
New-Item -ItemType Directory -Path $data,"$work/new" | Out-Null
Copy-Item -LiteralPath $Exe -Destination $installed
Copy-Item -LiteralPath $Exe -Destination $helper
Copy-Item -LiteralPath $Exe -Destination "$work/new/ptools.exe"
Set-Content -LiteralPath $neighbor -Value 'unrelated neighbor'
$guard=(Get-FileHash -LiteralPath $neighbor).Hash
$digest=(Get-FileHash -LiteralPath $installed).Hash.ToLowerInvariant()
@{auto_update_check=$false;hotkey='Ctrl+Alt+Shift+F10';update_lan_api='http://localhost/disabled'} |
    ConvertTo-Json | Set-Content -LiteralPath "$data/settings.json" -Encoding utf8NoBOM
$version=(& $installed --help | Out-String).Split(' ')[1]
if ($version -notmatch '^\d+\.\d+\.\d+$'){throw 'Version check failed'}
$plan=Join-Path $work 'plan.json'
@{parent=0;executable=$name;target="\\?\$target";version=$version;files=@('ptools.exe');data=$data;digest=$digest;repair=$true} |
    ConvertTo-Json | Set-Content -LiteralPath $plan -Encoding utf8NoBOM
Write-Output $target
$process=Start-Process -FilePath $helper -ArgumentList @('--apply-update',('"'+$plan+'"')) -PassThru -WindowStyle Hidden
try {
    if(!$process.WaitForExit(55000)){throw 'Update helper timed out'}
    $result=Get-Content -LiteralPath "$data/last-update.txt" -Raw
    if($process.ExitCode -ne 0 -or $result -ne "已修复到 $version"){throw "Repair failed $result"}
    if((Get-FileHash -LiteralPath $neighbor).Hash -ne $guard){throw 'Unrelated neighbor was modified'}
    if((Get-FileHash -LiteralPath $installed).Hash.ToLowerInvariant() -ne $digest){throw 'Unexpected host digest'}
    if(!(Test-Path -LiteralPath "$work/old/ptools.exe")){throw 'Backup is missing'}
    if(!(Get-Process -Name 'ptools (1)' -ErrorAction SilentlyContinue | Where-Object Path -eq $installed)){throw 'Renamed program was not restarted'}
    Write-Output "Verified renamed executable, adjacent file and startup acknowledgement for $version"
} finally {
    if(!$process.HasExited -and $process.Path -eq $helper){$process.Kill();$process.WaitForExit()}
    Get-Process -Name 'ptools (1)' -ErrorAction SilentlyContinue | Where-Object Path -eq $installed | ForEach-Object {
        $_.Kill()
        $_.WaitForExit()
    }
}
