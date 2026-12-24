using System;
using System.IO;
using System.Text;
using System.Security.Cryptography;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Linq;
using System.Diagnostics;
using System.Collections.Generic;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;

// 安装向导与回退工具使用同一组目录、清单及在用检查。用户配置和在线历史不参加目录交换。
internal static partial class SetupHost {
    const string RollbackExe="StudioRollback.exe";
    const string RollbackPath=@"desktop\resources\app\StudioRollback.exe";
    static string displayVersion=BuildInfo.Version;
    static readonly Dictionary<string,string> Utilities=new Dictionary<string,string>{
        {"查看今日用量","查看今日用量.cmd"},{"接续任务","接续任务.cmd"},
        {"更新和备份","更新和备份.cmd"},{"回退上一版 Studio",RollbackExe}
    };
    static string Self(){return System.Reflection.Assembly.GetExecutingAssembly().Location;}
    static void PrivateDirectory(string path) {
        CheckAncestors(path);
        if(Directory.Exists(path))return;
        var security=new DirectorySecurity();
        security.SetAccessRuleProtection(true,false);
        var current=WindowsIdentity.GetCurrent().User;
        security.SetOwner(current);
        foreach(var sid in new[]{current,new SecurityIdentifier(WellKnownSidType.LocalSystemSid,null)}){
            security.AddAccessRule(new FileSystemAccessRule(sid,FileSystemRights.FullControl,
                InheritanceFlags.ContainerInherit|InheritanceFlags.ObjectInherit,PropagationFlags.None,AccessControlType.Allow));
        }
        Directory.CreateDirectory(path,security);
        CheckAncestors(path);
    }
    static string BackupHome(){
        return portable?Path.Combine(parent,".studio-user-backups"):
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"CodexStudioBackups","managed-01774");
    }
    static void Backup(string stage,Installed original){
        var options=Under(target,"live-compact.json");
        if(!File.Exists(options))return;
        var config=Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(options,Utf8));
        if(config.ContainsKey("autoBackup")&&config["autoBackup"] is bool&&!(bool)config["autoBackup"])return;
        var dest=BackupHome();
        PrivateDirectory(dest);
        var script=Under(stage,@"desktop\resources\app\backup.cjs");
        var host=Under(stage,DesktopExe);
        var info=new ProcessStartInfo(host,Quote(script)+" upgrade "+Quote(target)+" "+Quote(dest)+" "+Quote(original.version)){
            UseShellExecute=false,CreateNoWindow=true,WorkingDirectory=stage,
            WindowStyle=ProcessWindowStyle.Hidden,RedirectStandardOutput=true,RedirectStandardError=true,
            StandardOutputEncoding=Utf8,StandardErrorEncoding=Utf8
        };
        // 不向备份进程传递 API 令牌、代理凭据或 Node 调试选项。
        info.EnvironmentVariables.Clear();
        foreach(var name in new[]{"SystemRoot","WINDIR","TEMP","TMP","USERPROFILE","LOCALAPPDATA","APPDATA","PROGRAMFILES","CODEX_HOME","CODEX_SQLITE_HOME"}){
            string value=Environment.GetEnvironmentVariable(name);
            if(!String.IsNullOrWhiteSpace(value))info.EnvironmentVariables[name]=value;
        }
        info.EnvironmentVariables["ELECTRON_RUN_AS_NODE"]="1";
        info.EnvironmentVariables["NODE_NO_WARNINGS"]="1";
        using(var proc=Process.Start(info)){
            var output=proc.StandardOutput.ReadToEndAsync();
            var error=proc.StandardError.ReadToEndAsync();
            if(!proc.WaitForExit(1200000)){
                try{proc.Kill();}catch{}
                throw new Problem(25,"生成本地快照超时，未切换原程序。");
            }
            Require(output.Wait(5000)&&error.Wait(5000)&&proc.ExitCode==0&&output.Result.Contains("STUDIO_BACKUP_OK "),
                    25,"增量备份未完成，已保留旧版本。请核对磁盘空间、数据库与备份目录；不需要备份可在 live-compact.json 中关闭 autoBackup。");
        }
    }
    static bool ValidVersion(string v){
        return Regex.IsMatch(v??"", @"^0\.177\.4-c[1-9]\d{0,4}$");
    }
    static string Seal(string dir){
        // 封存旧程序时对目录内容逐一计算摘要。只保留一份旧程序，不复制用户聊天目录。
        CheckAncestors(dir);
        var entries=Walk(dir).Select(f=>Relative(dir,f)).OrderBy(x=>x,StringComparer.Ordinal);
        using(var h=SHA256.Create()){
            foreach(var f in entries){
                var row=Utf8.GetBytes(f+"\0"+Digest(Under(dir,f))+"\n");
                h.TransformBlock(row,0,row.Length,row,0);
            }
            h.TransformFinalBlock(new byte[0],0,0);
            return BitConverter.ToString(h.Hash).Replace("-","").ToLowerInvariant();
        }
    }
    static Installed Saved(Installed active,out string path){
        Require(active!=null&&ValidVersion(active.rollbackVersion)&&
            Regex.IsMatch(active.rollback??"", @"^\.cs-old-[0-9a-f]{12}$")&&
            Regex.IsMatch(active.rollbackSeal??"", @"^[a-f0-9]{64}$"),26,"没有本机已确认的旧版可以回退。");
        path=Path.GetFullPath(Path.Combine(parent,active.rollback));
        Require(Cmp.Equals(Path.GetDirectoryName(path),parent)&&Directory.Exists(path),26,"上一个版本目录不可用。");
        CheckAncestors(path);
        var marker=Under(path,Marker);
        Require(File.Exists(marker)&&!Link(marker)&&new FileInfo(marker).Length<8000000,26,"旧版清单缺失。");
        var item=Json.Deserialize<Installed>(File.ReadAllText(marker,Utf8));
        Require(item!=null&&item.product==Product&&Cmp.Equals(item.root,target)&&item.portable==portable&&
            item.version==active.rollbackVersion&&item.files!=null&&item.files.Contains(DesktopExe)&&
            item.files.Contains("Uninstall.exe")&&File.Exists(Under(path,DesktopExe))&&
            Cmp.Equals(Seal(path),active.rollbackSeal),26,"旧版的清单或文件已改变，未执行回退。");
        return item;
    }
    static void ForgetSaved(Installed active) {
        if(active==null||String.IsNullOrEmpty(active.rollback))return;
        try{string dir;var old=Saved(active,out dir);Forget(dir,old);}catch{}
    }
    static void CheckReplacement(Installed original,string next){
        Require(original==null||ValidVersion(original.version),12,"未识别原安装版号，未更改原安装。");
        Require(ValidVersion(next),12,"目标版号无效。");
    }
    static void RecordPrevious(Installed listing,Installed original,string previous){
        if(original==null)return;
        if(original.version==listing.version){
            listing.rollback=original.rollback;
            listing.rollbackSeal=original.rollbackSeal;
            listing.rollbackVersion=original.rollbackVersion;
            return;
        }
        listing.rollback=Path.GetFileName(previous);
        listing.rollbackVersion=original.version;
        listing.rollbackSeal=Seal(previous);
    }
    static void RestoreRegistration(Installed original,bool hadDesktop){
        if(original==null||portable)return;
        displayVersion=original.version;desktop=hadDesktop;
        Register(false);
    }
    static void SwitchBack(Installed active){
        CheckRunning();CheckLinks();
        string older;
        var old=Saved(active,out older);
        var retired=Path.Combine(parent,".cs-old-"+Guid.NewGuid().ToString("N").Substring(0,12));
        Require(!Directory.Exists(retired),12,"回退位置已占用。");
        var oldMarker=File.ReadAllBytes(Under(older,Marker));
        var oldConfig=Under(older,"live-compact.json");
        var oldData=File.Exists(oldConfig)?File.ReadAllBytes(oldConfig):null;
        var current=Under(target,"live-compact.json");
        byte[] keep=null;
        if(File.Exists(current)){
            Require(!Link(current)&&new FileInfo(current).Length<32768,12,"当前设置文件无效，保留现状。");
            keep=File.ReadAllBytes(current);
            Require(Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(current,Utf8))!=null,12,"当前设置无法解析。");
        }
        bool displaced=false,restored=false;
        try{
            CheckRunning();
            Rename(target,retired);displaced=true;
            Rename(older,target);restored=true;
            if(keep!=null)File.WriteAllBytes(Under(target,"live-compact.json"),keep);
            if(!String.IsNullOrEmpty(old.rollback)){
                old.rollback=null;old.rollbackSeal=null;old.rollbackVersion=null;
                File.WriteAllText(Under(target,Marker),Json.Serialize(old),Utf8);
            }
            displayVersion=old.version;
            Register(false);
        }catch{
            if(restored){
                File.WriteAllBytes(Under(target,Marker),oldMarker);
                if(oldData!=null)File.WriteAllBytes(Under(target,"live-compact.json"),oldData);
                Rename(target,older);
            }
            if(displaced)Rename(retired,target);
            RestoreRegistration(active,desktop);
            throw;
        }
        // 只移除本机安装清单拥有的文件。额外文件继续留在原来的临时目录。
        try{Forget(retired,active);}catch{}
    }
    // 只响应原版应用中手动确认的短期回退请求，不注册计划任务或启动项。
    static bool WaitForStudioExit(string id){
        Require(Regex.IsMatch(id??"", @"^[0-9a-f]{32}$"),12,"等待编号无效。");
        string marker=Under(target,".studio-rollback-wait");
        DateTime end=DateTime.UtcNow.AddMinutes(15);
        while(DateTime.UtcNow<end){
            if(!File.Exists(marker)||Link(marker)||new FileInfo(marker).Length!=32||File.ReadAllText(marker,Utf8)!=id)return false;
            try{CheckRunning();}
            catch(Problem ex){if(ex.Code!=13)throw;Thread.Sleep(850);continue;}
            if(!File.Exists(marker)||Link(marker)||File.ReadAllText(marker,Utf8)!=id)return false;
            File.Delete(marker);
            return true;
        }
        if(File.Exists(marker)&&!Link(marker)&&new FileInfo(marker).Length==32&&File.ReadAllText(marker,Utf8)==id)File.Delete(marker);
        return false;
    }
    static int Rollback(string[] args){
        const string caption="回退上一版 Codex Studio";
        try{
            if(args.Length==0||(args.Length==2&&args[0]=="--after-exit")){
                var root=Path.GetFullPath(Path.Combine(Path.GetDirectoryName(Self()),@"..\..\.."));
                target=root;
                portable=!Cmp.Equals(target,DefaultTarget);
                ValidateTarget();
                Require(Cmp.Equals(Under(target,RollbackPath),Self()),12,"不是本机已安装的维护组件。");
                var active=ReadMarker(true);
                Require(active.version==BuildInfo.Version&&ValidVersion(active.rollbackVersion),26,"没有上一个安装版本。");
                if(args.Length==2&&!WaitForStudioExit(args[1]))return 0;
                var dir=Path.Combine(Path.GetTempPath(),"StudioRestore-"+Guid.NewGuid().ToString("N"));
                PrivateDirectory(dir);
                var tool=Path.Combine(dir,RollbackExe);
                CopyChecked(Self(),tool,Digest(Self()));
                var proc=new ProcessStartInfo(tool,"--restore "+Quote(root)){
                    UseShellExecute=false,WorkingDirectory=dir
                };
                Process.Start(proc);
                return 0;
            }
            Require(args.Length==2&&args[0]=="--restore",12,"回退参数无效。");
            target=Path.GetFullPath(args[1]).TrimEnd('\\');
            portable=!Cmp.Equals(target,DefaultTarget);
            desktop=!portable&&File.Exists(DesktopLink());
            ValidateTarget();
            bool locked;
            using(var mutex=new Mutex(true,@"Local\CodexStudio-01774-Setup",out locked)){
                Require(locked,21,"正在执行其他安装或回退操作。");
                try{
                    var active=ReadMarker(true);
                    Require(active.version==BuildInfo.Version&&Cmp.Equals(Digest(Under(target,RollbackPath)),Digest(Self())),26,"该回退工具与现有安装不一致。");
                    CheckRunning();
                    Require(ValidVersion(active.rollbackVersion),26,"尚未覆盖升级过，当前没有保留的上一版。");
                    CheckReplacement(active,active.rollbackVersion);
                    if(MessageBox.Show("从 "+active.version+" 回退到 "+active.rollbackVersion+"？\r\n\r\n将验证保留的旧版程序并保留当前聊天和配置，不会还原或覆盖聊天数据库。",caption,MessageBoxButtons.YesNo,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)!=DialogResult.Yes)return 0;
                    SwitchBack(active);
                    MessageBox.Show("已回退到 "+displayVersion+"。下次打开时使用该版本。",caption);
                    return 0;
                }finally{mutex.ReleaseMutex();}
            }
        }catch(Exception ex){
            MessageBox.Show(ex is Problem?ex.Message:"回退未完成，请检查文件占用和已保存的版本。",caption,MessageBoxButtons.OK,MessageBoxIcon.Warning);
            return ex is Problem?((Problem)ex).Code:26;
        }
    }
}
