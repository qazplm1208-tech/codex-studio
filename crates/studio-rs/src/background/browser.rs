//! 专属无界面实例，仅访问本次创建的页。控制接口只收结构化操作，网页不能提供要执行的代码。
use super::pipe::Pipe;
use crate::{Res, V, json, string};
use std::time::{Duration, Instant};

fn address(raw: &str) -> Res<url::Url> {
    if raw.len() > 4096
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("网页地址格式不正确。".into());
    }
    let u = url::Url::parse(raw).map_err(|_| "请提供完整网页地址。")?;
    if !matches!(u.scheme(), "http" | "https")
        || u.host().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("仅支持未嵌入凭据的 HTTP(S) 网页。".into());
    }
    Ok(u)
}

pub(super) struct Browser {
    pipe: Pipe,
    loader: String,
    world: i64,
    name: String,
}
impl Browser {
    pub fn open(raw: &str, check: &impl Fn() -> Res<()>, reclaim: bool) -> Res<Self> {
        let url = address(raw)?;
        let mut pipe = Pipe::new(reclaim)?;
        check()?;
        // 临时浏览器没有用户的站点授权。显式拒绝网页经权限接口访问剪贴板、设备和通知。
        for name in [
            "clipboard-read",
            "clipboard-write",
            "notifications",
            "geolocation",
            "microphone",
            "camera",
        ] {
            pipe.call(
                "Browser.setPermission",
                json!({"permission":{"name":name},"setting":"denied"}),
            )?;
        }
        pipe.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        check()?;
        let result = pipe.call("Page.navigate", json!({"url":url.as_str()}))?;
        if result["errorText"].is_string() || result["isDownload"] == true {
            return Err("网页无法加载或请求下载，已停止。".into());
        }
        Ok(Self {
            pipe,
            loader: String::new(),
            world: 0,
            name: format!("studio-{}", crate::id()),
        })
    }
    fn frame(&mut self) -> Res<bool> {
        let tree = self.pipe.call("Page.getFrameTree", json!({}))?;
        let f = &tree["frameTree"]["frame"];
        if f["url"] == "about:blank" {
            return Ok(false);
        }
        address(string(&f["url"]))?;
        let loader = f["loaderId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("文档标识不可用。")?;
        if loader != self.loader {
            let world = self.pipe.call(
                "Page.createIsolatedWorld",
                json!({"frameId":f["id"],"worldName":self.name}),
            )?;
            self.world = world["executionContextId"]
                .as_i64()
                .ok_or("无法隔离网页脚本。")?;
            self.loader = loader.to_owned();
        }
        Ok(true)
    }
    fn evaluate(&mut self, args: &V) -> Res<V> {
        let mut r = self.pipe.call(
            "Runtime.callFunctionOn",
            json!({
                "functionDeclaration":include_str!("snapshot.js"),"executionContextId":self.world,
                "arguments":[{"value":args}],"returnByValue":true,"silent":true
            }),
        )?;
        if !r["result"]["value"].is_object() || r["exceptionDetails"].is_object() {
            return Err("网页没有返回可用状态，请重新读取。".into());
        }
        let value = r["result"]["value"].take();
        if let Some(reason) = value["error"].as_str() {
            return Err(reason.chars().take(132).collect());
        }
        Ok(value)
    }
    pub fn inspect(&mut self, until: Instant, check: &impl Fn() -> Res<()>) -> Res<V> {
        loop {
            check()?;
            if self.frame()? {
                let v = self.evaluate(&json!({"action":"inspect"}))?;
                if v["pending"] != true {
                    return Ok(v);
                }
            }
            if Instant::now() >= until {
                return Err("页面尚未加载完成，请稍后再读。".into());
            }
            std::thread::sleep(Duration::from_millis(90))
        }
    }
    pub fn act(&mut self, args: &V) -> Res<()> {
        let result = self.evaluate(args)?;
        if result["done"] != true {
            return Err("页面变化中，请重新读取。".into());
        }
        Ok(())
    }
    pub fn picture(&mut self, args: &V) -> Res<String> {
        let info = self.evaluate(&json!({"action":"inspect"}))?;
        if info["doc"] != args["doc"] || info["blocked"] == true || info["truncated"] == true {
            return Err("页面变化、存在受保护内容或检查不完整，未截图。".into());
        }
        let mut params = json!({"format":"png","captureBeyondViewport":false,"fromSurface":true});
        if args["id"].is_string() && args["id"] != "" {
            let clip = self.evaluate(args)?;
            if clip["scale"] != 1 {
                return Err("无法确定控件范围。".into());
            }
            params["clip"] = clip;
        }
        let p = self.pipe.call("Page.captureScreenshot", params)?;
        let bytes = p["data"]
            .as_str()
            .filter(|s| s.starts_with("iVBORw0KGgo") && s.len() <= 2_500_000)
            .ok_or("图片不可用或过大，试试只截取单个控件。")?;
        Ok(format!("data:image/png;base64,{bytes}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web() {
        for bad in [
            "file:///test",
            "edge://flags",
            "data:,ok",
            "javascript:void(0)",
            "https://a:x@example.test/",
            "https://a\n.com",
        ] {
            assert!(super::address(bad).is_err())
        }
        assert!(super::address("https://example.test/页面").is_ok());
    }
}

#[cfg(test)]
mod real {
    use super::*;
    use std::io::{Read, Write};
    #[test]
    #[ignore = "启动本机独立 Edge，仅访问本次测试创建的回环服务器。"]
    fn headless_page() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.local_addr().unwrap());
        let reply = std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let _ = client.read(&mut [0; 2048]);
            let page = "<html><head><meta charset=utf-8></head><body><button onclick='document.title=123'>检查</button></body></html>";
            write!(client,"HTTP/1.1 200 OK\r\nContent-Type:text/html\r\nContent-Length:{}\r\nConnection:close\r\n\r\n{page}",page.len()).unwrap();
        });
        let mut b = Browser::open(&url, &|| Ok(()), false).unwrap();
        reply.join().unwrap();
        let limit = Instant::now() + Duration::from_secs(3);
        let first = b.inspect(limit, &|| Ok(())).unwrap();
        let mut target = first["controls"][0].clone();
        assert_eq!(target["label"], "检查");
        target["action"] = json!("click");
        target["doc"] = first["doc"].clone();
        b.act(&target).unwrap();
        assert_eq!(b.inspect(limit, &|| Ok(())).unwrap()["title"], "123");
        target["action"] = json!("clip");
        assert!(b.picture(&target).unwrap().len() > 128)
    }
}
