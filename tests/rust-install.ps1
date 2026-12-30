# c26 安装与回退验收。仅向新建的便携测试目录安装，不接受已有用户安装目录。
# smoke 保留可测的独立副本；cleanup 只运行同一份已核验的测试卸载器。
[CmdletBinding()]
param(
    [ValidateSet('smoke','rollback','cleanup')][string]$Mode='smoke',
    [string]$Installer,
    [Parameter(Mandatory=$true)][string]$Scratch,
    [string]$Previous,
    [string]$TrialRoot,
    [string]$OfficialSource,
    [switch]$ReuseHostBuild,
    [switch]$ExerciseExit
)
$ErrorActionPreference='Stop'
if($ExerciseExit -and $Mode -ne 'rollback'){throw '退出更新用例只能在跨版本隔离试装中运行。'}
if(!$IsWindows -or ![Environment]::Is64BitProcess -or $PSVersionTable.PSVersion -lt [Version]'7.4'){
    throw '验收需要 Windows x64 和 PowerShell 7.4 或更新版本。'
}
$repo=Split-Path -Parent $PSScriptRoot
$base=(Resolve-Path -LiteralPath $Scratch).Path.TrimEnd('\')
$version=(Get-Content -LiteralPath "$repo\desktop\resources\app\package.json" -Encoding utf8 -Raw|ConvertFrom-Json).version
if($version -cnotmatch '^0\.177\.4-c[1-9]\d{0,4}$'){throw '无法识别源码版本。'}
if($base -notmatch '^[A-Za-z]:\\' -or $base -match '(?i)(^|\\)(\.codex|Codex Studio)(\\|$)' -or $base.Length -lt 5){
    throw '临时父目录无效。请使用单独的普通本地工作区。'
}
$registry='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexStudio01774'
$registered=Test-Path -LiteralPath $registry
$appModules='desktop\resources\app'
$recordName='.codex-studio-install.json'
$pluginFile='desktop\resources\app\studio\registry\plugins\codex-studio\.mcp.json'
function Confirm-RustPlainPath([string]$Location){
    $item=Get-Item -LiteralPath $Location -Force
    $name=$item.FullName
    while($item){
        if($item.Attributes -band [IO.FileAttributes]::ReparsePoint){throw '试验目录与文件不得使用重解析点。'}
        if($item.PSIsContainer){$item=$item.Parent}else{$item=$item.Directory}
    }
    if((Resolve-Path -LiteralPath $Location).Path -ne $name){throw '试验路径核对失败。'}
}
function Get-RustHash([string]$File){
    Confirm-RustPlainPath $File
    return (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()
}
Confirm-RustPlainPath $base
# 仅在维护者明确选择且临时试装与宿主构建同属本轮时共享依赖。
# 不把环境变量里的任意 target 当作可信程序目录，也不修改或清空已有缓存。
function Get-RustTrialBuildTarget {
    if($Mode -ne 'rollback'){throw '仅跨版本试装可复用本轮宿主编译目录。'}
    $slot=Split-Path -Parent $base
    $label=Split-Path -Leaf $slot
    $build=Join-Path $repo 'build'
    $tag=$version.Split('-')[-1]
    if((Split-Path -Parent $slot) -cne $build -or $label -cnotmatch "^$tag-[0-9a-f]{8}$" -or
        (Split-Path -Leaf $base) -cnotmatch '^i-[a-z][a-z0-9-]{1,18}$'){
        throw '[ReuseHostBuild] 试装与宿主编译必须位于同一个本轮项目工作目录。'
    }
    $stamp=Join-Path $slot '.owner'
    $folder=Join-Path $slot 'host'
    Confirm-RustPlainPath $stamp
    $item=Get-Item -LiteralPath $stamp -Force
    if($item.PSIsContainer -or $item.LinkType -or $item.Length -ne 32){throw '构建批次标记无效。'}
    $id=[IO.File]::ReadAllText($stamp)
    if($id -cnotmatch '^[a-f0-9]{32}$' -or $label -cne "$tag-$($id.Substring(0,8))" -or
        $env:CARGO_TARGET_DIR -cne $folder){throw '构建目录与当前工作批次不匹配。'}
    foreach($entry in 'release\deps','release\StudioSetup.exe','.rustc_info.json'){
        Confirm-RustPlainPath (Join-Path $folder $entry)
    }
    if($env:CARGO_ENCODED_RUSTFLAGS){
        foreach($flag in $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31)){
            if(!$flag.StartsWith('--remap-path-prefix=',[StringComparison]::Ordinal)){throw '宿主复用只允许本机路径映射参数。'}
        }
    }
    return $folder
}
if($ReuseHostBuild){$validatedTarget=Get-RustTrialBuildTarget}
if($Mode -ne 'cleanup'){
    if(!$Installer -or $TrialRoot){throw '只有 cleanup 模式可指定现有的验证目录。'}
    $setup=(Resolve-Path -LiteralPath $Installer).Path
    if((Split-Path -Leaf $setup) -cne "Codex-Studio-Setup-$version-x64.exe"){throw '安装器名称和当前源码版本不符。'}
    $digest=Get-RustHash $setup
    if((Get-Item -LiteralPath $setup).Length -ge 1GB){throw '安装包必须小于 1 GiB。'}
    $sums=Join-Path (Split-Path -Parent $setup) 'SHA256SUMS.txt'
    if(Test-Path -LiteralPath $sums){
        if((Get-Content -LiteralPath $sums -Encoding ascii -Raw).Trim() -cne "$digest  $(Split-Path -Leaf $setup)"){
            throw '安装器与同目录的摘要不符。'
        }
    }
    if($Mode -eq 'rollback'){
        if(!$Previous){throw '回退验收需要指定已核验的旧版。'}
        $previousFile=(Resolve-Path -LiteralPath $Previous).Path
        if((Split-Path -Leaf $previousFile) -cnotmatch '^Codex-Studio-Setup-(0\.177\.4-c(?:[6789]|1[0-8]|2[0-5]))-x64\.exe$'){
            throw '只接受 c6 至 c18、c20 至 c25 的已核验安装器。'
        }
        $previousVersion=$Matches[1]
        $previousDigest=if($previousVersion -eq '0.177.4-c25'){
            '4600caedeaf0ab29583c3c6146b1a7a8cdd5cf028b1e3e6c12a7907900792130'
        }elseif($previousVersion -eq '0.177.4-c24'){
            'f56fd77e314bbffc0e78d1e5b4c66e38bb7a2d452c06d2b2132b0b1a31ce3141'
        }elseif($previousVersion -eq '0.177.4-c23'){
            '0184fd219495b2f436f73cc966cce1b1e21fdba1af2f09a75f2ddc4e2ba2cd7a'
        }elseif($previousVersion -eq '0.177.4-c22'){
            '4d6f850c52b2f519105b14da49220d3b9897d1755de18e6cbc2d028acc31ca2b'
        }elseif($previousVersion -eq '0.177.4-c21'){
            'fdf9709e9567143c38f5beadaca42da932e7c7f02a63b79e44e756b5451f30b0'
        }elseif($previousVersion -eq '0.177.4-c20'){
            'f2eca2fa701be296af18542b8a6793fc11d99b3f12b57acd00c42251a38cf1ea'
        }elseif($previousVersion -eq '0.177.4-c18'){
            '8a4735d1ff725f6abd0549abeb35f393386eed0d7a65cc2fd94bbef3b2443b28'
        }elseif($previousVersion -eq '0.177.4-c17'){
            'eb806035becd88df0bef7b2ad42408c07ef44e033eb245b1d912588821df34f1'
        }elseif($previousVersion -eq '0.177.4-c16'){
            '5dd3166c87abff0344ecafc820d441d5c3c662f25ea09f036065855c8ae9aa1d'
        }elseif($previousVersion -eq '0.177.4-c15'){
            '77e020b963e2367201e0e408b42828fcc63e2309180780fecfa54ad7beb50697'
        }elseif($previousVersion -eq '0.177.4-c14'){
            '743132c6882d026db69f20e7d2572087b3462007618d3768edd08cdd1048d686'
        }elseif($previousVersion -eq '0.177.4-c13'){
            'dcb87b8a28a624a5095b1dfa0eb183c3d361ee99a4b9766533fe6485e2a2a00c'
        }elseif($previousVersion -eq '0.177.4-c12'){
            '8bec1bf08a5beb9689afec022924497855c6cf18a8419001b8b773803dfb8ea7'
        }elseif($previousVersion -eq '0.177.4-c11'){
            '9e2f9d05241770953e68e50a2b9ba3f980fecc676e9fd110bd3bfbfa6ec1522e'
        }elseif($previousVersion -eq '0.177.4-c10'){
            'b03913a4b26b153aab1763bc9d7c93d4be2de2dab74d20354bb4ab6d522b2193'
        }elseif($previousVersion -eq '0.177.4-c9'){
            '6b817ead59fd264c0ede2a986b1a2d4f526326813e10e9bc5194e1471cae65be'
        }elseif($previousVersion -eq '0.177.4-c8'){
            'ef4d7a2525c3fd298c26dc9f697ef85c01402a9f04c92d475b21fcba51c51077'
        }elseif($previousVersion -eq '0.177.4-c7'){
            '4fa9182625c83d10520ddf002b21ab388a4c7940a347e9455e1f9cbcba0bcc81'
        }else{
            'eb5ac2f473f29d5c385c76d00e4e78b136e4b92ec05844fd4ffc0f06f40dd664'
        }
        if((Get-RustHash $previousFile) -cne $previousDigest){throw '旧版安装器的摘要不一致。'}
    }
    $name='rolltest-'+[guid]::NewGuid().ToString('N').Substring(0,12)
    $trial=(New-Item -ItemType Directory -Path (Join-Path $base $name)).FullName
    $destination=Join-Path $trial 'Codex Studio'
    Set-Content -LiteralPath "$trial\trial-only.txt" -Value $name -Encoding utf8NoBOM -NoNewline
}else{
    if(!$TrialRoot){throw '请指定本次验收创建的 TrialRoot。'}
    $destination=(Resolve-Path -LiteralPath $TrialRoot).Path.TrimEnd('\')
    $trial=Split-Path -Parent $destination
    $name=Split-Path -Leaf $trial
}

function Confirm-RustTrialScope {
    if($name -cnotmatch '^rolltest-[0-9a-f]{12}$' -or $trial -ne (Join-Path $base $name) -or
        $destination -ne (Join-Path $trial 'Codex Studio') -or $trial -eq $base){
        throw '验收目标超出本次工作区。'
    }
    Confirm-RustPlainPath "$trial\trial-only.txt"
    if((Get-Content -LiteralPath "$trial\trial-only.txt" -Raw -Encoding utf8).Trim() -cne $name){throw '验收标记与随机目录不匹配。'}
    if(Test-Path -LiteralPath $destination){Confirm-RustPlainPath $destination}
    if($registered -ne (Test-Path -LiteralPath $registry)){throw '独立安装不应改变系统注册状态。'}
}
Confirm-RustTrialScope
$marker=Join-Path $destination $recordName
$settings=Join-Path $destination 'live-compact.json'
$profile=Join-Path $trial 'isolated-user'
$chat=Join-Path $profile 'home'
# c6/c7 通过 Windows 特殊目录查找缓存，c8 起用 LOCALAPPDATA。
# 旧版覆盖样本将两种寻址指向同一隔离目录，避免重复下载整个官方包。
$local=if($Mode -eq 'rollback'){Join-Path $profile 'AppData\Local'}else{Join-Path $profile 'Local'}
$temp=Join-Path $profile 'Temp'
$roaming=Join-Path $profile 'Roaming'
$localSource=Join-Path $local 'CodexPinned-0.177.4\official-source'
$sourcePackage=Join-Path $localSource 'ChatGPT-x64.msix'
# 仅认本轮从已保留原件复制的缓存。下载换版、另一个进程在用或身份不明时不删。
function Remove-TrialPackageCopy {
    if(!$copiedSeed -or !(Test-Path -LiteralPath $sourcePackage -PathType Leaf)){return}
    Confirm-RustTrialScope
    $expected=Join-Path $trial $(if($Mode -eq 'rollback'){
        'isolated-user\AppData\Local\CodexPinned-0.177.4\official-source\ChatGPT-x64.msix'
    }else{
        'isolated-user\Local\CodexPinned-0.177.4\official-source\ChatGPT-x64.msix'
    })
    if($sourcePackage -cne $expected -or $copiedSeed.path -eq $expected){throw '试验原包的归属不一致。'}
    Confirm-RustPlainPath $copiedSeed.path
    Confirm-RustPlainPath $expected
    $item=Get-Item -LiteralPath $expected -Force
    if($item.LinkType -or $item.CreationTimeUtc.Ticks -ne $copiedSeed.created -or
        $item.Length -ne $copiedSeed.bytes -or $item.LastWriteTimeUtc.Ticks -ne $copiedSeed.modified){
        Write-Warning "试验缓存已更新，保留供核实：$expected"
        return
    }
    $sourceHandle=[IO.File]::Open($copiedSeed.path,'Open','Read','Read')
    try{
        $sourceHash=(Get-FileHash -InputStream $sourceHandle -Algorithm SHA256).Hash.ToLowerInvariant()
        $candidate=[IO.File]::Open($expected,'Open','Read','None')
        try{$copyHash=(Get-FileHash -InputStream $candidate -Algorithm SHA256).Hash.ToLowerInvariant()}finally{$candidate.Dispose()}
        if($sourceHash -cne $copiedSeed.sha -or $copyHash -cne $sourceHash){
            Write-Warning "原件或副本内容已变化，保留供核实：$expected"
            return
        }
        Confirm-RustPlainPath $expected
        Remove-Item -LiteralPath $expected -ErrorAction Stop
        Write-Output "已回收本轮已验证的原包副本：$($copiedSeed.bytes) 字节。"
    }finally{$sourceHandle.Dispose()}
}
$copiedSeed=$null
try {
if($Mode -ne 'cleanup'){
    if(Test-Path -LiteralPath $destination){throw '目标已经存在，未安装。'}
    # 系统目录 API 会在独立 USERPROFILE 下解析标准子目录，即使子进程覆盖了环境变量。
    New-Item -ItemType Directory -Path $chat,$temp,$roaming,$localSource,"$profile\AppData\Local","$profile\AppData\Roaming" -Force|Out-Null
    Set-Content -LiteralPath "$chat\config.toml" -Encoding utf8NoBOM -Value '# 隔离测试配置，保留本行'
    # 可显式提供隔离缓存；不借用日常安装目录。安装仍须联网核对和本机验签。
    if($OfficialSource){
        $seed=(Resolve-Path -LiteralPath $OfficialSource).Path
        Confirm-RustPlainPath $seed
        if(!(Test-Path -LiteralPath "$seed\ChatGPT-x64.msix" -PathType Leaf)){throw '独立官方组件缓存缺少原包。'}
        foreach($leaf in @('ChatGPT-x64.msix','latest.json')){
            $path=Join-Path $seed $leaf
            if(Test-Path -LiteralPath $path -PathType Leaf){
                Confirm-RustPlainPath $path
                $copy=Join-Path $localSource $leaf
                Confirm-RustPlainPath $localSource
                if($leaf -eq 'ChatGPT-x64.msix'){$sourceHash=Get-RustHash $path}
                [IO.File]::Copy($path,$copy,$false)
                if($leaf -eq 'ChatGPT-x64.msix'){
                    $item=Get-Item -LiteralPath $copy -Force
                    $copiedSeed=@{path=$path;sha=$sourceHash;bytes=$item.Length
                        created=$item.CreationTimeUtc.Ticks;modified=$item.LastWriteTimeUtc.Ticks}
                }
            }
        }
    }
    Write-Output "安装器 SHA-256 $digest"
    Write-Output "TrialRoot=$destination"
}
foreach($file in @($chat,$temp,$local,$roaming,"$chat\config.toml")){Confirm-RustPlainPath $file}
$originalConfig=Get-RustHash "$chat\config.toml"
$envTrial=@{
    USERPROFILE=$profile
    LOCALAPPDATA=$local
    APPDATA=$roaming
    TEMP=$temp
    TMP=$temp
    CODEX_HOME=$chat
    CODEX_SQLITE_HOME=$chat
    CODEX_APP_SERVER_USE_LOCAL_DAEMON='0'
}
foreach($key in [Environment]::GetEnvironmentVariables().Keys){
    if($key -match '^(CODEX_|OPENAI_|CHATGPT_|NODE_|ELECTRON_|GITHUB_TOKEN|GH_TOKEN)' -and !$envTrial.ContainsKey($key)){$envTrial[$key]=$null}
}
function Confirm-RustInstall([string]$ExpectedVersion){
    Confirm-RustTrialScope
    Confirm-RustPlainPath $marker
    $info=Get-Content -LiteralPath $marker -Raw -Encoding utf8 |ConvertFrom-Json
    if($info.root -ne $destination -or $info.version -cne $ExpectedVersion -or $info.portable -ne $true -or
        $info.product -cne 'CodexStudio.Windows.x64.01774' -or $info.files -notcontains 'Uninstall.exe' -or
        $info.files -notcontains 'desktop\Codex Studio.exe'){throw '验收清单与目标不匹配。'}
    Confirm-RustPlainPath $settings
    if((Get-Content -LiteralPath "$destination\$appModules\package.json" -Raw -Encoding utf8|ConvertFrom-Json).version -cne $ExpectedVersion){
        throw '启动器与安装记录版本不一致。'
    }
    if($originalConfig -ne (Get-RustHash "$chat\config.toml")){throw '隔离配置在试装期间被改动。'}
    return $info
}
function Invoke-RustTrialProcess([string]$Executable,[string[]]$ProcessArguments,[string]$Tag){
    if($Tag -cnotmatch '^[a-z0-9.-]{1,50}$'){throw '测试阶段名称无效。'}
    Confirm-RustTrialScope
    Confirm-RustPlainPath $Executable
    $prefix=Join-Path $trial ($Tag+'-'+[guid]::NewGuid().ToString('N').Substring(0,8))
    $stdout=$prefix+'.out.log'
    $stderr=$prefix+'.err.log'
    if((Test-Path -LiteralPath $stdout) -or (Test-Path -LiteralPath $stderr)){throw '本次日志文件已存在，拒绝覆盖。'}
    $processEnv=$envTrial
    # 旧安装器不支持长路径下的 Chromium 临时资料。仅搭建旧版基线时传入同一目录的系统短名。
    # 新版安装、交互升级与回退仍使用原长路径，不能用试验脚本替新版绕开长路径验收。
    if($Mode -eq 'rollback' -and $previousVersion -notin '0.177.4-c22','0.177.4-c23','0.177.4-c24','0.177.4-c25' -and $Tag -ceq "install-$previousVersion" -and $local.Length+59 -gt 185){
        Confirm-RustPlainPath $local
        $aliasPath=(New-Object -ComObject Scripting.FileSystemObject).GetFolder($local).ShortPath
        if($aliasPath -and $aliasPath.Length -lt $local.Length){
            $actual=Get-Item -LiteralPath $aliasPath -Force
            if(!$actual.PSIsContainer -or $actual.FullName -cne $local){throw '旧安装器隔离目录的短名与原始位置不一致。'}
            Confirm-RustPlainPath $actual.FullName
            $processEnv=$envTrial.Clone()
            $processEnv.LOCALAPPDATA=$aliasPath
            Write-Host "仅旧安装器使用已核实的同目录短名：$($local.Length) → $($aliasPath.Length) 个字符。"
        }
    }
    $p=Start-Process -FilePath $Executable -ArgumentList $ProcessArguments -WindowStyle Hidden -WorkingDirectory $trial -Environment $processEnv -Wait -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    Write-Host "[$Tag] 退出码 $($p.ExitCode)，日志：$stdout 、$stderr"
    foreach($entry in @(@('标准输出',$stdout),@('标准错误',$stderr))){
        Confirm-RustPlainPath $entry[1]
        $line=(Get-Content -LiteralPath $entry[1] -Encoding utf8 -TotalCount 8) -join ' '
        if($line){
            $line=$line.Replace($trial,'[试装目录]').Replace($env:USERPROFILE,'[本机用户目录]') -replace '[\x00-\x1F\x7F]',' '
            Write-Host "[$Tag] $($entry[0])：$($line.Substring(0,[Math]::Min(650,$line.Length)))"
        }
    }
    return $p
}
function Install-IsolatedStudio([string]$Executable,[string]$ExpectedVersion){
    Confirm-RustTrialScope
    $p=Invoke-RustTrialProcess $Executable @('/S','/PORTABLE',('/D='+$destination)) "install-$ExpectedVersion"
    if($p.ExitCode){throw "试装 $ExpectedVersion 未通过，返回码 $($p.ExitCode)。"}
    $info=Confirm-RustInstall $ExpectedVersion
    Write-Output "便携试装通过 $ExpectedVersion，界面 $($info.sourceVersion)，共 $($info.files.Count) 项。"
}
function Test-RustInstalledComponents {
    $info=Confirm-RustInstall $version
    if($info.maintenanceSha256 -cnotmatch '^[0-9a-f]{64}$' -or $info.ownershipSha256 -cnotmatch '^[0-9a-f]{64}$' -or
       (Get-RustHash "$destination\Uninstall.exe") -cne $info.maintenanceSha256 -or
       (Get-RustHash "$destination\$appModules\StudioRollback.exe") -cne $info.maintenanceSha256){
        throw '卸载、回退程序和本机登记摘要不一致。'
    }
    if(Test-Path -LiteralPath "$destination\licenses\nsis\COPYING"){throw '新安装不应再包含旧式向导组件。'}
    $receipt=Get-Content -LiteralPath "$destination\app\studio-version.json" -Raw -Encoding utf8 |ConvertFrom-Json
    if($receipt.source -ne 'official-msix-x64' -or $info.source -ne $receipt.source -or
        $info.sourceVersion -ne $receipt.version -or $info.sourceSha256 -ne $receipt.sha256){
        throw '未确认界面来源与摘要。'
    }
    $sig=Get-AuthenticodeSignature -LiteralPath $sourcePackage
    if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -ne 'CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B' -or
        $sig.SignerCertificate.Issuer -notmatch '(^|, )O=Microsoft Corporation(,|$)' -or (Get-RustHash $sourcePackage) -ne $receipt.sha256){
        throw '独立核验官方包签名或摘要失败。'
    }
    $zip=[IO.Compression.ZipFile]::OpenRead($sourcePackage)
    try{
        foreach($item in 'ChatGPT.exe','resources/app.asar','resources/webview.asar','resources/skydive/Skydive.exe','resources/owl-app.ini'){
            $entry=$zip.GetEntry("app/$item")
            if(!$entry){throw "原包缺少 $item"}
            $stream=$entry.Open()
            try{$sha=(Get-FileHash -InputStream $stream -Algorithm SHA256).Hash}finally{$stream.Dispose()}
            $target=Join-Path $destination "app\$item"
            if((Get-RustHash $target) -ne $sha){throw "界面组件与原包不一致：$item"}
            if($item.EndsWith('.exe')){
                $owner=Get-AuthenticodeSignature -LiteralPath $target
                if($owner.Status -ne 'Valid' -or $owner.SignerCertificate.Subject -notmatch '(^|, )O=\x22?OpenAI(?:[ ,]|$)'){throw '桌面组件签名有误。'}
            }
        }
    }finally{$zip.Dispose()}
    Write-Output "OpenAI 官方直链原包签名、SHA-256 和窗口组件独立核对通过：$($receipt.version)。"
    $ui=Join-Path $destination $appModules
    $pin=Get-Content -LiteralPath "$ui\pin.json" -Raw -Encoding utf8|ConvertFrom-Json -AsHashtable
    $pinnedSource=Get-Content -LiteralPath "$repo\$appModules\pin.json" -Raw -Encoding utf8|ConvertFrom-Json -AsHashtable
    if($pin.version -ne '0.177.4' -or $pin.files.Count -ne 46 -or $pin.pins.Count -ne 6){throw '固定引擎清单错误。'}
    foreach($entry in $pinnedSource.files.GetEnumerator()){
        if((Get-RustHash "$destination\engine\$($entry.Key)") -ne $entry.Value -or $entry.Value -ne $pin.files[$entry.Key]){throw '固定引擎摘要核对失败。'}
    }
    foreach($entry in $pinnedSource.pins.GetEnumerator()){
        if((Get-RustHash "$destination\app\resources\$($entry.Key)") -ne $entry.Value.sha -or $entry.Value.sha -ne $pin.pins[$entry.Key].sha){throw '官方界面固定文件覆盖不正确。'}
    }
    foreach($pair in @(@('codex-studio-native','native'),@('codex-studio-app-server','server'))){
        $sum=(Get-Content -LiteralPath "$ui\compact\$($pair[1]).sha256" -Raw -Encoding ascii).Trim()
        if((Get-RustHash "$destination\engine\bin\$($pair[0]).exe") -ne $sum){throw '专用服务摘要错误。'}
    }
    $native=Get-Content -LiteralPath "$ui\native-files.json" -Raw -Encoding utf8|ConvertFrom-Json -AsHashtable
    $required=@('StudioRuntime.exe','StudioArchive.exe','StudioDesktop.exe','StudioVoice.exe','OfficialDesktop.exe','studio-dictation-stream.exe','studio-transcribe.exe')
    if($native.files.Count -ne $required.Count){throw '原生辅助组件数量错误。'}
    foreach($key in $required){
        if((Get-RustHash "$ui\$key") -ne $native.files[$key]){throw "原生组件校验失败：$key"}
    }
    if(@(Get-ChildItem -LiteralPath "$destination\desktop" -Recurse -File -Force |Where-Object {$_.Extension -in @('.cjs','.mjs','.js','.ps1','.cs','.py','.cmd','.bat','.asar')}).Count){
        throw 'Rust 启动目录仍混有旧版运行时文件。'
    }
    if((Test-Path -LiteralPath "$destination\$pluginFile") -or (Test-Path -LiteralPath "$ui\studio\registry")){
        throw '新版不应登记 Studio 插件或 MCP 服务。'
    }
    $shell=New-Object -ComObject WScript.Shell
    foreach($pair in @(@('Codex Studio','--official'),@('自制界面（备用）','--custom'),@('Skydive','--skydive'),@('更新 Codex Studio','--studio-maintenance update'))){
        $file=Join-Path $destination ($pair[0]+'.lnk')
        Confirm-RustPlainPath $file
        $link=$shell.CreateShortcut($file)
        if($link.TargetPath -ne "$destination\desktop\Codex Studio.exe" -or $link.Arguments -ne $pair[1]){throw '快捷方式与本次安装位置不一致。'}
    }
    $p=Start-Process -FilePath "$destination\desktop\Codex Studio.exe" -ArgumentList @('--official','--verify-only') -WindowStyle Hidden -Environment $envTrial -WorkingDirectory $destination -Wait -PassThru -RedirectStandardOutput "$trial\verify-out.log" -RedirectStandardError "$trial\verify-err.log"
    if($p.ExitCode){throw "Rust 启动器离线验证失败，返回码 $($p.ExitCode)。"}
    Write-Output '界面来源、46 个固定文件、6 个覆盖项、两个专用服务、7 个原生辅助程序、免插件安装和四个快捷方式（含独立更新）通过。'
    Write-Output 'Rust 启动器 --official --verify-only 通过，未进入真实聊天。'
}

function Remove-IsolatedStudio([string]$ExpectedVersion,[string]$RecordedHash){
    $null=Confirm-RustInstall $ExpectedVersion
    $uninstaller=(Resolve-Path -LiteralPath "$destination\Uninstall.exe").Path
    if($uninstaller -ne (Join-Path $destination 'Uninstall.exe') -or (Get-RustHash $uninstaller) -ne $RecordedHash){
        throw '卸载程序与本次试装不匹配。'
    }
    $external=Join-Path $destination ('保留文件-'+[guid]::NewGuid().ToString('N')+'.txt')
    New-Item -ItemType File -Path $external -Value $name |Out-Null
    Confirm-RustTrialScope
    $p=Invoke-RustTrialProcess $uninstaller @('/S') "remove-$ExpectedVersion"
    $deadline=[DateTime]::UtcNow.AddSeconds(60)
    while(!$p.ExitCode -and (Test-Path -LiteralPath $marker) -and [DateTime]::UtcNow -lt $deadline){Start-Sleep -Milliseconds 200}
    if($p.ExitCode -or (Test-Path -LiteralPath $marker) -or (Test-Path -LiteralPath $uninstaller) -or (Test-Path -LiteralPath "$destination\desktop\Codex Studio.exe")){
        throw "卸载独立试装程序失败，返回 $($p.ExitCode)。"
    }
    if((Get-Content -LiteralPath $external -Raw) -cne $name -or (Get-RustHash "$chat\config.toml") -ne $originalConfig){
        throw '卸载器改变了外部文件或配置。'
    }
    Confirm-RustTrialScope
    Write-Output '明确只卸载了隔离副本，保留外来文件、模拟配置和备份。'
}
function Invoke-RustInteractiveUpgrade {
    Confirm-RustTrialScope
    $null=Confirm-RustInstall $previousVersion
    if((Get-RustHash $setup) -cne $digest){throw '交互测试前安装器发生变化。'}
    $builder=(Get-Command -Name 'cargo.exe' -CommandType Application -ErrorAction Stop|Select-Object -First 1).Source
    $variables=@('STUDIO_QA_PORTABLE_ROOT','STUDIO_QA_UPDATE_EXE','STUDIO_QA_UPDATE_HASH')
    $old=@{}
    foreach($key in $variables){$old[$key]=[Environment]::GetEnvironmentVariable($key,'Process')}
    try {
        $env:STUDIO_QA_PORTABLE_ROOT=$destination
        $env:STUDIO_QA_UPDATE_EXE=$setup
        $env:STUDIO_QA_UPDATE_HASH=$digest
        & $builder test --release --locked --offline --jobs 2 --manifest-path "$repo\crates\bootstrap-rs\Cargo.toml" --test update_exit -- --ignored --exact --nocapture --test-threads=1 exit_then_update
        if($LASTEXITCODE){throw '真实客户端退出后更新失败。'}
        $null=Confirm-RustInstall $version
        Write-Output "真实交互更新通过：$previousVersion → $version。等待中取消通过，旧客户端退出后独立安装向导仍存活并继续安装。"
    }finally{
        foreach($key in $variables){[Environment]::SetEnvironmentVariable($key,$old[$key],'Process')}
    }
}
function Invoke-RustRollbackFixture {
    $workspace=Split-Path -Parent (Split-Path -Parent $repo)
    $builder=Join-Path $workspace 'work\rust\bin\cargo.exe'
    if(!(Test-Path -LiteralPath $builder)){ $builder=(Get-Command -Name 'cargo.exe' -CommandType Application -ErrorAction Stop|Select-Object -First 1).Source }
    $vs=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\2022\BuildTools'
    $module=Join-Path $vs 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll'
    if(!(Get-Command link.exe -CommandType Application -ErrorAction SilentlyContinue) -and (Test-Path -LiteralPath $module)){
        Import-Module $module
        Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64'|Out-Null
    }
    $variables=@('CARGO_HOME','CARGO_TARGET_DIR','CARGO_NET_OFFLINE','CARGO_ENCODED_RUSTFLAGS','RUSTFLAGS','RUSTC','PATH','STUDIO_QA_PORTABLE_ROOT','STUDIO_BUILD_VERSION','STUDIO_PAYLOAD_SHA256','TMP','TEMP','CODEX_HOME','CODEX_SQLITE_HOME')
    $old=@{}
    foreach($key in $variables){$old[$key]=[Environment]::GetEnvironmentVariable($key,'Process')}
    try{
        if(Test-Path -LiteralPath "$workspace\work\cg\registry"){$env:CARGO_HOME=Join-Path $workspace 'work\cg'}
        $env:CARGO_NET_OFFLINE='true'
        if($ReuseHostBuild){
            if((Get-RustTrialBuildTarget) -cne $validatedTarget){throw '复用前构建目录已经变化。'}
            Write-Output '本轮回退试装复用项目内宿主编译目录，不另建依赖副本。'
        }else{
            $env:CARGO_TARGET_DIR=Join-Path $base 'setup-test-build'
            $env:CARGO_ENCODED_RUSTFLAGS=$null
        }
        if(Test-Path -LiteralPath $env:CARGO_TARGET_DIR){Confirm-RustPlainPath $env:CARGO_TARGET_DIR}
        $env:RUSTFLAGS=$null
        $env:RUSTC=Join-Path (Split-Path -Parent $builder) 'rustc.exe'
        $env:PATH=(Split-Path -Parent $builder)+';'+$env:PATH
        $env:STUDIO_QA_PORTABLE_ROOT=$destination
        $env:STUDIO_BUILD_VERSION=$version
        $env:STUDIO_PAYLOAD_SHA256=$null
        $env:TEMP=$temp
        $env:TMP=$temp
        $env:CODEX_HOME=$chat
        $env:CODEX_SQLITE_HOME=$chat
        Confirm-RustTrialScope
        & $builder test --release --offline --locked --jobs 2 --manifest-path "$repo\crates\setup-rs\Cargo.toml" -- --ignored --nocapture portable_switch_back
        if($LASTEXITCODE){throw '隔离程序回退测试未通过。'}
    }finally{
        foreach($key in $variables){[Environment]::SetEnvironmentVariable($key,$old[$key],'Process')}
    }
}
if($Mode -ne 'cleanup'){
    Confirm-RustTrialScope
    $verify=Invoke-RustTrialProcess $setup @('/VERIFY','/PORTABLE',('/D='+$destination)) 'verify'
    if($verify.ExitCode){throw "只读解压核验失败，退出码 $($verify.ExitCode)。"}
    if(Test-Path -LiteralPath $destination){throw '只读核验意外改动了目标目录。'}
    Write-Output 'Rust 自解压安装包只读 /VERIFY 检查通过，未创建安装目录。'
}
if($Mode -eq 'smoke'){
    Install-IsolatedStudio $setup $version
    Test-RustInstalledComponents
    $cfg=Get-Content -LiteralPath $settings -Raw -Encoding utf8 |ConvertFrom-Json
    if($cfg.checkStudioUpdates -isnot [bool] -or !$cfg.checkStudioUpdates){throw '全新安装未默认开启版本检查。'}
    if($cfg.autoProbe -isnot [bool] -or $cfg.autoProbe -or $cfg.routeMonitor -ne $true -or
        $cfg.routeIntervalMinutes -ne 15 -or $cfg.quotaFloor -ne 10 -or $cfg.idleTrim -ne $true -or $cfg.dynamicBudget -ne $true){
        throw '默认用量、缓存或额度保护设置不符合预期。'
    }
    foreach($key in 'workspaceRead','subagentTools','cacheFirst','briefAgentReports','stableCompactPrefix'){
        if($cfg.$key -isnot [bool] -or !$cfg.$key){throw "新版本的默认选项不正确：$key"}
    }
    if($cfg.performanceMode -cne 'full' -or @('studioWallpaper','studioGlass','studioRevisions').Where({$_ -in $cfg.PSObject.Properties.Name}).Count){
        throw '全新安装必须是原样档，不携带个人壁纸、玻璃参数或实验偏好。'
    }
    $outPath=Join-Path $trial 'revisions.out.json'
    $errPath=Join-Path $trial 'revisions.err.log'
    if((Test-Path -LiteralPath $outPath) -or (Test-Path -LiteralPath $errPath)){throw '分项验收输出已存在。'}
    $runtime=Join-Path $destination "$appModules\StudioRuntime.exe"
    $options=Start-Process -FilePath $runtime -ArgumentList @('revision','list') -WindowStyle Hidden -Environment $envTrial -WorkingDirectory $trial -Wait -PassThru -RedirectStandardOutput $outPath -RedirectStandardError $errPath
    if($options.ExitCode){throw '安装后的分项列表不可读。'}
    $flags=Get-Content -LiteralPath $outPath -Raw -Encoding utf8|ConvertFrom-Json
    $expected=@('F01','F02','F03','F04','F05','F06','F07','F08','F09','F10','B01','B02','B03','B04','B05','B07','B09','B10','B11','B12','B13',
        'B14','B15','B16','B17','B18','B19','B20','B21','B22','B23','B24','B25','B26','B27','B28','B29','B30','B31','B32','V01','V02','V03','N01')
    if(Compare-Object -ReferenceObject $expected -DifferenceObject @($flags.items.id)){throw '安装后分项列表与试用范围不符。'}
    foreach($entry in $flags.items){
        $on=$entry.id -notin @('B04','B05','B29','B31','B32','V01')
        if($entry.enabled -isnot [bool] -or $entry.enabled -ne $on -or $entry.defaultEnabled -ne $on){throw "默认值不符：$($entry.id)"}
    }
    Write-Output "新安装默认原样、无图；$($expected.Count) 个分项已核对，B04、B05、B29、B31、B32 与 V01 默认关闭。"
    Write-Output '工作区阅读、子代理简报、压缩前缀保护、长间隔续接和 GitHub 更新提示默认开启。每 15 分钟只核对本机记录，订阅抽测关闭，额度保护线 10%。'
    $seal=[ordered]@{
        trial=$name
        root=$destination
        version=$version
        uninstall=Get-RustHash "$destination\Uninstall.exe"
        launcher=Get-RustHash "$destination\desktop\Codex Studio.exe"
    }
    $seal|ConvertTo-Json|Set-Content -LiteralPath "$trial\test-receipt.json" -Encoding utf8NoBOM
    Write-Output "新试装保留，等待独立功能检查。TrialRoot=$destination"
}elseif($Mode -eq 'cleanup'){
    Confirm-RustPlainPath "$trial\test-receipt.json"
    $seal=Get-Content -LiteralPath "$trial\test-receipt.json" -Raw -Encoding utf8 |ConvertFrom-Json
    if($seal.trial -cne $name -or $seal.root -ne $destination -or $seal.version -cne $version -or
        (Get-RustHash "$destination\desktop\Codex Studio.exe") -ne $seal.launcher){throw '测试登记与本次副本不一致。'}
    Remove-IsolatedStudio $version $seal.uninstall
    Write-Output '安装、来源核对、连接、卸载及保留外来文件完成。'
}else{
    Install-IsolatedStudio $previousFile $previousVersion
    $withoutPlugin=$previousVersion -in '0.177.4-c15','0.177.4-c16','0.177.4-c17','0.177.4-c18','0.177.4-c20','0.177.4-c21','0.177.4-c22','0.177.4-c23','0.177.4-c24','0.177.4-c25'
    if($withoutPlugin){
        if(Test-Path -LiteralPath "$destination\$pluginFile"){throw '上个样本不应登记 Studio 插件。'}
    }else{
        $priorPlugin=Get-RustHash "$destination\$pluginFile"
    }
    $priorUninstall=Get-RustHash "$destination\Uninstall.exe"
    $fixed=Get-RustHash "$destination\engine\bin\codex.exe"
    $previousHost=Get-RustHash "$destination\desktop\Codex Studio.exe"
    $oldPrefs=Get-Content -LiteralPath $settings -Raw -Encoding utf8|ConvertFrom-Json
    $oldPrefs.usageRetentionDays=44
    $oldPrefs.checkStudioUpdates=$false
    $oldPrefs.autoBackup=$true
    # 合成旧值及未来版本未知字段，升级和回退均不得重置其他偏好。
    $oldPrefs|Add-Member -Force -NotePropertyName performanceMode -NotePropertyValue 'light'
    $oldPrefs|Add-Member -Force -NotePropertyName studioRevisions -NotePropertyValue ([ordered]@{B01=$false;V03=$false;F05=$false;F06=$false;B07=$false;B09=$false;B10=$false;B11=$false;B12=$false;B13=$false;
        B14=$false;B15=$false;B16=$false;B17=$false;B18=$false;B19=$false;B20=$false;B21=$false;
        B22=$false;B23=$false;B24=$false;B25=$false;B26=$false;B27=$false;B28=$false;B29=$true;
        F07=$false;F08=$false;F09=$false;F10=$false;X99=@{data='future'}})
    $oldPrefs|Add-Member -Force -NotePropertyName studioGlass -NotePropertyValue ([ordered]@{transparency=63;blur=15})
    $oldPrefs|ConvertTo-Json -Depth 16|Set-Content -LiteralPath $settings -Encoding utf8NoBOM
    $settingsDigest=Get-RustHash $settings
    if($ExerciseExit){
        Invoke-RustInteractiveUpgrade
    }else{
        Install-IsolatedStudio $setup $version
    }
    $current=Confirm-RustInstall $version
    if($current.rollbackVersion -cne $previousVersion -or $current.rollback -cnotmatch '^\.cs-old-[a-f0-9]{12}$' -or
        $current.rollbackSeal -cnotmatch '^[0-9a-f]{64}$'){throw '程序回退清单记录不正确。'}
    if((Get-RustHash $settings) -ne $settingsDigest -or (Get-RustHash "$destination\engine\bin\codex.exe") -ne $fixed -or
       (Get-RustHash "$destination\desktop\Codex Studio.exe") -eq $previousHost){
        throw '跨版本覆盖未完整继承配置或增强服务没有升级。'
    }
    Test-RustInstalledComponents
    $backup=Join-Path $trial '.studio-user-backups'
    Confirm-RustPlainPath $backup
    $snapshots=@(Get-ChildItem -LiteralPath $backup -File -Filter '*.snapshot')
    if($snapshots.Count -ne 1 -or $snapshots[0].Length -lt 20){throw '未生成预期的增量备份。'}
    $security=Get-Acl -LiteralPath $backup
    if(!$security.AreAccessRulesProtected){throw '备份目录不具有要求的专用访问控制。'}
    Write-Output '跨版本覆盖升级通过。固定引擎未变，原偏好逐字节一致，已核对私有备份目录和增量快照。'
    $newPrefs=Get-Content -LiteralPath $settings -Raw -Encoding utf8 | ConvertFrom-Json
    $newPrefs.usageRetentionDays=33
    $newPrefs|ConvertTo-Json -Depth 16|Set-Content -LiteralPath $settings -Encoding utf8NoBOM
    $expected=Get-RustHash $settings
    Invoke-RustRollbackFixture
    $null=Confirm-RustInstall $previousVersion
    if((Get-RustHash $settings) -ne $expected -or
        (Get-RustHash "$destination\desktop\Codex Studio.exe") -ne $previousHost -or (Get-RustHash "$destination\engine\bin\codex.exe") -ne $fixed){
        throw '回退后的配置、旧版插件清单或启动器不一致。'
    }
    if($withoutPlugin) {
        if((Test-Path -LiteralPath "$destination\$pluginFile") -or (Test-Path -LiteralPath "$destination\$appModules\studio\registry")){
            throw '回退旧版后误登记了插件。'
        }
    }else{
        if((Get-RustHash "$destination\$pluginFile") -ne $priorPlugin){throw '旧插件清单发生变化。'}
        $restored=(Get-Content -LiteralPath "$destination\$pluginFile" -Raw|ConvertFrom-Json).mcpServers.codex_studio_ui
        if($previousVersion -in '0.177.4-c8','0.177.4-c9','0.177.4-c10','0.177.4-c11','0.177.4-c12','0.177.4-c13','0.177.4-c14'){
            if($restored.command -ne "$destination\$appModules\StudioRuntime.exe" -or
               $restored.args.Count -ne 1 -or $restored.args[0] -cne 'mcp' -or
               $restored.cwd -ne "$destination\desktop" -or $restored.env.ELECTRON_RUN_AS_NODE -or
               !(Test-Path -LiteralPath $restored.command -PathType Leaf)){
                throw '原生插件清单没有恢复到原安装目录。'
            }
        }elseif($restored.command -ne "$destination\desktop\Codex Studio.exe" -or
            $restored.args[0] -ne "$destination\$appModules\studio\server.cjs" -or !(Test-Path -LiteralPath $restored.args[0])){
            throw '旧版插件清单未恢复到原始路径。'
        }
    }
    Write-Output "上一版校验拒绝不匹配目录，实际回退至 $previousVersion 成功。"
    Remove-IsolatedStudio $previousVersion $priorUninstall
    if(!(Test-Path -LiteralPath $snapshots[0].FullName)){throw '卸载不应改变备份。'}
}
if($Mode -ne 'cleanup' -and (Get-RustHash $setup) -ne $digest){throw '试装期间安装器发生变化。'}
} finally {
    Remove-TrialPackageCopy
}
