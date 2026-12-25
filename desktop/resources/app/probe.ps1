$ErrorActionPreference='Stop'
$src=$env:STUDIO_CANDIDATE
$studioRoot=Split-Path -Parent $src
$shortCandidate=(Split-Path -Leaf $src) -match '^\.cs-ui-[0-9a-f]{12}$' -and (Split-Path -Leaf $studioRoot) -match '^\.cs-new-[0-9a-f]{12}$'
if(!$shortCandidate -and (Split-Path -Leaf $src) -notmatch '^\.studio-stage-[0-9a-f]{16}$'){throw '验证对象必须是独立暂存目录'}
$env:CODEX_CLI_PATH=Join-Path $studioRoot 'engine\bin\codex-studio-native.exe'
$expectedNative=(Get-Content -Raw -LiteralPath (Join-Path $studioRoot 'desktop\resources\app\compact\native.sha256')).Trim()
if($expectedNative -notmatch '^[0-9a-f]{64}$' -or (Get-FileHash -LiteralPath $env:CODEX_CLI_PATH -Algorithm SHA256).Hash -ne $expectedNative){throw '原版界面专用程序校验失败'}
$profileRoot=Join-Path $env:LOCALAPPDATA ('CodexPinned-0.177.4\probe-'+[guid]::NewGuid().ToString('N'))
$env:CODEX_HOME=(New-Item -ItemType Directory -Path "$profileRoot\home" -Force).FullName
# 仅探测目录需要握手。关闭临时配置的插件同步，防止后台克隆占用待切换目录。
@('check_for_update_on_startup=false','[analytics]','enabled=false','[features]','plugins=false') | Set-Content -LiteralPath (Join-Path $env:CODEX_HOME 'config.toml') -Encoding ascii
$env:CODEX_ELECTRON_USER_DATA_PATH=(New-Item -ItemType Directory -Path "$profileRoot\ui" -Force).FullName
$env:CODEX_STUDIO_LIVE_COMPACT='1'
$env:CODEX_STUDIO_DESKTOP='1'
$env:CODEX_STUDIO_LC_HOME=(New-Item -ItemType Directory -Path (Join-Path $profileRoot 'live-compact') -Force).FullName
$env:CODEX_APP_RUNTIME_CLI_PATH=$env:CODEX_CLI_PATH
$env:CODEX_APP_SERVER_USE_LOCAL_DAEMON='0'
foreach($n in 'CODEX_THREAD_ID','CODEX_TURN_ID','CODEX_SESSION_ID','CODEX_APP_SERVER_WS_URL','CODEX_APP_TOOLS_PIPE_PATH','CODEX_INTERNAL_ORIGINATOR_OVERRIDE','CODEX_ELECTRON_RESOURCES_PATH','CODEX_ELECTRON_BUNDLED_PLUGINS_RESOURCES_PATH','CODEX_TPP_LOCAL_EXECUTOR_CLI_PATH','ELECTRON_RUN_AS_NODE','CODEX_SQLITE_HOME'){
 [Environment]::SetEnvironmentVariable($n,$null,'Process')
}
$exe=Join-Path $src 'ChatGPT.exe'
$log=Join-Path $profileRoot 'client.txt'
$ok=$false
try{
 $child=Start-Process -FilePath $exe -ArgumentList @("--user-data-dir=""$env:CODEX_ELECTRON_USER_DATA_PATH""",'--no-first-run','--start-minimized') -WorkingDirectory $src -WindowStyle Hidden -PassThru -RedirectStandardError "$profileRoot\error.txt" -RedirectStandardOutput $log
 for($i=0;$i -lt 20;$i++){
    Start-Sleep -Milliseconds 1100
    if($child.HasExited){break}
    if((Select-String -LiteralPath $log -Pattern 'appServerVersion=0\.177\.4 .*hostId=local .*state=connected' -Quiet -ErrorAction SilentlyContinue) -and (Get-CimInstance Win32_Process -Filter "Name='codex-studio-native.exe'" | Where-Object {
        $_.ExecutablePath -eq $env:CODEX_CLI_PATH -and $_.CommandLine -match '\bapp-server\b' -and
        (Get-Process -Id $_.ParentProcessId -ErrorAction SilentlyContinue).Path -eq $exe
      })){
      $ok=$true
      break
    }
 }
}finally{
 # 只跟踪本次临时目录下的窗口和由它直接启动的专用服务。
 $windows=@(Get-Process -Name ChatGPT -ErrorAction SilentlyContinue | Where-Object {$_.Path -eq $exe})
 $parents=@($windows | ForEach-Object {$_.Id})
 $ours=@()
 foreach($record in (Get-CimInstance Win32_Process -Filter "Name='codex-studio-native.exe'" -ErrorAction SilentlyContinue)){
   if($record.ParentProcessId -notin $parents -or $record.ExecutablePath -ne $env:CODEX_CLI_PATH){continue}
   $proc=Get-Process -Id $record.ProcessId -ErrorAction SilentlyContinue
   if($proc -and $proc.Path -eq $env:CODEX_CLI_PATH){
      try{$ours+=@([pscustomobject]@{Proc=$proc;Started=$proc.StartTime})}catch{}
   }
 }
 for($i=0;$i -lt 4;$i++){
    $testProcesses=Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith(($src+'\'),[StringComparison]::OrdinalIgnoreCase) }
    if(!$testProcesses){break}
    $testProcesses | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
 }
 # 等待专用服务释放候选目录与模拟数据库。正式服务即使同名也不会纳入本次检查。
 foreach($owned in $ours){
    try{
      $proc=$owned.Proc
      if(!$proc.HasExited -and !$proc.WaitForExit(8000)){
        if($proc.StartTime -eq $owned.Started -and $proc.Path -eq $env:CODEX_CLI_PATH){
          $proc.Kill()
          [void]$proc.WaitForExit(3000)
        }
      }
    }catch{if(!$owned.Proc.HasExited){$ok=$false}}
 }
 $resolved=(Resolve-Path -LiteralPath $profileRoot).Path
 $expected=[IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'CodexPinned-0.177.4'))
 if([IO.Path]::GetDirectoryName($resolved) -eq $expected -and [IO.Path]::GetFileName($resolved) -match '^probe-[a-f0-9]{32}$'){
    for($retry=0;$retry -lt 8;$retry++){
       if(!(Test-Path -LiteralPath $resolved)){break}
       if((Get-Item -LiteralPath $resolved -Force).Attributes -band [IO.FileAttributes]::ReparsePoint){break}
       Remove-Item -LiteralPath $resolved -Recurse -Force -ErrorAction SilentlyContinue
       if(!(Test-Path -LiteralPath $resolved)){break}
       Start-Sleep -Milliseconds 300
    }
 }
}
if($ok){Write-Output 'STUDIO_OK';exit 0}
exit 1
