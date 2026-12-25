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
internal static partial class SetupHost {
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
    public class OfficialInfo {
        public string version {get;set;}
        public string source {get;set;}
        public string sha256 {get;set;}
    }
    public class Result {
        public bool ok {get;set;}
        public OfficialInfo package {get;set;}
        public string error {get;set;}
        public bool cacheDeferred {get;set;}
    }
    public class Installed {
        public string product {get;set;}
        public string version {get;set;}
        public string root {get;set;}
        public string sourceVersion {get;set;}
        public string source {get;set;}
        public string sourceSha256 {get;set;}
        public bool portable {get;set;}
        public string[] files {get;set;}
        public string rollback {get;set;}
        public string rollbackVersion {get;set;}
        public string rollbackSeal {get;set;}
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
            Require(output.Wait(3000)&&errors.Wait(3000),status,"无法获取本地校验结果。");
            if(p.ExitCode!=0&&status==10){
                string msg="无法获取或验证 OpenAI 官方 x64 原包，请检查网络、系统代理和证书。";
                try{
                    var reply=Json.Deserialize<Result>(output.Result);
                    if(reply!=null&&!String.IsNullOrEmpty(reply.error)&&reply.error.Length<180)msg=reply.error;
                }catch{}
                throw new Problem(10,msg+" 未切换当前安装。");
            }
            Require(p.ExitCode==0,status,"本地组件或界面连接检查失败，未替换当前版本。");
            return output.Result.Trim();
        }
    }
    static string PowerShell(string script,string probe,int timeout,int code) {
        string exe=Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe");
        return Run(exe,"-NoLogo -NoProfile -NonInteractive -Command "+Quote(script),Temp,timeout,probe,code);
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
        foreach(var name in new[]{"Codex Studio","ChatGPT","OfficialDesktop","StudioMemory","codex-studio-native","codex-studio-app-server","codex","Skydive","studio-transcribe","studio-dictation-stream"}){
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
        Require(disk.AvailableFreeSpace>5200L*1024*1024,15,"安装目标可用空间不足。请预留至少 10 GB 后再安装。");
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
            Require(!row.Key.StartsWith("app/",StringComparison.OrdinalIgnoreCase),14,"安装材料不允许携带官方桌面程序。");
            CopyChecked(Under(input,row.Key),Under(stage,row.Key),row.Value);
        }
        foreach(var name in new[]{"native","server"}){
            var bin=name=="native"?"codex-studio-native.exe":"codex-studio-app-server.exe";
            string recorded=File.ReadAllText(Under(stage,"desktop/resources/app/compact/"+name+".sha256"),Utf8).Trim();
            Require(Cmp.Equals(recorded,payload.files["engine/bin/"+bin]),14,"专用服务版本与启动器不一致。");
        }
        CopyChecked(Path.Combine(Temp,"Uninstall.exe"),Under(stage,"Uninstall.exe"),null);
        CopyChecked(Self(),Under(stage,RollbackPath),Digest(Self()));
        // 本机插件引用最终安装路径；不写用户的 config.toml 或共享插件缓存。
        string plugin=Under(stage,@"desktop\resources\app\studio\registry\plugins\codex-studio\.mcp.json");
        var desktopRoot=Under(target,"desktop");
        var server=new {
            command=Under(target,DesktopExe),
            args=new[]{Under(target,@"desktop\resources\app\studio\server.cjs")},
            cwd=desktopRoot,
            env=new { ELECTRON_RUN_AS_NODE="1",NODE_NO_WARNINGS="1" },
            env_vars=new[]{"CODEX_HOME","CODEX_SQLITE_HOME","LOCALAPPDATA","APPDATA","USERPROFILE","SystemRoot","PROGRAMFILES"},
            startup_timeout_sec=12,tool_timeout_sec=1500,required=false
        };
        Require(!File.Exists(plugin),14,"插件启动记录已存在。");
        File.WriteAllText(plugin,Json.Serialize(new { mcpServers=new { codex_studio_ui=server } }),Utf8);
    }
    static bool sourceCacheDeferred;
    static OfficialInfo Assemble(string stage,Payload data,Installed original) {
        // 安装临时目录比运行时多一层，缩短候选名以免旧系统的路径限制截断深层依赖。
        var candidate=Under(stage,".cs-ui-"+Guid.NewGuid().ToString("N").Substring(0,12));
        Directory.CreateDirectory(candidate);
        // 只运行刚刚从可信载荷清单核对过的下载助手，原包不注册到 Windows。
        string helper=Under(stage,@"desktop\resources\app\OfficialDesktop.exe");
        string floor=original==null?"-":original.sourceVersion;
        if(original!=null){
            var record=Under(target,@"app\studio-version.json");
            if(File.Exists(record)&&!Link(record)&&new FileInfo(record).Length<32768){
                var prior=Json.Deserialize<OfficialInfo>(File.ReadAllText(record,Utf8));
                if(prior!=null)floor=prior.version;
            }
        }
        Require(floor=="-"||Regex.IsMatch(floor??"", @"^\d+\.\d+\.\d+\.\d+$"),12,"已安装的桌面版本记录异常。");
        var response=Json.Deserialize<Result>(Run(helper,"install "+Quote(candidate)+" "+floor,stage,2100000,null,10));
        var source=response==null?null:response.package;
        sourceCacheDeferred=response!=null&&response.cacheDeferred;
        Require(source!=null&&response.ok&&source.source=="official-msix-x64"&&
            Regex.IsMatch(source.version??"", @"^\d+\.\d+\.\d+\.\d+$")&&Regex.IsMatch(source.sha256??"", @"^[a-f0-9]{64}$"),
            10,"官方界面的校验记录无效。");
        foreach(var pin in data.pins)CopyChecked(Under(stage,"engine/"+pin.Value.p),Under(candidate,"resources/"+pin.Key),pin.Value.sha);
        var meta=new {version=source.version,source=source.source,sha256=source.sha256,initial=true,at=DateTime.UtcNow.ToString("o")};
        File.WriteAllText(Under(candidate,"studio-version.json"),Json.Serialize(meta),Utf8);
        var cli=Run(Under(stage,@"engine\bin\codex.exe"),"--version",stage,20000,null,16);
        var service=Run(Under(stage,@"engine\bin\codex-studio-native.exe"),"app-server --version",stage,20000,null,16);
        Require(cli=="codex-cli 0.177.4"&&service.EndsWith(" 0.177.4"),16,"本地引擎版本不正确，已停止。");
        // 与日常更新使用同一份隔离握手脚本。只关闭随机测试目录内的临时进程。
        var ok=PowerShell(File.ReadAllText(Under(stage,ProbeSource),Utf8),candidate,70000,16);
        Require(ok.Contains("STUDIO_OK"),16,"最新官方界面未能与固定引擎连接，已保留现有版本。");
        // 运行时可能短暂持有目录句柄。
        Rename(candidate,Under(stage,"app"));
        return source;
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
        link.Description="Codex Studio "+displayVersion+" · 非官方本地适配";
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
        if(!Cmp.Equals(folder,target)){
            foreach(var pair in Utilities){
                // 升级时只撤下属于旧版的独立入口；回退旧程序时恢复它原有的快捷方式。
                bool available=displayVersion!=BuildInfo.Version&&File.Exists(Under(target,pair.Value));
                Shortcut(Path.Combine(folder,pair.Key+".lnk"),pair.Value,"",remove||!available);
            }
        }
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
            key.SetValue("DisplayVersion",displayVersion);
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
        foreach(string name in new[]{"Codex Studio","自制界面（备用）","Skydive"})
            expected[Path.Combine(Menu(),name+".lnk")]=DesktopExe;
        foreach(var pair in Utilities)expected[Path.Combine(Menu(),pair.Key+".lnk")]=pair.Value;
        foreach(var x in expected){
            CheckAncestors(Path.GetDirectoryName(x.Key));
            if(!File.Exists(x.Key))continue;
            dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            Require(!Link(x.Key)&&Cmp.Equals((string)shell.CreateShortcut(x.Key).TargetPath,Under(target,x.Value)),12,"检测到其他程序的同名快捷方式，未替换。");
        }
        using(var sub=Registry.CurrentUser.OpenSubKey(RegistryPath))
            Require(sub==null||Cmp.Equals(sub.GetValue("InstallLocation") as string,target),12,"另有不同位置的安装记录，已停止。");
    }
    // 切换和登记是同一笔操作。验证和备份全部成功后才进入这里。
    static bool Activate(string stage,string previous,Installed original,bool hadDesktop,Action register) {
        bool moved=false,active=false;
        try{
            CheckRunning();
            if(Directory.Exists(target)){
                var current=ReadMarker(false);
                Require((current==null)==(original==null)&&
                    (current==null||(current.version==original.version&&current.sourceSha256==original.sourceSha256)),
                    12,"安装目录已变化，请重试。");
                Rename(target,previous);moved=true;
            }
            Rename(stage,target);active=true;
            register();
            return moved;
        }catch{
            if(active){
                try{Register(true);}catch{}
                Rename(target,stage);
            }
            if(moved&&!Directory.Exists(target)){
                Rename(previous,target);
                RestoreRegistration(original,hadDesktop);
            }
            throw;
        }
    }
    static string Install(Installed original) {
        OfficialInfo source;
        var index=Index();
        CheckReplacement(original,BuildInfo.Version);
        bool hadDesktop=!portable&&File.Exists(DesktopLink());
        Directory.CreateDirectory(parent);
        CheckAncestors(parent);
        var nonce=Guid.NewGuid().ToString("N").Substring(0,12);
        var stage=Path.Combine(parent,".cs-new-"+nonce);
        var previous=Path.Combine(parent,".cs-old-"+nonce);
        Require(!Directory.Exists(stage)&&!Directory.Exists(previous),12,"暂存目录冲突，请重试。");
        Directory.CreateDirectory(stage);
        bool moved=false;
        try {
            InstallPayload(stage,index);
            source=Assemble(stage,index,original);
            if(original!=null){
                string settings=Under(target,"live-compact.json");
                if(File.Exists(settings)){
                    Require(!Link(settings)&&new FileInfo(settings).Length<32768,12,"现有 Studio 设置异常，请检查后重试。");
                    var current=File.ReadAllText(settings,Utf8);
                    Require(Json.Deserialize<Dictionary<string,object>>(current)!=null,12,"现有 Studio 设置无效，保留旧版本。");
                    File.WriteAllBytes(Under(stage,"live-compact.json"),File.ReadAllBytes(settings));
                }
                Backup(stage,original);
                if(File.Exists(settings))Require(Cmp.Equals(Digest(settings),Digest(Under(stage,"live-compact.json"))),12,"升级期间设置发生变化，请重新启动安装器。");
            }
            moved=Activate(stage,previous,original,hadDesktop,()=>{
                Links(target,false);
                var listing=new Installed {
                    product=Product,version=BuildInfo.Version,root=target,sourceVersion=source.version,source=source.source,sourceSha256=source.sha256,portable=portable,
                    files=Walk(target).Select(f=>Relative(target,f)).OrderBy(s=>s).ToArray()
                };
                RecordPrevious(listing,original,previous);
                File.WriteAllText(Under(target,Marker),Json.Serialize(listing),Utf8);
                Register(false);
            });
        } finally {
            if(Directory.Exists(stage))try{DiscardStage(stage);}catch{}
        }
        string result="已安装 Codex Studio "+BuildInfo.Version+"，界面取自 OpenAI 官方 x64 直链原包 "+source.version+"。";
        if(sourceCacheDeferred)result+=" 已核验的桌面组件安装成功；本次未更新原包缓存，下一次可能重新下载。";
        if(moved&&original!=null&&original.version!=BuildInfo.Version){
            ForgetSaved(original);
            result+=" 已保留可回退版本 "+original.version+"。";
        }else if(moved){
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
        if(Cmp.Equals(Path.GetFileName(Self()),RollbackExe))return Rollback(args);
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
                ForgetSaved(existing);
                Forget(target,existing);
                Report(Directory.Exists(target)?"已移除程序，目录中的非安装文件已保留。":"已卸载程序，聊天和个人配置未受影响。");
                return 0;
            }
            Require(action=="check"||action=="install",12,"无法识别的安装操作。");
            CheckLinks();
            CheckSpace();
            if(action=="check"){Report("安装位置和剩余空间检查通过。");return 0;}
            Report(Install(existing));
            return 0;
        }catch(Problem e){Report(e.Message);return e.Code;}
        catch(UnauthorizedAccessException){Report("目录不可访问，请检查官方包缓存和目标目录的读写权限。");return 18;}
        catch(PathTooLongException){Report("安装路径太长，请使用较短的本地目录。");return 22;}
        catch(IOException e){Report("安装目录可能正在使用或空间不足。请退出 Studio 后重试。系统代码 "+e.HResult.ToString("X8"));return 19;}
        catch(Exception e){Report("本地装配未完成。请检查网络连接、.NET Framework 及系统组件。系统代码 "+e.HResult.ToString("X8"));return 20;}
    }
}
