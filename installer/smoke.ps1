# 真实 Windows 安装验收。只使用随机创建的便携测试目录，不能对已有安装运行卸载命令。
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][string]$Installer,
    [switch]$Integration,
    [switch]$Upgrade,
    [string]$Scratch
)
$ErrorActionPreference='Stop'
$installerPath=(Resolve-Path -LiteralPath $Installer).Path
$root=Split-Path -Parent $PSScriptRoot
$version=(Get-Content -LiteralPath (Join-Path $root 'desktop\resources\app\package.json') -Raw -Encoding UTF8 | ConvertFrom-Json).version
if((Split-Path -Leaf $installerPath) -cne "Codex-Studio-Setup-$version-x64.exe"){throw '安装器版本或名称与源码不符。'}
if(!$IsWindows -or ![Environment]::Is64BitProcess){throw '需要 Windows x64 与 PowerShell 7'}
if(!$Scratch){$Scratch=[IO.Path]::GetTempPath()}
$base=(Resolve-Path -LiteralPath $Scratch).Path
if((Get-Item -LiteralPath $base).Attributes -band [IO.FileAttributes]::ReparsePoint){throw '临时父目录不能是链接'}
$job='Studio-试装-'+[Guid]::NewGuid().ToString('N').Substring(0,12)
$test=(New-Item -ItemType Directory -Path (Join-Path $base $job)).FullName
$destination=Join-Path $test 'Codex Studio'
$state=Join-Path $destination '.codex-studio-install.json'
$before=Get-FileHash -LiteralPath $installerPath -Algorithm SHA256
$expected=[IO.Path]::Combine($base,$job,'Codex Studio')
$record='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexStudio01774'
$registered=Test-Path -LiteralPath $record
# 使用完全独立的用户和本地数据路径，升级验收不得把真实聊天复制到试装目录。
$testHome=(New-Item -ItemType Directory -Path (Join-Path $test 'user\.codex') -Force).FullName
$testLocal=(New-Item -ItemType Directory -Path (Join-Path $test 'user\Local') -Force).FullName
Set-Content -LiteralPath (Join-Path $testHome 'config.toml') -Value '# 独立试装快照' -Encoding utf8NoBOM
$isolated=@{CODEX_HOME=$testHome;CODEX_SQLITE_HOME=$testHome;LOCALAPPDATA=$testLocal}

function Assert-PortableInstall {
    if(!(Test-Path -LiteralPath $state -PathType Leaf)){throw '缺少安装清单'}
    $meta=Get-Content -LiteralPath $state -Raw -Encoding utf8 | ConvertFrom-Json
    $actual=(Resolve-Path -LiteralPath $destination).Path
    if($actual -ne $expected -or $meta.root -ne $expected -or !$meta.portable -or $meta.product -ne 'CodexStudio.Windows.x64.01774' -or $meta.version -cne $version){throw '安装目录或清单身份不符合预期'}
    $target=Get-Item -LiteralPath $actual
    if($target.Parent.Name -ne $job -or $target.Parent.Parent.FullName -ne $base -or ($target.Attributes -band [IO.FileAttributes]::ReparsePoint) -or ($target.Parent.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw '测试目录发生变化'}
    if($registered -ne (Test-Path -LiteralPath $record)){throw '便携安装不应改变注册状态'}
    Write-Output "便携测试目录已确认。界面 $($meta.sourceVersion)，版本 $($meta.version)，共 $($meta.files.Count) 项。"
}

function Invoke-PortableInstall {
    $p=Start-Process -FilePath $installerPath -ArgumentList @('/S','/PORTABLE',('/D='+$destination)) -WindowStyle Hidden -Environment $isolated -WorkingDirectory $test -Wait -PassThru
    if($p.ExitCode -ne 0){throw "独立安装失败，返回 $($p.ExitCode)"}
    Assert-PortableInstall
}

function Test-StudioFiles {
    $meta=Get-Content -LiteralPath $state -Raw -Encoding utf8 | ConvertFrom-Json
    $receipt=Get-Content -LiteralPath (Join-Path $destination 'app\studio-version.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $msix=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'CodexPinned-0.177.4\official-source\ChatGPT-x64.msix'
    if($receipt.source -ne 'official-msix-x64' -or $meta.source -ne $receipt.source -or $meta.sourceVersion -ne $receipt.version -or $meta.sourceSha256 -ne $receipt.sha256){throw '未确认官方直链原包来源'}
    $signature=Get-AuthenticodeSignature -LiteralPath $msix
    if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -ne 'CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B'){throw '官方 MSIX 签名无效'}
    if((Get-FileHash -LiteralPath $msix -Algorithm SHA256).Hash -ne $receipt.sha256){throw '缓存与已安装的 MSIX 摘要不同'}
    $zip=[IO.Compression.ZipFile]::OpenRead($msix)
    try{
        foreach($f in 'ChatGPT.exe','resources/app.asar','resources/webview.asar','resources/skydive/Skydive.exe','resources/owl-app.ini'){
            $entry=$zip.GetEntry("app/$f")
            if(!$entry){throw "官方原包缺少 $f"}
            $stream=$entry.Open()
            try{$sha=(Get-FileHash -InputStream $stream -Algorithm SHA256).Hash}finally{$stream.Dispose()}
            if($sha -ne (Get-FileHash -LiteralPath (Join-Path $destination "app\$f")).Hash){throw "界面文件与官方直链原包不同：$f"}
        }
    }finally{$zip.Dispose()}
    Write-Output "OpenAI 官方直链原包签名、SHA-256 和窗口组件独立核对通过：$($receipt.version)。"
    $ui=Join-Path $destination 'desktop\resources\app'
    $pins=Get-Content -LiteralPath (Join-Path $ui 'pin.json') -Raw | ConvertFrom-Json -AsHashtable
    foreach($kv in $pins.files.GetEnumerator()){
        if((Get-FileHash -LiteralPath (Join-Path $destination "engine\$($kv.Key)")).Hash -ne $kv.Value){throw "固定文件错误：$($kv.Key)"}
    }
    foreach($kv in $pins.pins.GetEnumerator()){
        if((Get-FileHash -LiteralPath (Join-Path $destination "app\resources\$($kv.Key)")).Hash -ne $kv.Value.sha){throw "界面引擎覆盖不正确：$($kv.Key)"}
    }
    foreach($pair in @(@('codex-studio-native','native'),@('codex-studio-app-server','server'))){
        $bin=Join-Path $destination "engine\bin\$($pair[0]).exe"
        $sha=Get-Content -LiteralPath (Join-Path $ui "compact\$($pair[1]).sha256") -Raw
        if((Get-FileHash -LiteralPath $bin).Hash -ne $sha.Trim()){throw '专用服务摘要不符'}
    }
    $shell=New-Object -ComObject WScript.Shell
    foreach($pair in @(@('Codex Studio','--official'),@('自制界面（备用）','--custom'),@('Skydive','--skydive'))){
        $link=$shell.CreateShortcut((Join-Path $destination ($pair[0]+'.lnk')))
        if($link.TargetPath -ne (Join-Path $destination 'desktop\Codex Studio.exe') -or $link.Arguments -ne $pair[1]){throw '快捷方式不指向此测试副本'}
    }
    Write-Output "界面来源、$($pins.files.Count) 个固定文件、$($pins.pins.Count) 个覆盖项、两个服务和三个入口均通过。"
}

Write-Output "准备验证 $($before.Hash)，临时目录 $test"
if(Test-Path -LiteralPath $destination){throw '临时目标已存在'}
Invoke-PortableInstall
Test-StudioFiles
$settings=Join-Path $destination 'live-compact.json'
$initial=Get-Content -LiteralPath $settings -Raw | ConvertFrom-Json
if($initial.checkStudioUpdates -isnot [bool] -or !$initial.checkStudioUpdates){throw '全新安装未默认开启 GitHub 更新提示'}
Write-Output '全新安装已默认开启 GitHub 更新提示。'
if($initial.autoProbe -isnot [bool] -or $initial.autoProbe -or $initial.routeMonitor -ne $true -or $initial.routeIntervalMinutes -ne 15){throw '默认路由检查不符合预期'}
Write-Output '默认仅启用每 15 分钟本机核对，订阅抽测关闭。'
if($initial.dynamicBudget -ne $true -or $initial.quotaFloor -ne 10 -or $initial.idleTrim -ne $false -or $initial.reduceIdleMemory -ne $true){throw '校准、配额或旧工具整理的默认值不匹配'}
Write-Output '动态校准默认打开，额度保护线 10%，长间隔重写默认关闭。'
if($Integration){
    $saved=$env:LC_RUN_ROOT
    try{
        $env:LC_RUN_ROOT=$destination
        & (Join-Path $root 'tests\installer-cache.ps1')
        if(!$?){throw '安装器缓存占用与失败处理回归未通过'}
        & node.exe --no-warnings (Join-Path $root 'tests\run.cjs') --integration
        if($LASTEXITCODE -ne 0){throw '安装后模拟请求测试失败'}
        & node.exe --no-warnings (Join-Path $root 'tests\usage-coverage.cjs')
        if($LASTEXITCODE -ne 0){throw '发行包的双来源用量检查失败'}
        & node.exe --no-warnings (Join-Path $root 'tests\studio-test.cjs')
        if($LASTEXITCODE -ne 0){throw '应用中的维护与设置校验未通过'}
        foreach($testName in 'launch-test','history-index-test','route-state','cache-health','quota-guard','memory-governor'){
            & node.exe --no-warnings (Join-Path $root ("tests\"+$testName+'.cjs'))
            if($LASTEXITCODE -ne 0){throw "安装版专项未通过：$testName"}
        }
        # 临时便携安装使用自有设置。逐项关闭开关后，必须恢复原始设置再检查升级。
        Assert-PortableInstall
        $priorOptions=[IO.File]::ReadAllBytes($settings)
        try{
            $initial.dynamicBudget=$false
            $initial | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
            & node.exe --no-warnings (Join-Path $root 'tests\flow.cjs') --no-budget --delta
            if($LASTEXITCODE -ne 0){throw '停用动态校准失败'}
            $initial.dynamicBudget=$true
            $initial.routeMonitor=$false
            $initial | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
            & node.exe --no-warnings (Join-Path $root 'tests\flow.cjs') --no-route
            if($LASTEXITCODE -ne 0){throw '关闭路由观测后仍写入了路由字段或影响其他诊断'}
            $initial.routeMonitor=$true
            $initial.cacheDiagnostics=$false
            $initial | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
            & node.exe --no-warnings (Join-Path $root 'tests\flow.cjs') --no-diagnostics
            if($LASTEXITCODE -ne 0){throw '关闭诊断仍写入了请求指纹'}
            $initial.usageStats=$false
            $initial | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
            & node.exe --no-warnings (Join-Path $root 'tests\flow.cjs') --no-stats
            if($LASTEXITCODE -ne 0){throw '关闭用量统计仍有统计写入'}
        }finally{[IO.File]::WriteAllBytes($settings,$priorOptions)}
        if($Upgrade){
            & node.exe --no-warnings (Join-Path $root 'tests\official-update-test.cjs')
            if($LASTEXITCODE -ne 0){throw '原包更新和回退验收失败'}
        }
    }finally{$env:LC_RUN_ROOT=$saved}
}
if($Upgrade){
    $cfg=Get-Content -LiteralPath $settings -Raw | ConvertFrom-Json
    $cfg.usageRetentionDays=31
    $cfg.autoUpdate=$false
    $cfg.checkStudioUpdates=$false
    $cfg | ConvertTo-Json -Depth 14 | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
    Invoke-PortableInstall
    Test-StudioFiles
    $after=Get-Content -LiteralPath $settings -Raw | ConvertFrom-Json
    if($after.usageRetentionDays -ne 31 -or $after.autoUpdate -or $after.checkStudioUpdates -isnot [bool] -or $after.checkStudioUpdates){throw '升级未保留配置'}
    $backup=Join-Path $test '.studio-user-backups'
    if(@(Get-ChildItem -LiteralPath $backup -File -Filter '*.snapshot').Count -ne 1){throw '升级前未生成一致性快照'}
    foreach($name in 'StudioRollback.exe','查看今日用量.cmd','接续任务.cmd','更新和备份.cmd'){
       if(Test-Path -LiteralPath (Join-Path $destination $name)){throw "仍然有独立入口 $name"}
    }
    foreach($name in 'desktop\resources\app\StudioRollback.exe','desktop\resources\app\StudioMemory.exe','desktop\resources\app\studio\server.cjs','desktop\resources\app\studio\registry\plugins\codex-studio\.mcp.json'){
       if(!(Test-Path -LiteralPath (Join-Path $destination $name) -PathType Leaf)){throw "缺少程序组件 $name"}
    }
    Write-Output '升级前增量备份和本机入口核验通过。'
    Write-Output '重复安装保留配置通过。'
}
Assert-PortableInstall
$userFile=Join-Path $destination '非安装器文件.txt'
[IO.File]::WriteAllText($userFile,$job)
$uninstall=(Resolve-Path -LiteralPath (Join-Path $destination 'Uninstall.exe')).Path
if((Split-Path -Parent $uninstall) -ne $expected -or (Get-Item -LiteralPath $uninstall).Attributes -band [IO.FileAttributes]::ReparsePoint){throw '不是本次验收的卸载程序'}
$un=Start-Process -FilePath $uninstall -ArgumentList '/S' -WindowStyle Hidden -Environment $isolated -WorkingDirectory $test -PassThru -Wait
if($un.ExitCode -or (Test-Path -LiteralPath $state) -or (Test-Path -LiteralPath (Join-Path $destination 'desktop\Codex Studio.exe'))){throw "卸载未完成，返回 $($un.ExitCode)"}
if([IO.File]::ReadAllText($userFile) -ne $job){throw '不属于安装器的文件未保留'}
if($registered -ne (Test-Path -LiteralPath $record)){throw '卸载改变了正式安装的注册状态'}
if((Get-FileHash -LiteralPath $installerPath -Algorithm SHA256).Hash -ne $before.Hash){throw '验收期间安装文件发生变化'}
Write-Output '安装、来源核对、连接、卸载及保留外来文件完成。'
