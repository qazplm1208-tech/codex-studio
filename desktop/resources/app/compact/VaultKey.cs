using System;
using System.IO;
using System.Text;
using System.Security.Cryptography;

// 只处理本应用生成的归档密钥。密钥由当前 Windows 用户的 DPAPI 保护，明文仅通过匿名管道交给本机进程。
static class VaultKey {
    static int Main() {
        if(!Console.IsOutputRedirected)return 3;
        byte[] key=null;
        try {
            string home=Environment.GetEnvironmentVariable("CODEX_STUDIO_LC_HOME");
            if (String.IsNullOrWhiteSpace(home)||!Path.IsPathRooted(home)||!Directory.Exists(home))return 2;
            var full=Path.GetFullPath(home);
            if((File.GetAttributes(full)&FileAttributes.ReparsePoint)!=0)return 2;
            var p=Path.Combine(full,"archive.key");
            byte[] entropy=Encoding.UTF8.GetBytes("CodexStudio.LiveCompact.v1");
            if(!File.Exists(p)) {
                key=new byte[32];
                using(var random=RandomNumberGenerator.Create())random.GetBytes(key);
                var enc=ProtectedData.Protect(key,entropy,DataProtectionScope.CurrentUser);
                string temp=p+"."+Guid.NewGuid().ToString("N");
                File.WriteAllBytes(temp,enc);
                try {File.Move(temp,p);} catch(IOException) {if(!File.Exists(p))throw;File.Delete(temp);}
                Array.Clear(key,0,key.Length);
            }
            if((File.GetAttributes(p)&FileAttributes.ReparsePoint)!=0||new FileInfo(p).Length>4096)return 2;
            key=ProtectedData.Unprotect(File.ReadAllBytes(p),entropy,DataProtectionScope.CurrentUser);
            if(key.Length!=32)return 2;
            using(var output=Console.OpenStandardOutput()) output.Write(key,0,key.Length);
            return 0;
        } catch {return 1;}
        finally { if(key!=null)Array.Clear(key,0,key.Length); }
    }
}
