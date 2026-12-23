using System;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Speech.Recognition;
using System.Speech.Synthesis;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

// 进程只在用户开始听写后启动。运行时使用本机 Windows 语音识别，不保存录音。
internal static class Dictation
{
    private static readonly object Gate = new object();
    private static readonly ManualResetEvent Finished = new ManualResetEvent(false);
    private static readonly ManualResetEvent Stop = new ManualResetEvent(false);
    private static volatile bool Cancelled;
    private static volatile bool Failed;
    private static int Count;
    private static readonly JavaScriptSerializer Json = new JavaScriptSerializer();
    private static void Write(string type, string text)
    {
        lock (Gate)
        {
            try { Console.WriteLine(Json.Serialize(new { type = type, text = text })); Console.Out.Flush(); }
            catch (IOException) { Cancelled = true; Stop.Set(); }
        }
    }
    private static void ReadControl()
    {
        try
        {
            string request = Console.ReadLine();
            Cancelled = request != "stop";
        }
        catch { Cancelled = true; }
        Stop.Set();
    }
    private static void Finish()
    {
        Write("done", Cancelled ? "cancelled" : "finished");
    }
    private static MemoryStream TestWave()
    {
        var memory = new MemoryStream();
        using (var voice = new SpeechSynthesizer())
        {
            voice.SelectVoiceByHints(VoiceGender.NotSet, VoiceAge.NotSet, 0, new CultureInfo("zh-CN"));
            voice.SetOutputToWaveStream(memory);
            voice.Speak("今天天气很好。");
            voice.SetOutputToNull();
        }
        memory.Position = 0;
        return memory;
    }
    public static int Main(string[] args)
    {
        Console.OutputEncoding = new UTF8Encoding(false);
        bool test = args.Length == 1 && args[0] == "--self-test";
        if (!test && (args.Length != 1 || args[0] != "--listen"))
        {
            Write("error","请在客户端中点击麦克风开始听写。");
            return 2;
        }
        try
        {
            var list = SpeechRecognitionEngine.InstalledRecognizers();
            var info = list.FirstOrDefault(x => x.Culture.Name == "zh-CN")
                ?? list.FirstOrDefault(x => x.Culture.Equals(CultureInfo.CurrentUICulture))
                ?? list.FirstOrDefault();
            if (info == null)
            {
                Write("error", "未安装可用的 Windows 语音识别语言包。");
                return 3;
            }
            using (var engine = new SpeechRecognitionEngine(info))
            using (var sample = test ? TestWave() : null)
            {
                engine.LoadGrammar(new DictationGrammar());
                engine.SpeechHypothesized += delegate(object src, SpeechHypothesizedEventArgs e)
                {
                    if (!Cancelled && e.Result != null) Write("partial",e.Result.Text);
                };
                engine.SpeechRecognized += delegate(object src, SpeechRecognizedEventArgs e)
                {
                    if (!Cancelled && e.Result != null && !String.IsNullOrWhiteSpace(e.Result.Text))
                    {
                        Interlocked.Increment(ref Count);
                        Write("text",e.Result.Text);
                    }
                };
                engine.RecognizeCompleted += delegate(object src, RecognizeCompletedEventArgs e)
                {
                    if (e.Error != null && !Cancelled)
                    {
                        Failed = true;
                        Write("error","识别被中断，请检查麦克风连接和系统语音设置。");
                    }
                    Finished.Set();
                };
                if (test) engine.SetInputToWaveStream(sample);
                else
                {
                    var thread = new Thread(ReadControl) { IsBackground = true };
                    thread.Start();
                    if (Stop.WaitOne(0)) { Finish(); return 0; }
                    engine.SetInputToDefaultAudioDevice();
                }
                engine.RecognizeAsync(RecognizeMode.Multiple);
                Write("ready",info.Culture.Name);
                int result=WaitHandle.WaitAny(new WaitHandle[] { Finished, Stop }, test ? 18000 : 180000);
                if (result != 0)
                {
                    if (Cancelled) engine.RecognizeAsyncCancel();
                    else engine.RecognizeAsyncStop();
                    if (!Finished.WaitOne(4000)) engine.RecognizeAsyncCancel();
                }
                engine.SetInputToNull();
            }
            Finish();
            return Failed || (test && Count==0) ? 4 : 0;
        }
        catch (Exception e)
        {
            if (test) Write("diagnostic",e.GetType().Name+" "+e.Message);
            Write("error", "无法启动本地听写，请检查 Windows 语音识别语言包、默认麦克风和桌面应用麦克风权限。");
            return 5;
        }
    }
}
