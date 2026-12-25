using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Net;
using System.Diagnostics;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Xml;
using System.Xml.Linq;

[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]
// 仅从 OpenAI 公开的 Windows x64 直链获取桌面资源。永不注册 MSIX，也不枚举本机已安装的应用。
internal static partial class OfficialDesktop {
    const string Origin = "https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix";
    const string Publisher = "CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B";
    const string Channel = "official-msix-x64";
    const long Limit = 2300L*1024*1024;
    const int Piece = 8*1024*1024;
    static readonly string Cache=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "CodexPinned-0.177.4","official-source");
    static readonly string Local=Path.Combine(Cache,"ChatGPT-x64.msix");
    static readonly string Index=Path.Combine(Cache,"latest.json");
    static readonly JavaScriptSerializer Json=new JavaScriptSerializer {MaxJsonLength=32768};
    static readonly Encoding Utf8=new UTF8Encoding(false);
    static readonly StringComparer Same=StringComparer.OrdinalIgnoreCase;
    static readonly Uri Endpoint=new Uri(Origin);
    static readonly XNamespace BlockNs="http://schemas.microsoft.com/appx/2010/blockmap";
    static readonly HashSet<string> Pinned=new HashSet<string>(new[]{
        @"resources\codex.exe",@"resources\codex-code-mode-host.exe",@"resources\codex-command-runner.exe",
        @"resources\codex-windows-sandbox-setup.exe",@"resources\codex-windows-sandbox-service.exe",@"resources\rg.exe"
    },Same);
    public sealed class Receipt {
        public string source {get;set;}
        public string version {get;set;}
        public string etag {get;set;}
        public string sha256 {get;set;}
        public long bytes {get;set;}
        public string modified {get;set;}
    }
    private sealed class Failure : Exception {
        internal Failure(string text) : base(text) {}
    }
    static void Check(bool ok,string msg){if(!ok)throw new Failure(msg);}
    static void Guard(string p) {
        for(var d=new DirectoryInfo(Path.GetFullPath(p));d!=null;d=d.Parent)
            if(d.Exists)Check((d.Attributes&FileAttributes.ReparsePoint)==0,"官方资源目录不能使用重解析点。");
    }
    static void Regular(string p) {
        var a=File.GetAttributes(p);
        Check((a&(FileAttributes.Directory|FileAttributes.ReparsePoint))==0,"官方包或清单不是普通文件。");
    }
    static string Long(string p){return p.Length>=240&&!p.StartsWith(@"\\?\")?@"\\?\"+p:p;}
    static string Digest(Stream s){
        s.Position=0;
        using(var hash=SHA256.Create()){
            string result=BitConverter.ToString(hash.ComputeHash(s)).Replace("-","").ToLowerInvariant();
            s.Position=0;return result;
        }
    }

    // 首次安装可能已由用户或另一份安装器下载了文件，却没有配套索引。
    // 仅当官方实时标记、长度和已验签发布样本的完整摘要全部相符，才允许重建索引。
    // 换包后本条自动失效。不能单凭同名、同长度或本地记录降低签名要求。
    const long KnownSize=855231348L;
    const string KnownTag="\"0x8DF614B1C6697CB\"";
    const string KnownHash="d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912";
    static string phase="启动";
    static int item, length;
    static bool deferred;
    static void Phase(string s) {phase=s;item=0;length=0;}
    static bool Storage(Exception e){return e is IOException||e is UnauthorizedAccessException;}
    static bool Busy(Exception e){
        int code=e.HResult&65535;
        return Storage(e)&&(code==32||code==33||code==1224||code==5);
    }
    static T RetryFile<T>(Func<T> work){
        for(int n=0;;n++){
            try{return work();}
            catch(Exception ex){
                if(!Busy(ex)||n>=5)throw;
                Thread.Sleep(140*(1<<n));
            }
        }
    }
    // 只重试尚未创建的文件。已经写入的文件既不覆盖，也不把部分数据当作成功。
    static FileStream OpenOutput(string target) {
        return new FileStream(Long(target),FileMode.CreateNew,FileAccess.Write,FileShare.None,65536);
    }
    static void RemoveTemp(string file){
        // 只处理本次随机生成的下载和索引临时文件。清理失败不能遮住原本的错误。
        try{
            if(!File.Exists(file)||!Same.Equals(Path.GetDirectoryName(file),Cache))return;
            Guard(Cache);
            if(!Regex.IsMatch(Path.GetFileName(file),@"^(download-[0-9a-f]{32}\.msix|index-[0-9a-f]{32}\.json|last-check\.json[0-9a-f]{32}\.tmp)$"))return;
            if((File.GetAttributes(file)&(FileAttributes.Directory|FileAttributes.ReparsePoint))==0)File.Delete(file);
        }catch(IOException){}catch(UnauthorizedAccessException){}catch(Failure){}
    }
    static void OptionalCache(Action action,bool candidateReady){
        try{action();}
        catch(Exception ex){
            if(!candidateReady||!Storage(ex))throw;
            // 仅允许在候选界面已完整验签、逐块校验并提取后，跳过非必要缓存写入。
            deferred=true;
        }
    }
    static string Explain(Exception ex){
        int code=ex.HResult&65535;
        if(ex is Failure)return ex.Message;
        if(ex is WebException){
            var network=(WebException)ex;
            if(network.Status==WebExceptionStatus.Timeout)return "官方包网络请求超时，请检查网络或系统代理。";
            if(network.Status==WebExceptionStatus.ReceiveFailure)return "官方包传输中断，未取得完整数据。";
            return "无法连接 OpenAI 官方包地址，请检查网络、系统代理与证书。";
        }
        if(ex is PathTooLongException||code==206)return "路径过长，请改用更短的本地安装路径。";
        if(ex is UnauthorizedAccessException||code==5)return "当前用户没有所需的文件访问权限。请检查安装和缓存目录。";
        if(ex is EndOfStreamException)return "读取时数据提前结束，未取得完整的官方包。";
        if(ex is InvalidDataException)return "官方原包归档格式或压缩数据异常，不能提取。";
        if(ex is IOException){
            switch(code){
              case 32:case 33:case 1224:return "文件仍被其他程序占用。请关闭正在打开该文件的窗口，稍后重试。";
              case 39:case 112:case 1295:return "写入时磁盘空间或磁盘配额不足。请检查目标盘和缓存盘。";
              case 80:case 183:return "暂存位置已有同名文件，为避免覆盖已停止。";
              case 2:case 3:return "所需文件或临时目录不再存在。请检查路径和系统保护记录。";
              case 23:case 1392:return "磁盘读取或数据校验失败。请检查磁盘和官方包。";
              case 123:case 267:return "路径或目录名无效，请使用本地目录。";
              case 225:case 226:return "Windows 安全防护阻止了文件访问。请查看保护历史记录，勿关闭防护。";
              default:return "文件读写失败，请根据下方阶段和系统代码排查。";
            }
        }
        return "官方组件验证没有完成，请核对阶段和系统代码。";
    }
    static string Diagnostic(Exception e) {
        var where=phase+(item>0?"，第 "+item+" 项，路径 "+length+" 字符":"");
        return Explain(e)+" ["+where+" · 0x"+e.HResult.ToString("X8")+"]";
    }

    // 系统为该站点配置代理时遵循系统代理。仅 HTTPS、无凭据、无 Cookie，不接收其他站点的重定向。
    static HttpWebRequest Request(string method,int timeout) {
        var req=(HttpWebRequest)WebRequest.Create(Endpoint);
        req.Method=method;req.AllowAutoRedirect=false;req.KeepAlive=false;
        req.UseDefaultCredentials=false;req.Credentials=null;req.PreAuthenticate=false;
        req.Proxy=WebRequest.GetSystemWebProxy();
        req.Timeout=timeout;req.ReadWriteTimeout=timeout;
        req.UserAgent="CodexStudio-Official-X64/1";
        req.Headers[HttpRequestHeader.AcceptEncoding]="identity";
        req.CachePolicy=new System.Net.Cache.RequestCachePolicy(System.Net.Cache.RequestCacheLevel.NoCacheNoStore);
        return req;
    }
    sealed class NoRanges : Exception {}
    sealed class Remote {
        internal long Size;
        internal string Tag;
        internal bool Ranges;
    }
    static Remote Head() {
        for(int i=0;;i++){
            try { return Probe(); }
            catch(WebException ex){
                if(ex.Response!=null)ex.Response.Close();
                if(i>=2)throw;
                Thread.Sleep(600*(i+1));
            }
        }
    }
    static Remote Probe() {
        using(var res=(HttpWebResponse)Request("HEAD",16000).GetResponse()){
            Check(res.StatusCode==HttpStatusCode.OK&&res.ResponseUri==Endpoint,"官方安装包元数据地址异常。");
            var tag=res.Headers[HttpResponseHeader.ETag];
            Check(res.ContentLength>0&&res.ContentLength<Limit,"官方安装包大小异常。");
            Check(!String.IsNullOrEmpty(tag)&&tag.Length<256&&Regex.IsMatch(tag,"^\"[\\x21\\x23-\\x7E]+\"$"),
                "官方安装包缺少有效的文件标记。");
            return new Remote{Size=res.ContentLength,Tag=tag,Ranges=Same.Equals(res.Headers["Accept-Ranges"],"bytes")};
        }
    }
    static void PieceTo(FileStream file,Remote remote,long first,long last,bool partial,Stopwatch watch) {
        long cursor=first;
        for(int attempt=0;attempt<5;attempt++){
            Check(watch.Elapsed.TotalMinutes<28,"官方安装包下载超时。");
            try{
                var q=Request("GET",45000);
                q.Headers[HttpRequestHeader.IfMatch]=remote.Tag;
                if(partial)q.AddRange(cursor,last);
                using(var res=(HttpWebResponse)q.GetResponse()){
                    Check(res.ResponseUri==Endpoint&&res.Headers[HttpResponseHeader.ETag]==remote.Tag,
                        "下载期间官方安装包已更新，请重试。");
                    if(partial){
                        if(res.StatusCode==HttpStatusCode.OK&&res.ContentLength==remote.Size)throw new NoRanges();
                        Check(res.StatusCode==HttpStatusCode.PartialContent&&
                              res.Headers["Content-Range"]=="bytes "+cursor+"-"+last+"/"+remote.Size,
                              "官方资源分段范围与请求不匹配。");
                    }else Check(res.StatusCode==HttpStatusCode.OK,"官方安装包下载未完成。");
                    Check(res.ContentLength==last-cursor+1,"官方资源长度不匹配。");
                    using(var input=res.GetResponseStream()){
                        var buffer=new byte[256*1024];
                        while(cursor<=last){
                            if(watch.Elapsed.TotalMinutes>=28)throw new Failure("官方安装包下载超时。");
                            int got;
                            try{got=input.Read(buffer,0,(int)Math.Min((long)buffer.Length,last-cursor+1));}
                            catch(IOException ex){throw new WebException("原包数据流中断。",ex,WebExceptionStatus.ReceiveFailure,null);}
                            if(got==0)throw new EndOfStreamException();
                            lock(file){file.Position=cursor;file.Write(buffer,0,got);}
                            cursor+=got;
                        }
                    }
                }
                return;
            }catch(Exception ex){
                var fault=ex as WebException;
                if(fault!=null&&fault.Response!=null)fault.Response.Close();
                if((fault==null&&!(ex is EndOfStreamException))||attempt==4)throw;
                if(!partial)cursor=first;
                Thread.Sleep(400*(attempt+1));
            }
        }
    }
    static void Download(Remote remote,string pending) {
        var watch=Stopwatch.StartNew();
        var disk=new DriveInfo(Path.GetPathRoot(pending));
        Check(disk.AvailableFreeSpace>remote.Size+128L*1024*1024,"缓存目录所在磁盘空间不足。");
        Phase("创建下载文件");
        using(var file=RetryFile(()=>new FileStream(pending,FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None))){
            file.SetLength(remote.Size);
            Phase("接收官方包数据");
            if(remote.Ranges){
                int count=checked((int)((remote.Size+Piece-1)/Piece));
                try{
                    Parallel.For(0,count,new ParallelOptions{MaxDegreeOfParallelism=6},i=>{
                        long at=(long)i*Piece;
                        PieceTo(file,remote,at,Math.Min(remote.Size-1,at+Piece-1),true,watch);
                    });
                }catch(AggregateException ex){
                    if(!ex.Flatten().InnerExceptions.All(x=>x is NoRanges||x is EndOfStreamException||
                        (x is WebException&&((WebException)x).Status==WebExceptionStatus.ReceiveFailure)))throw;
                    // 部分代理声称支持分段却返回整包，不能把它拼进分段结果。完整重读仍核对标记和长度。
                    Phase("完整重读官方包");
                    PieceTo(file,remote,0,remote.Size-1,false,watch);
                }
            }else PieceTo(file,remote,0,remote.Size-1,false,watch);
            Phase("写入下载文件");file.Flush(true);
        }
    }

    // 让 Windows 使用系统信任库验证包签名，并在启动前分别核对两个主要可执行文件的 OpenAI 签名。
    static void Signatures(string file,string directory) {
        string ps=Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe");
        string script=@"$ErrorActionPreference='Stop'
if($env:STUDIO_SIGNED_PACKAGE) {
  $sig=Get-AuthenticodeSignature -LiteralPath $env:STUDIO_SIGNED_PACKAGE
  if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -ne 'CN=50BDFD77-8903-4850-9FFE-6E8522F64D5B' -or $sig.SignerCertificate.Issuer -notmatch '(^|, )O=Microsoft Corporation(,|$)'){exit 7}
} else {
  foreach($rel in 'ChatGPT.exe','resources\skydive\Skydive.exe') {
    $sig=Get-AuthenticodeSignature -LiteralPath (Join-Path $env:STUDIO_SIGNED_APP $rel)
    if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '(^|, )O=\x22?OpenAI(?:[ ,]|$)'){exit 8}
  }
}
Write-Output 'VERIFIED'";
        var start=new ProcessStartInfo(ps,"-NoLogo -NoProfile -NonInteractive -Command \""+script+"\""){
            UseShellExecute=false,CreateNoWindow=true,RedirectStandardOutput=true,RedirectStandardError=true,
            WorkingDirectory=Environment.SystemDirectory
        };
        start.EnvironmentVariables["PSModulePath"]=Path.Combine(Path.GetDirectoryName(ps),"Modules");
        start.EnvironmentVariables.Remove("STUDIO_SIGNED_PACKAGE");
        start.EnvironmentVariables.Remove("STUDIO_SIGNED_APP");
        if(file!=null)start.EnvironmentVariables["STUDIO_SIGNED_PACKAGE"]=file;
        else start.EnvironmentVariables["STUDIO_SIGNED_APP"]=directory;
        using(var proc=Process.Start(start)){
            var output=proc.StandardOutput.ReadToEndAsync();
            var error=proc.StandardError.ReadToEndAsync();
            if(!proc.WaitForExit(90000)){
                throw new Failure("验证官方数字签名超时，请检查系统时间和证书信任状态。");
            }
            Check(proc.ExitCode==0&&output.Wait(3000)&&error.Wait(3000)&&output.Result.Trim()=="VERIFIED",
                  file==null?"官方窗口或 Skydive 的 OpenAI 签名验证失败。":"官方 MSIX 包未通过 Windows 发行签名校验。");
        }
    }
    static XDocument Xml(Stream input) {
        var cfg=new XmlReaderSettings{DtdProcessing=DtdProcessing.Prohibit,XmlResolver=null,MaxCharactersInDocument=16000000};
        using(var r=XmlReader.Create(input,cfg))return XDocument.Load(r,LoadOptions.None);
    }
    static string SafeName(string name) {
        Check(!String.IsNullOrWhiteSpace(name)&&name.Length<1024&&!Path.IsPathRooted(name)&&
              !name.Contains(":")&&!name.Contains("/")&&!name.Contains("\0"),"官方包包含无效文件名。");
        foreach(string component in name.Split('\\')){
            Check(component.Length>0&&component.Length<=255&&!component.EndsWith(".")&&!component.EndsWith(" ")&&
                  component.IndexOfAny(Path.GetInvalidFileNameChars())<0&&
                  !Regex.IsMatch(component,@"^(?:con|prn|nul|aux|com[0-9]|lpt[0-9])(?:\.|$)",RegexOptions.IgnoreCase|RegexOptions.CultureInvariant),
                  "官方包包含不安全的路径。");
        }
        return name;
    }
    static string Decode(string raw) {
        // MSIX 的 ZIP 条目会将 @ 等字符做百分号转义，签名块表使用的是原始 Windows 名称。
        Check(!raw.Contains("\\")&&!Regex.IsMatch(raw,@"%(?:2f|5c|00)",RegexOptions.IgnoreCase),
            "官方包路径含有非法分隔符。");
        return SafeName(Uri.UnescapeDataString(raw).Replace('/','\\'));
    }
    static void VerifyEntry(ZipArchiveEntry entry,XElement row,Stream dest) {
        long count=(long)row.Attribute("Size");
        Check(count==entry.Length&&count>=0&&count<=Limit,"官方组件长度与块表不一致。");
        using(var input=entry.Open())
        using(var sha=SHA256.Create()){
            var buffer=new byte[65536];
            foreach(var block in row.Elements(BlockNs+"Block")){
                Check(count>0,"官方组件数据块数量异常。");
                int used=0,need=(int)Math.Min(count,(long)buffer.Length);
                while(used<need){
                    int n=input.Read(buffer,used,need-used);
                    Check(n>0,"官方组件已截断。");used+=n;
                }
                string value=Convert.ToBase64String(sha.ComputeHash(buffer,0,used));
                Check(String.Equals(value,(string)block.Attribute("Hash"),StringComparison.Ordinal),"官方组件未通过分块校验。");
                dest.Write(buffer,0,used);count-=used;
            }
            Check(count==0&&input.ReadByte()==-1,"官方组件与签名块表不一致。");
        }
    }
    static string ReadPackage(FileStream stream,string destination){
        using(var archive=new ZipArchive(stream,ZipArchiveMode.Read,true)){
            Check(archive.Entries.Count>0&&archive.Entries.Count<50000,"官方包文件数异常。");
            var entries=new Dictionary<string,ZipArchiveEntry>(Same);
            foreach(var f in archive.Entries){
                string key=Decode(f.FullName);
                Check(!entries.ContainsKey(key),"官方包内含重名文件。");
                entries.Add(key,f);
            }
            Check(entries.ContainsKey("AppxSignature.p7x")&&entries.ContainsKey("AppxManifest.xml")&&
                  entries.ContainsKey("AppxBlockMap.xml")&&entries["AppxBlockMap.xml"].Length<=16000000,"未找到 MSIX 签名或文件清单。");
            XDocument map;
            using(var s=entries["AppxBlockMap.xml"].Open())map=Xml(s);
            Check(map.Root.Name==BlockNs+"BlockMap"&&
                (string)map.Root.Attribute("HashMethod")=="http://www.w3.org/2001/04/xmlenc#sha256","官方包不使用预期的 SHA-256 块表。");
            var rows=new Dictionary<string,XElement>(Same);
            long total=0;
            foreach(var row in map.Root.Elements(BlockNs+"File")){
                string rel=SafeName((string)row.Attribute("Name"));
                Check(!rows.ContainsKey(rel)&&entries.ContainsKey(rel),"官方包清单和实际文件不一致。");
                rows.Add(rel,row);
                total=checked(total+entries[rel].Length);
            }
            Check(total<=6500L*1024*1024&&rows.ContainsKey("AppxManifest.xml")&&
                entries["AppxManifest.xml"].Length<1024*1024,"官方包展开大小或标识文件异常。");
            XDocument manifest;
            using(var bytes=new MemoryStream()){
                VerifyEntry(entries["AppxManifest.xml"],rows["AppxManifest.xml"],bytes);
                bytes.Position=0;manifest=Xml(bytes);
            }
            XNamespace ns="http://schemas.microsoft.com/appx/manifest/foundation/windows10";
            var identity=manifest.Root.Element(ns+"Identity");
            Check(manifest.Root.Name==ns+"Package"&&identity!=null&&(string)identity.Attribute("Name")=="OpenAI.Codex"&&
              (string)identity.Attribute("ProcessorArchitecture")=="x64"&&
              Same.Equals((string)identity.Attribute("Publisher"),Publisher),"官方包产品、发布者或 x64 架构不符合要求。");
            var version=(string)identity.Attribute("Version");
            Version parsed;
            Check(Version.TryParse(version,out parsed)&&parsed.Revision>=0&&parsed.ToString(4)==version,"官方包的版本号无效。");
            foreach(string name in new[]{@"app\ChatGPT.exe",@"app\resources\skydive\Skydive.exe",
                 @"app\resources\app.asar",@"app\resources\webview.asar",@"app\resources\owl-app.ini"})
                Check(rows.ContainsKey(name)&&entries[name].Length>0,"官方桌面组件不完整。");
            if(destination!=null){
                Phase("提取官方组件");
                string prefix=destination.TrimEnd('\\')+"\\";
                foreach(var pair in rows){
                    if(!pair.Key.StartsWith(@"app\",StringComparison.OrdinalIgnoreCase))continue;
                    string rel=SafeName(pair.Key.Substring(4));
                    if(Pinned.Contains(rel))continue;
                    Check(!Same.Equals(rel,"studio-version.json"),"官方包不能覆盖本地安装记录。");
                    string target=Path.GetFullPath(Path.Combine(destination,rel));
                    Check(target.StartsWith(prefix,StringComparison.OrdinalIgnoreCase),"官方文件超出候选目录。");
                    item++;length=target.Length;
                    var parent=Path.GetDirectoryName(target);
                    RetryFile(()=>Directory.CreateDirectory(Long(parent)));
                    Guard(parent);
                    using(var output=RetryFile(()=>OpenOutput(target)))
                        VerifyEntry(entries[pair.Key],pair.Value,output);
                }
                Phase("核验桌面组件签名");Signatures(null,destination);
            }
            return version;
        }
    }

    static Receipt Cached() {
        if(!File.Exists(Index)||!File.Exists(Local))return null;
        Regular(Local);Regular(Index);
        try{
            if(new FileInfo(Index).Length>32768)return null;
            var record=Json.Deserialize<Receipt>(File.ReadAllText(Index,Utf8));
            Version version;
            if(record==null||record.source!=Channel||!Version.TryParse(record.version,out version)||version.Revision<0||
               record.bytes!=new FileInfo(Local).Length||record.bytes<=0||record.bytes>Limit||
               !Regex.IsMatch(record.sha256??"","^[a-f0-9]{64}$")||String.IsNullOrEmpty(record.etag))return null;
            return record;
        }catch(ArgumentException){return null;}
        catch(InvalidOperationException){return null;}
    }
    static void Replace(string pending,string current) {
        RetryFile(()=>{
            if(File.Exists(current)){Regular(current);File.Replace(pending,current,null);}
            else File.Move(pending,current);
            return true;
        });
    }
    static Receipt Inspect(string file,string output,string tag,Version current,bool initial) {
        Phase("打开官方包");Regular(file);
        using(var input=RetryFile(()=>new FileStream(file,FileMode.Open,FileAccess.Read,FileShare.Read))){
            Check(input.Length>0&&input.Length<Limit,"官方包体积异常。");
            Phase("核验 MSIX 签名");Signatures(file,null);
            Phase("核验清单与块表");string version=ReadPackage(input,null);
            Version candidate=new Version(version);
            if(initial&&current!=null)
                Check(candidate>=current,"官方原包早于现在的桌面版本，已保留现有版本。");
            if(initial||current==null||candidate>current){
                if(output!=null){
                    input.Position=0;
                    Check(ReadPackage(input,output)==version,"官方包内容发生变化。");
                }
            }
            Phase("核对完整文件摘要");
            return new Receipt{source=Channel,version=version,bytes=input.Length,etag=tag,sha256=Digest(input)};
        }
    }
    static string Stamp(string file) {
        return File.GetLastWriteTimeUtc(file).Ticks.ToString(System.Globalization.CultureInfo.InvariantCulture);
    }
    static void Remember(Receipt record){
        string staging=Path.Combine(Cache,"index-"+Guid.NewGuid().ToString("N")+".json");
        try {
            record.modified=Stamp(Local);
            File.WriteAllText(staging,Json.Serialize(record),Utf8);
            Replace(staging,Index);
        }finally{RemoveTemp(staging);}
    }
    static bool online;
    static void SaveStatus(bool ok,string note,Receipt receipt){
        if(!online)return;
        try{
            Guard(Cache);
            var file=Path.Combine(Cache,"last-check.json");
            string last=null;
            if(File.Exists(file)){
                Regular(file);
                if(new FileInfo(file).Length<4096){
                    var old=Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file,Utf8));
                    if(old!=null&&old.ContainsKey("success"))last=old["success"] as string;
                }
            }
            string now=DateTime.UtcNow.ToString("o");
            string staging=file+Guid.NewGuid().ToString("N")+".tmp";
            try{
                File.WriteAllText(staging,Json.Serialize(new {checkedAt=now,success=ok?now:last,
                    state=ok?"ok":"failed",version=receipt==null?null:receipt.version,note=note}),Utf8);
                Replace(staging,file);
            }finally{RemoveTemp(staging);}
        }catch{}
    }
    static void Result(Receipt receipt,bool changed,string status) {
        if(deferred)status="官方组件已完整验证。缓存文件暂时无法更新，下次可能重新下载。";
        if(receipt!=null)SaveStatus(true,status,receipt);
        Console.WriteLine(Json.Serialize(new {ok=true,changed=changed,package=receipt,status=status,cacheDeferred=deferred}));
    }
    static string Destination(string p) {
        string dest=Path.GetFullPath(p).TrimEnd('\\');
        Check(Regex.IsMatch(dest,@"^[A-Za-z]:\\")&&(Regex.IsMatch(Path.GetFileName(dest),@"^\.studio-(stage|source)-[0-9a-f]{16}$")||
              (Regex.IsMatch(Path.GetFileName(dest),@"^\.cs-ui-[0-9a-f]{12}$")&&
               Regex.IsMatch(Path.GetFileName(Path.GetDirectoryName(dest)),@"^\.cs-new-[0-9a-f]{12}$")))&&
              Directory.Exists(dest)&&!Directory.EnumerateFileSystemEntries(dest).Any(),"仅能将官方包解压到空的独立候选目录。");
        Guard(dest);
        return dest;
    }
    static void Run(string[] args) {
        Check(args.Length>0,"请传入官方界面操作。");
        string cmd=args[0];
        if(cmd=="inspect"&&args.Length==2){
            var inspected=Inspect(Path.GetFullPath(args[1]),null,null,null,false);
            Result(inspected,false,"已核验官方包身份和签名。");return;
        }
        bool background=cmd=="prefetch",initial=cmd=="install",local=cmd=="ready";
        Check(background?args.Length==1:((initial||local||cmd=="manual")&&args.Length==3),"官方界面操作参数错误。");
        string output=background?null:Destination(args[1]);
        Version current=null;
        if(!background&&args[2]!="-")
            Check(Version.TryParse(args[2],out current)&&current.Revision>=0,"已装界面版本号不正确。");
        Check(background||initial||current!=null,"缺少已装界面的版本号。");
        Phase("准备官方包缓存");Guard(Cache);Directory.CreateDirectory(Cache);Guard(Cache);
        using(var mutex=new Mutex(false,@"Local\CodexStudio-Official-X64-01774")){
            bool locked=false;
            try{
                try{locked=mutex.WaitOne(local||background?0:120000);}catch(AbandonedMutexException){locked=true;}
                if(!locked){
                    if(local||background){Result(null,false,"官方界面正在下载，暂时使用当前版本。");return;}
                    throw new Failure("另一个进程仍在下载官方包，请稍后重试。");
                }
                Phase("读取本地缓存");
                Receipt prior=null;
                try{prior=RetryFile(()=>Cached());}
                catch(Exception ex){
                    // 启动阶段读不到缓存时保留已装窗口，不会把其他目录当成候选原包。
                    if(!Storage(ex)||local)throw;
                }
                if(local){
                    if(prior==null||new Version(prior.version)<=current){
                        Result(prior,false,"暂无已就绪的新界面。");return;
                    }
                    Phase("核对已下载原包");
                    using(var held=RetryFile(()=>File.OpenRead(Local))){
                        Check(Digest(held)==prior.sha256,"已缓存原包需要重新下载。");
                        var signed=Inspect(Local,output,prior.etag,current,false);
                        Check(signed.version==prior.version&&signed.sha256==prior.sha256,"已缓存的原包与清单不一致。");
                        Result(signed,true,"已读取通过校验的官方新版。");return;
                    }
                }
                online=true;
                Phase("在线确认版本");
                Remote head=Head();
                bool known=head.Tag==KnownTag&&head.Size==KnownSize;
                bool same=prior!=null&&prior.etag==head.Tag&&prior.bytes==head.Size&&(!known||prior.sha256==KnownHash);
                if(same||(known&&File.Exists(Local))){
                    Phase("读取官方包缓存");
                    Regular(Local);
                    if(same&&background&&prior.modified==Stamp(Local)){
                        Result(prior,false,"官方文件标记、长度和修改时间均未变化，已跳过重复扫描。");return;
                    }
                    FileStream localStream=null;
                    try{localStream=RetryFile(()=>File.OpenRead(Local));}
                    catch(Exception ex){
                        // 无法共享读取缓存时，仍然可以下载到独立临时文件并完成全部校验。
                        if(!Storage(ex)||background)throw;
                    }
                    if(localStream!=null)using(var held=localStream){
                        string expected=known?KnownHash:prior.sha256;
                        if(held.Length==head.Size&&Digest(held)==expected){
                            if(background&&same){
                                Phase("保存缓存索引");Remember(prior);
                                Result(prior,false,"官方缓存已重新核验。");return;
                            }
                            var checkedPackage=Inspect(Local,output,head.Tag,current,initial);
                            Check(checkedPackage.sha256==expected,"官方原包缓存发生变化。");
                            if(prior!=null&&new Version(checkedPackage.version)<new Version(prior.version))
                                throw new Failure("官方原包版本回退，保留已缓存的版本。");
                            Phase("保存缓存索引");
                            // 已有有效且时间戳吻合的索引时不改它，防止与后台扫描的只读句柄冲突。
                            if(!same||prior.modified!=Stamp(Local)||prior.version!=checkedPackage.version)
                                OptionalCache(()=>Remember(checkedPackage),output!=null&&(initial||current==null||new Version(checkedPackage.version)>current));
                            Result(checkedPackage,initial||(!background&&new Version(checkedPackage.version)>current),
                                same?"已在线确认并验证缓存的官方原包。":"已核对现有官方包与当前发布样本，无需重复下载。");
                            return;
                        }
                    }
                }
                string id=Guid.NewGuid().ToString("N");
                string pending=Path.Combine(Cache,"download-"+id+".msix");
                string manifest=Path.Combine(Cache,"index-"+id+".json");
                try{
                    Phase("下载官方原包");
                    Download(head,pending);
                    var next=Inspect(pending,output,head.Tag,current,initial);
                    Check(next.bytes==head.Size,"官方包下载不完整。");
                    if(known)Check(next.sha256==KnownHash,"当前官方包与已核验版本的完整摘要不一致。");
                    if(prior!=null&&new Version(next.version)<new Version(prior.version))
                        throw new Failure("官方原包版本回退，保留已缓存的版本。");
                    Phase("发布缓存副本");
                    OptionalCache(()=>{
                        next.modified=Stamp(pending);
                        File.WriteAllText(manifest,Json.Serialize(next),Utf8);
                        Replace(pending,Local);
                        Phase("发布缓存索引");
                        Replace(manifest,Index);
                    },output!=null&&(initial||current==null||new Version(next.version)>current));
                    Result(next,initial||(!background&&new Version(next.version)>current),"已下载并核验 OpenAI 最新 x64 原包。");
                }finally{
                    RemoveTemp(pending);
                    RemoveTemp(manifest);
                }
            }finally{if(locked)mutex.ReleaseMutex();}
        }
    }
    public static int Main(string[] args) {
        AppContext.SetSwitch("Switch.System.IO.UseLegacyPathHandling",false);
        AppContext.SetSwitch("Switch.System.IO.BlockLongPaths",false);
        Console.OutputEncoding=Utf8;
        ServicePointManager.SecurityProtocol=SecurityProtocolType.Tls12;
        ServicePointManager.DefaultConnectionLimit=10;
        try{Run(args);return 0;}
        catch(Exception ex){
            var aggregate=ex as AggregateException;
            if(aggregate!=null)ex=aggregate.Flatten().InnerExceptions.First();
            string message=Diagnostic(ex);
            SaveStatus(false,message,null);
            Console.WriteLine(Json.Serialize(new {ok=false,error=message,code=ex.HResult.ToString("X8"),phase=phase}));
            return 10;
        }
    }
}
