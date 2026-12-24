using System;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Linq;
using System.Diagnostics;
using System.Security.Cryptography;
using System.Collections.Generic;
using System.Web.Script.Serialization;
using Microsoft.Win32;

[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

// NSIS 只负责向导和解压。这里在当前用户权限下检查来源，装配到同卷临时目录并切换。
internal static class SetupHost {
    const string Product = "CodexStudio.Windows.x64.01774";
    const string Marker = ".codex-studio-install.json";
    const string RegistryPath = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexStudio01774";
    const string DesktopExe = @"desktop\Codex Studio.exe";
    const string DefaultName = "Codex Studio";
    const string ProbeSource = @"desktop\resources\app\probe.ps1";
    static readonly string Temp = Path.GetFullPath(AppDomain.CurrentDomain.BaseDirectory);
    static readonly string DefaultTarget = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Programs",DefaultName);
    static readonly StringComparer Cmp = StringComparer.OrdinalIgnoreCase;
    static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = 8388608 };
    static string target, parent;
    static bool portable, desktop;
    static readonly Encoding Utf8 = new UTF8Encoding(false);

    public class Pin { public string p {get;set;} public string sha {get;set;} }
    public class Payload {
        public string version {get;set;}
        public Dictionary<string,string> files {get;set;}
        public Dictionary<string,Pin> pins {get;set;}
    }
    public class StoreInfo { public string dir {get;set;} public string version {get;set;} }
    public class Installed {
        public string product {get;set;}
        public string version {get;set;}
        public string root {get;set;}
        public string sourceVersion {get;set;}
        public bool portable {get;set;}
        public string[] files {get;set;}
    }
    class Problem : Exception {
        public int Code;
        public Problem(int code, string text) : base(text) { Code=code; }
    }
    static void Require(bool condition, int code, string message) {
        if(!condition)throw new Problem(code,message);
    }
    static bool Link(string path) {
        return (File.GetAttributes(path)&FileAttributes.ReparsePoint)!=0;
    }
    static void CheckAncestors(string folder) {
        for(var p=new DirectoryInfo(Path.GetFullPath(folder));p!=null;p=p.Parent)
            if(p.Exists)Require(!Link(p.FullName),12,"安装路径含有目录链接，请改用普通本地目录。");
    }
    static string Extended(string path) {
        if(path.StartsWith(@"\\?\",StringComparison.Ordinal))return path;
        return path.Length>=240&&path.Length>=3&&path[1]==':'?@"\\?\"+path:path;
    }
    static string Under(string root,string rel) {
        Require(!String.IsNullOrEmpty(rel) && !Path.IsPathRooted(rel) && !rel.Contains(":") &&
            !rel.Split('\\','/').Any(x=>x==""||x=="."||x==".."||x.EndsWith(" ")||x.EndsWith(".")),
            12,"文件清单中存在无效路径。");
        var path=Path.Combine(root,rel.Replace('/','\\'));
        Require(path.StartsWith(root.TrimEnd('\\')+"\\",StringComparison.OrdinalIgnoreCase),12,"文件超出指定的安装目录。");
        return Extended(path);
    }
    static string Digest(string path) {
        using(var f=File.OpenRead(path))
        using(var h=new SHA256CryptoServiceProvider())
            return BitConverter.ToString(h.ComputeHash(f)).Replace("-","").ToLowerInvariant();
    }
    static string Quote(string s) {
        return "\""+Regex.Replace(s,@"(\\*)(""|$)",m=>m.Groups[1].Value+m.Groups[1].Value+
            (m.Groups[2].Value=="\""?"\\\"":""))+"\"";
    }
    static string Run(string executable, string arguments, string directory, int timeout, string probe, int status) {
        var info=new ProcessStartInfo(executable,arguments) {
            WorkingDirectory=directory,UseShellExecute=false,CreateNoWindow=true,
            WindowStyle=ProcessWindowStyle.Hidden,RedirectStandardOutput=true,RedirectStandardError=true,
            StandardOutputEncoding=Utf8,StandardErrorEncoding=Utf8
        };
        if(probe!=null)info.EnvironmentVariables["STUDIO_CANDIDATE"]=probe;
        foreach(string k in new[]{"NODE_OPTIONS","NODE_PATH","ELECTRON_RUN_AS_NODE","CODEX_CLI_PATH","CODEX_APP_RUNTIME_CLI_PATH","CODEX_APP_SERVER_WS_URL","CODEX_THREAD_ID","CODEX_TURN_ID","CODEX_HOME","CODEX_SQLITE_HOME"})
            info.EnvironmentVariables.Remove(k);
        // 版本检查也使用安装器自己的临时目录，不打开用户真实的 Codex 数据。
        var scratch=Path.Combine(Temp,"version-home");
        Directory.CreateDirectory(scratch);
        info.EnvironmentVariables["CODEX_HOME"]=scratch;
        info.EnvironmentVariables["PSModulePath"]=Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\Modules")+";"+
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),@"WindowsPowerShell\Modules");
        using(var p=Process.Start(info)) {
            var output=p.StandardOutput.ReadToEndAsync();
            var errors=p.StandardError.ReadToEndAsync();
            if(!p.WaitForExit(timeout)) {
                try{p.Kill();}catch{}
                throw new Problem(status,"检查超时，请确认原版应用能正常打开，并在退出 Studio 后重试。");
            }
            Require(p.ExitCode==0,status,status==10?"没有找到可用的 Microsoft Store x64 版 OpenAI Codex，或发行者签名无效。请先安装或修复原版。":"本地组件或界面连接检查失败，未替换当前版本。");
            Require(output.Wait(3000)&&errors.Wait(3000),status,"无法获取本地校验结果。");
            return output.Result.Trim();
        }
    }
    static string PowerShell(string script,string probe,int timeout,int code) {
        string exe=Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe");
        return Run(exe,"-NoLogo -NoProfile -NonInteractive -Command "+Quote(script),Temp,timeout,probe,code);
    }
    static StoreInfo ResolveStore() {
        const string query=@"$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$p=Get-AppxPackage -Name 'OpenAI.Codex' | Where-Object {
 $_.PackageFamilyName -eq 'OpenAI.Codex_2p2nqsd0c76g0' -and $_.Architecture -eq 'X64' -and $_.SignatureKind -eq 'Store' -and $_.Status -eq 'Ok'
} | Sort-Object Version -Descending | Select-Object -First 1
if(!$p){exit 10}
$src=Join-Path $p.InstallLocation 'app'
foreach($name in 'ChatGPT.exe','resources\skydive\Skydive.exe'){
 $sig=Get-AuthenticodeSignature -LiteralPath (Join-Path $src $name)
 if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'OpenAI'){exit 10}
}
[pscustomobject]@{dir=$src;version=$p.Version.ToString()} | ConvertTo-Json -Compress";
        var info=Json.Deserialize<StoreInfo>(PowerShell(query,null,45000,10));
        Require(info!=null && Regex.IsMatch(info.version,@"^\d+\.\d+\.\d+\.\d+$") &&
            Directory.Exists(info.dir) && !Link(info.dir) && Path.GetFileName(info.dir)=="app" &&
            Cmp.Equals(Directory.GetParent(info.dir).Name,"OpenAI.Codex_"+info.version+"_x64__2p2nqsd0c76g0"),
            10,"无法验证原版安装包的版本或位置。");
        foreach(var f in new[]{@"resources\app.asar",@"resources\webview.asar",@"resources\owl-app.ini",@"resources\skydive\Skydive.exe","ChatGPT.exe"}) {
            string path=Under(info.dir,f);
            Require(File.Exists(path) && !Link(path) && new FileInfo(path).Length>0,10,"原版桌面组件不完整，请先修复商店版。");
        }
        return info;
    }
    static void ValidateTarget() {
        Require(Environment.Is64BitOperatingSystem && Environment.Is64BitProcess,11,"只支持 Windows x64。");
        parent=Path.GetDirectoryName(target);
        Require(!String.IsNullOrEmpty(parent)&&Cmp.Equals(Path.GetFileName(target),DefaultName) &&
                Regex.IsMatch(target,@"^[A-Za-z]:\\") && !target.Contains("\"") &&
                !Path.GetPathRoot(target).Equals(parent,StringComparison.OrdinalIgnoreCase),
                12,"安装位置必须是本机专用的 Codex Studio 子目录。");
        Require(portable?!Cmp.Equals(target,DefaultTarget):Cmp.Equals(target,DefaultTarget),
                12,"默认安装路径不匹配。独立目录请加 /PORTABLE，并指定不同的专用目录。");
        CheckAncestors(target);
        Require(!File.Exists(target),12,"同名路径已经被文件占用。");
    }
    static Installed ReadMarker(bool uninstall) {
        if(!Directory.Exists(target)||!Directory.EnumerateFileSystemEntries(target).Any()){
            Require(!uninstall,12,"未找到可卸载的程序。");return null;
        }
        var file=Under(target,Marker);
        Require(File.Exists(file)&&!Link(file)&&new FileInfo(file).Length<8000000,12,"目标目录不是本安装器创建的副本，请保留现有文件并选择空目录。");
        var m=Json.Deserialize<Installed>(File.ReadAllText(file,Utf8));
        Require(m!=null&&m.product==Product&&Cmp.Equals(m.root,target)&&m.files!=null&&
            m.portable==portable&&m.files.Contains(DesktopExe)&&m.files.Contains("Uninstall.exe"),
            12,"原安装清单不匹配，已保留现有文件。");
        foreach(var name in m.files)Under(target,name);
        return m;
    }
    static void CheckRunning() {
        if(!Directory.Exists(target))return;
        foreach(var name in new[]{"Codex Studio","ChatGPT","codex-studio-native","codex-studio-app-server","codex","Skydive","studio-transcribe","studio-dictation-stream"}){
            foreach(var p in Process.GetProcessesByName(name)){
                using(p){
                    string exe=null;
                    try{exe=p.MainModule.FileName;}catch{}
                    Require(exe==null||!exe.StartsWith(target+"\\",StringComparison.OrdinalIgnoreCase),13,"此安装目录中的 Studio 仍在运行，请从托盘退出副本和 Skydive 后重试。");
                }
            }
        }
    }
    static string Relative(string directory,string file) {
        if(file.StartsWith(@"\\?\",StringComparison.Ordinal))file=file.Substring(4);
        if(directory.StartsWith(@"\\?\",StringComparison.Ordinal))directory=directory.Substring(4);
        Require(file.StartsWith(directory+"\\",StringComparison.OrdinalIgnoreCase),12,"文件不在预期目录内。");
        return file.Substring(directory.Length+1);
    }
    static IEnumerable<string> Walk(string dir) {
        dir=Extended(dir);
        Require(!Link(dir),12,"文件夹含有目录链接，已停止。");
        foreach(string item in Directory.EnumerateFileSystemEntries(dir)){
            Require(!Link(item),12,"源目录包含链接，拒绝跨目录复制。");
            if(Directory.Exists(item)){
                foreach(var path in Walk(item))yield return path;
            }else yield return item;
        }
    }
    static void CopyChecked(string source,string dest,string expected) {
        Require(File.Exists(source)&&!Link(source),14,"无法读取需要的组件。");
        Directory.CreateDirectory(Path.GetDirectoryName(dest));
        File.Copy(source,dest,false);
        File.SetAttributes(dest,FileAttributes.Normal);
        Require(Cmp.Equals(Digest(dest),expected??Digest(source)),14,"文件校验失败："+Path.GetFileName(dest)+"。请检查安装包和本机来源。");
    }
    static void CheckSpace() {
        var disk=new DriveInfo(Path.GetPathRoot(target));
        Require(disk.AvailableFreeSpace>4100L*1024*1024,15,"安装目标可用空间不足。请预留至少 6 GB 后再安装。");
    }
    static Payload Index() {
        var index=Path.Combine(Temp,"payload.json");
        Require(Cmp.Equals(Digest(index),BuildInfo.Digest),14,"安装文件清单校验失败。");
        var payload=Json.Deserialize<Payload>(File.ReadAllText(index,Utf8));
        Require(payload.version==BuildInfo.Version&&payload.pins.Count==6&&payload.files.Count>100,14,"安装内容与版本不符。");
        return payload;
    }
    static void InstallPayload(string stage,Payload payload) {
        var input=Path.Combine(Temp,"payload");
        foreach(var row in payload.files) {
            Require(!row.Key.StartsWith("app/",StringComparison.OrdinalIgnoreCase),14,"安装材料不允许携带商店版窗口。");
            CopyChecked(Under(input,row.Key),Under(stage,row.Key),row.Value);
        }
        foreach(var name in new[]{"native","server"}){
            var bin=name=="native"?"codex-studio-native.exe":"codex-studio-app-server.exe";
            string recorded=File.ReadAllText(Under(stage,"desktop/resources/app/compact/"+name+".sha256"),Utf8).Trim();
            Require(Cmp.Equals(recorded,payload.files["engine/bin/"+bin]),14,"专用服务版本与启动器不一致。");
        }
        CopyChecked(Path.Combine(Temp,"Uninstall.exe"),Under(stage,"Uninstall.exe"),null);
    }
    static void Assemble(string stage,StoreInfo source,Payload data) {
        var candidate=Under(stage,".studio-stage-"+Guid.NewGuid().ToString("N").Substring(0,16));
        Directory.CreateDirectory(candidate);
        var selected=new HashSet<string>(data.pins.Keys.Select(v=>"resources\\"+v),Cmp);
        foreach(string f in Walk(source.dir)){
            var rel=Relative(source.dir,f);
            if(selected.Contains(rel)||Cmp.Equals(rel,"studio-version.json"))continue;
            CopyChecked(f,Under(candidate,rel),null);
        }
        foreach(var pin in data.pins)CopyChecked(Under(stage,"engine/"+pin.Value.p),Under(candidate,"resources/"+pin.Key),pin.Value.sha);
        var meta=new {version=source.version,initial=true,at=DateTime.UtcNow.ToString("o")};
        File.WriteAllText(Under(candidate,"studio-version.json"),Json.Serialize(meta),Utf8);
        var cli=Run(Under(stage,@"engine\bin\codex.exe"),"--version",stage,20000,null,16);
        var service=Run(Under(stage,@"engine\bin\codex-studio-native.exe"),"app-server --version",stage,20000,null,16);
        Require(cli=="codex-cli 0.177.4"&&service.EndsWith(" 0.177.4"),16,"本地引擎版本不正确，已停止。");
        // 与日常更新使用同一份隔离握手脚本。只关闭随机测试目录内的临时进程。
        var ok=PowerShell(File.ReadAllText(Under(stage,ProbeSource),Utf8),candidate,70000,16);
        Require(ok.Contains("STUDIO_OK"),16,"当前商店界面与固定版服务未能连接，已保留原版。");
        // 运行时可能短暂持有目录句柄。
        Rename(candidate,Under(stage,"app"));
    }
    static void Rename(string src,string dst) {
        for(int n=0;;n++){
            try{Directory.Move(src,dst);return;}
            catch(IOException){if(n>=20)throw;Thread.Sleep(250);}
            catch(UnauthorizedAccessException){if(n>=20)throw;Thread.Sleep(250);}
        }
    }
    static string Menu() {
        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs),DefaultName);
    }
    static string DesktopLink() {
        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),DefaultName+".lnk");
    }
    static void Shortcut(string file,string relative,string args,bool remove) {
        string exe=Under(target,relative);
        if(remove&&!File.Exists(file))return;
        CheckAncestors(Path.GetDirectoryName(file));
        if(File.Exists(file))Require(!Link(file),12,"快捷方式位置含有链接。");
        dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic link=shell.CreateShortcut(file);
        if(File.Exists(file)&&!Cmp.Equals((string)link.TargetPath,exe)){
            if(remove)return;
            throw new Problem(12,"存在指向其他程序的同名快捷方式，请先改名。");
        }
        if(remove){File.Delete(file);return;}
        Directory.CreateDirectory(Path.GetDirectoryName(file));
        link.TargetPath=exe;
        link.Arguments=args;
        link.Description="Codex Studio "+BuildInfo.Version+" · 非官方本地适配";
        link.WorkingDirectory=Path.GetDirectoryName(exe);
        link.IconLocation=Under(target,@"app\resources\icon-chatgpt.ico")+",0";
        link.WindowStyle=1;
        link.Save();
        Require(File.Exists(file),17,"无法创建本机快捷方式。");
    }
    static void Links(string folder,bool remove) {
        Shortcut(Path.Combine(folder,"Codex Studio.lnk"),DesktopExe,"--official",remove);
        Shortcut(Path.Combine(folder,"自制界面（备用）.lnk"),DesktopExe,"--custom",remove);
        Shortcut(Path.Combine(folder,"Skydive.lnk"),DesktopExe,"--skydive",remove);
        if(!Cmp.Equals(folder,target))
            Shortcut(Path.Combine(folder,"查看今日用量.lnk"),"查看今日用量.cmd","",remove);
    }
    static void Register(bool remove) {
        if(portable)return;
        if(remove){
            if(Directory.Exists(Menu())){
                Links(Menu(),true);
                if(!Directory.EnumerateFileSystemEntries(Menu()).Any())Directory.Delete(Menu(),false);
            }
            Shortcut(DesktopLink(),DesktopExe,"",true);
            bool ours=false;
            using(var sub=Registry.CurrentUser.OpenSubKey(RegistryPath))
                ours=sub!=null&&Cmp.Equals(sub.GetValue("InstallLocation") as string,target);
            if(ours)Registry.CurrentUser.DeleteSubKey(RegistryPath,false);
            return;
        }
        Links(Menu(),false);
        if(desktop)Shortcut(DesktopLink(),DesktopExe,"--official",false);
        string uninstaller=Quote(Under(target,"Uninstall.exe"));
        using(var key=Registry.CurrentUser.CreateSubKey(RegistryPath)){
            key.SetValue("DisplayName","Codex Studio (x64)");
            key.SetValue("DisplayVersion",BuildInfo.Version);
            key.SetValue("Publisher","qazplm1208-tech");
            key.SetValue("InstallLocation",target);
            key.SetValue("DisplayIcon",Under(target,@"app\resources\icon-chatgpt.ico"));
            key.SetValue("URLInfoAbout","https://github.com/qazplm1208-tech/codex-studio");
            key.SetValue("UninstallString",uninstaller);
            key.SetValue("QuietUninstallString",uninstaller+" /S");
            key.SetValue("NoModify",1,RegistryValueKind.DWord);
            key.SetValue("NoRepair",1,RegistryValueKind.DWord);
        }
    }
    static void EmptyDirectories(string folder) {
        folder=Extended(folder);
        if(!Directory.Exists(folder)||Link(folder))return;
        foreach(var d in Directory.GetDirectories(folder))if(!Link(d))EmptyDirectories(d);
        if(!Directory.EnumerateFileSystemEntries(folder).Any())Directory.Delete(folder,false);
    }
    static void Forget(string root,Installed info) {
        if(!Directory.Exists(root))return;
        CheckAncestors(root);
        // 仅移除安装清单中的程序文件。陌生文件、用户历史以及程序外的目录永不递归删除。
        var files=new HashSet<string>(info.files,Cmp);
        foreach(var rel in info.files){
            if(rel.StartsWith(@"app\",StringComparison.OrdinalIgnoreCase))files.Add("previous\\"+rel.Substring(4));
        }
        var owned=Walk(root).Select(f=>Relative(root,f)).Where(name=>files.Contains(name)).ToList();
        foreach(var f in owned){
            string p=Under(root,f);
            if(File.Exists(p)&&!Link(p))File.Delete(p);
        }
        string state=Under(root,Marker);
        if(File.Exists(state)&&!Link(state))File.Delete(state);
        // 只移除清单内文件的空父目录。未登记的文件和用户新增的空目录保持原样。
        var folders=new HashSet<string>(Cmp);
        foreach(var f in owned){
            var sub=Path.GetDirectoryName(f);
            while(!String.IsNullOrEmpty(sub)){
                folders.Add(sub);
                sub=Path.GetDirectoryName(sub);
            }
        }
        foreach(var rel in folders.OrderByDescending(x=>x.Length)){
            string dir=Under(root,rel);
            if(Directory.Exists(dir)&&!Link(dir)&&!Directory.EnumerateFileSystemEntries(dir).Any())Directory.Delete(dir,false);
        }
        if(Directory.Exists(root)&&!Directory.EnumerateFileSystemEntries(root).Any())Directory.Delete(root,false);
    }
    static void DiscardStage(string directory) {
        if(!Directory.Exists(directory))return;
        Require(Cmp.Equals(Path.GetDirectoryName(directory),parent)&&Regex.IsMatch(Path.GetFileName(directory),@"^\.cs-new-[a-f0-9]{12}$"),12,"暂存路径错误。");
        CheckAncestors(directory);
        var files=Walk(directory).ToList();
        foreach(var item in files)File.Delete(item);
        EmptyDirectories(directory);
    }
    static void CheckLinks() {
        if(portable)return;
        var expected=new Dictionary<string,string>(Cmp);
        if(desktop)expected[DesktopLink()]=DesktopExe;
        foreach(string name in new[]{"Codex Studio","自制界面（备用）","Skydive","查看今日用量"})
            expected[Path.Combine(Menu(),name+".lnk")]=name=="查看今日用量"?"查看今日用量.cmd":DesktopExe;
        foreach(var x in expected){
            CheckAncestors(Path.GetDirectoryName(x.Key));
            if(!File.Exists(x.Key))continue;
            dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            Require(!Link(x.Key)&&Cmp.Equals((string)shell.CreateShortcut(x.Key).TargetPath,Under(target,x.Value)),12,"检测到其他程序的同名快捷方式，未替换。");
        }
        using(var sub=Registry.CurrentUser.OpenSubKey(RegistryPath))
            Require(sub==null||Cmp.Equals(sub.GetValue("InstallLocation") as string,target),12,"另有不同位置的安装记录，已停止。");
    }
    static string Install(StoreInfo source,Installed original) {
        var index=Index();
        Directory.CreateDirectory(parent);
        CheckAncestors(parent);
        var nonce=Guid.NewGuid().ToString("N").Substring(0,12);
        var stage=Path.Combine(parent,".cs-new-"+nonce);
        var previous=Path.Combine(parent,".cs-old-"+nonce);
        Require(!Directory.Exists(stage)&&!Directory.Exists(previous),12,"暂存目录冲突，请重试。");
        Directory.CreateDirectory(stage);
        bool moved=false,active=false,installed=false;
        try {
            InstallPayload(stage,index);
            Assemble(stage,source,index);
            if(original!=null){
                string settings=Under(target,"live-compact.json");
                if(File.Exists(settings)){
                    Require(!Link(settings)&&new FileInfo(settings).Length<32768,12,"现有压缩设置异常，请检查后重试。");
                    var current=File.ReadAllText(settings,Utf8);
                    Require(Json.Deserialize<Dictionary<string,object>>(current)!=null,12,"现有压缩设置无效，保留旧版本。");
                    File.WriteAllText(Under(stage,"live-compact.json"),current,Utf8);
                }
            }
            CheckRunning();
            if(Directory.Exists(target)){
                var old=ReadMarker(false);
                Require((old==null)==(original==null),12,"安装目录已变化，请重试。");
                Rename(target,previous);moved=true;
            }
            Rename(stage,target);active=true;
            Links(target,false);
            var listing=new Installed {
                product=Product,version=BuildInfo.Version,root=target,sourceVersion=source.version,portable=portable,
                files=Walk(target).Select(f=>Relative(target,f)).OrderBy(s=>s).ToArray()
            };
            File.WriteAllText(Under(target,Marker),Json.Serialize(listing),Utf8);
            Register(false);
            installed=true;
        } catch {
            if(active&&!installed){
                if(original==null)try{Register(true);}catch{}
                Rename(target,stage);
            }
            if(moved&&!installed&&!Directory.Exists(target))Rename(previous,target);
            throw;
        } finally {
            if(Directory.Exists(stage))try{DiscardStage(stage);}catch{}
        }
        string result="已安装 Codex Studio "+BuildInfo.Version+"，界面取自本机商店版 "+source.version+"。";
        if(moved){
            try{
                if(original!=null)Forget(previous,original);
                else EmptyDirectories(previous);
            }catch{}
            if(Directory.Exists(previous))result+=" 旧目录有未删除的文件，保留于 "+previous+"。";
        }
        return result;
    }
    static void Report(string msg) {
        var body=msg.Replace("\r"," ").Replace("\n"," ");
        File.WriteAllText(Path.Combine(Temp,"setup-result.ini"),"[Result]\r\nText="+body+"\r\n",Encoding.Unicode);
    }
    [STAThread]
    public static int Main(string[] args) {
        AppContext.SetSwitch("Switch.System.IO.UseLegacyPathHandling",false);
        AppContext.SetSwitch("Switch.System.IO.BlockLongPaths",false);
        try{
            Require(args.Length==4,12,"启动参数不完整。");
            string action=args[0];
            target=Path.GetFullPath(args[1]).TrimEnd('\\');
            portable=action=="remove"?!Cmp.Equals(target,DefaultTarget):args[2]=="1";
            desktop=args[3]=="1";
            ValidateTarget();
            var existing=ReadMarker(action=="remove");
            CheckRunning();
            if(action=="remove"){
                Register(true);
                Forget(target,existing);
                Report(Directory.Exists(target)?"已移除程序，目录中的非安装文件已保留。":"已卸载程序，聊天和个人配置未受影响。");
                return 0;
            }
            Require(action=="check"||action=="install",12,"无法识别的安装操作。");
            CheckLinks();
            CheckSpace();
            var source=ResolveStore();
            if(action=="check"){Report("已核验本机 OpenAI.Codex "+source.version+" 的来源和签名。");return 0;}
            Report(Install(source,existing));
            return 0;
        }catch(Problem e){Report(e.Message);return e.Code;}
        catch(UnauthorizedAccessException){Report("目录不可访问，请检查本机原版 Codex 和目标目录是否可读写。");return 18;}
        catch(PathTooLongException){Report("安装路径太长，请使用较短的本地目录。");return 22;}
        catch(IOException e){Report("安装目录可能正在使用或空间不足。请退出 Studio 后重试。系统代码 "+e.HResult.ToString("X8"));return 19;}
        catch(Exception e){Report("本地装配未完成。请检查原版安装、.NET Framework 及系统组件。系统代码 "+e.HResult.ToString("X8"));return 20;}
    }
}
