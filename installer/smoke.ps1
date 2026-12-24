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
    $p=Start-Process -FilePath $installerPath -ArgumentList @('/S','/PORTABLE',('/D='+$destination)) -WindowStyle Hidden -WorkingDirectory $test -Wait -PassThru
    if($p.ExitCode -ne 0){throw "独立安装失败，返回 $($p.ExitCode)"}
    Assert-PortableInstall
}

function Test-StudioFiles {
    $meta=Get-Content -LiteralPath $state -Raw -Encoding utf8 | ConvertFrom-Json
    $package=Get-AppxPackage -Name OpenAI.Codex | Where-Object {$_.PackageFamilyName -eq 'OpenAI.Codex_2p2nqsd0c76g0' -and $_.Version.ToString() -eq $meta.sourceVersion -and $_.Status -eq 'Ok'} | Select-Object -First 1
    if(!$package){throw '用于核对的商店源已不可用'}
    $src=Join-Path $package.InstallLocation 'app'
    foreach($f in 'ChatGPT.exe','resources\app.asar','resources\webview.asar','resources\skydive\Skydive.exe','resources\owl-app.ini'){
        if((Get-FileHash -LiteralPath (Join-Path $src $f)).Hash -ne (Get-FileHash -LiteralPath (Join-Path $destination "app\$f")).Hash){throw "安装的本机副本与商店组件不同：$f"}
    }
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
if($Integration){
    $saved=$env:LC_RUN_ROOT
    try{
        $env:LC_RUN_ROOT=$destination
        & node.exe --no-warnings (Join-Path $root 'tests\run.cjs') --integration
        if($LASTEXITCODE -ne 0){throw '安装后模拟请求测试失败'}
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
    Write-Output '重复安装保留配置通过。'
}
Assert-PortableInstall
$userFile=Join-Path $destination '非安装器文件.txt'
[IO.File]::WriteAllText($userFile,$job)
$uninstall=(Resolve-Path -LiteralPath (Join-Path $destination 'Uninstall.exe')).Path
if((Split-Path -Parent $uninstall) -ne $expected -or (Get-Item -LiteralPath $uninstall).Attributes -band [IO.FileAttributes]::ReparsePoint){throw '不是本次验收的卸载程序'}
$un=Start-Process -FilePath $uninstall -ArgumentList '/S' -WindowStyle Hidden -WorkingDirectory $test -PassThru -Wait
if($un.ExitCode -or (Test-Path -LiteralPath $state) -or (Test-Path -LiteralPath (Join-Path $destination 'desktop\Codex Studio.exe'))){throw "卸载未完成，返回 $($un.ExitCode)"}
if([IO.File]::ReadAllText($userFile) -ne $job){throw '不属于安装器的文件未保留'}
if($registered -ne (Test-Path -LiteralPath $record)){throw '卸载改变了正式安装的注册状态'}
if((Get-FileHash -LiteralPath $installerPath -Algorithm SHA256).Hash -ne $before.Hash){throw '验收期间安装文件发生变化'}
Write-Output '安装、来源核对、连接、卸载及保留外来文件完成。'
