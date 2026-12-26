//! 由备用窗口取得当前会话经过应用服务合并的设置。只返回固定的听写参数，
//! 所有认证由已有的 Codex 语音客户端处理。不会把账户对象或 API 认证字段透传给子进程。
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

type Result<T> = std::result::Result<T, &'static str>;
const UNSUPPORTED: &str = "当前供应商不支持兼容听写，请在设置中选择 Windows 离线听写。";
const BAD_ROUTE: &str = "听写服务参数无效，请重新读取当前账户。";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub mode: String,
    pub label: String,
    binding: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    store: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint: Option<String>,
}

fn loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn gateway(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| "当前供应商未提供可用的转写地址。")?;
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || value.len() > 1900
        || (url.scheme() != "https" && !(url.scheme() == "http" && loopback(&url)))
    {
        return Err("听写网关必须为本机或 HTTPS 地址，且不能包含认证内容、查询参数或片段。");
    }
    Ok(url)
}

impl Route {
    fn local() -> Self {
        Self {
            mode: "local".into(),
            label: "Windows 离线".into(),
            binding: "local".into(),
            store: None,
            workspace: None,
            endpoint: None,
        }
    }

    // 仅将选中的后端允许的控制字段送入对应的匿名管道。
    pub fn header(&self, mode: &str) -> Result<Value> {
        if self.label.len() > 512 || self.binding.len() > 128 {
            return Err(BAD_ROUTE);
        }
        match (mode, self.mode.as_str()) {
            ("local", "local")
                if self.store.is_none() && self.workspace.is_none() && self.endpoint.is_none() =>
            {
                Ok(Value::Null)
            }
            ("once", "gateway") if self.store.is_none() && self.workspace.is_none() => {
                let href = gateway(self.endpoint.as_deref().ok_or(BAD_ROUTE)?)?;
                Ok(json!({"mode":"gateway","endpoint":href.as_str()}))
            }
            ("stream" | "once", "chatgpt") | ("once", "openai") if self.endpoint.is_none() => {
                let store = self.store.as_deref().ok_or(BAD_ROUTE)?;
                if !matches!(store, "file" | "keyring" | "auto") {
                    return Err(BAD_ROUTE);
                }
                let mut result = json!({"store":store});
                if let Some(id) = &self.workspace {
                    if self.mode != "chatgpt"
                        || id.is_empty()
                        || id.len() > 256
                        || id.chars().any(char::is_control)
                    {
                        return Err(BAD_ROUTE);
                    }
                    result["workspace"] = json!(id);
                }
                if mode == "once" {
                    result["mode"] = json!(self.mode)
                }
                Ok(result)
            }
            _ => Err(BAD_ROUTE),
        }
    }
}

pub fn select(
    choice: &str,
    provider: Option<&str>,
    config: &Value,
    requirements: &Value,
    account: &Value,
    providers: &Value,
) -> Result<Value> {
    let cfg = &config["config"];
    if cfg["features"]["in_app_dictation"] == false
        || requirements["requirements"]["featureRequirements"]["in_app_dictation"] == false
    {
        return Err("当前配置已关闭应用内听写。");
    }
    if !cfg.is_object() {
        return Err("没有可核对的当前会话配置，已停止听写。");
    }
    if choice == "local" {
        return Ok(json!({"type":"start","mode":"local","route":Route::local()}));
    }
    if !matches!(choice, "auto" | "stream" | "once" | "clip") {
        return Err("无法识别听写设置。");
    }
    let provider = provider
        .filter(|s| !s.is_empty())
        .or_else(|| cfg["model_provider"].as_str())
        .or_else(|| providers["defaultProviderId"].as_str())
        .unwrap_or("openai");
    let list = providers["data"]
        .as_array()
        .ok_or("未能核对当前模型供应商。")?;
    let entry = list.iter().find(|i| i["id"] == provider);
    let a = &account["account"];
    let workspace = account["workspaceRouting"]["chatgptAccountId"]
        .as_str()
        .map(String::from);
    let binding = hex::encode(Sha256::digest(
        json!([
            provider,
            account["userId"],
            a["type"],
            workspace,
            a["workspaceName"]
        ])
        .to_string(),
    ));
    let mut route = Route {
        binding,
        ..Route::local()
    };
    let mut mode = "once";
    let base = cfg["openai_base_url"].as_str().filter(|s| !s.is_empty());
    if provider == "openai"
        && entry.is_none_or(|e| e["settings"]["type"] == "openai")
        && base.is_none()
    {
        let store = cfg["cli_auth_credentials_store"].as_str().unwrap_or("file");
        if !matches!(store, "file" | "keyring" | "auto") {
            return Err("当前登录不可用于独立听写进程，请选择 Windows 离线听写。");
        }
        route.store = Some(store.to_string());
        match a["type"].as_str() {
            Some("chatgpt") => {
                for v in [
                    &cfg["chatgpt_base_url"],
                    &account["workspaceRouting"]["backendOrigin"],
                ] {
                    if v.is_null() || v == "" {
                        continue;
                    }
                    let ok = v
                        .as_str()
                        .and_then(|s| Url::parse(s).ok())
                        .is_some_and(|u| {
                            u.origin().ascii_serialization() == "https://chatgpt.com"
                                && u.username().is_empty()
                                && u.password().is_none()
                        });
                    if !ok {
                        return Err("当前使用自定义 ChatGPT 后端，已停止向其他服务发送录音。");
                    }
                }
                route.mode = "chatgpt".into();
                route.workspace = workspace;
                if matches!(choice, "stream" | "auto") {
                    mode = "stream"
                }
                route.label = if mode == "stream" {
                    "Codex 流式"
                } else {
                    "Codex 整段"
                }
                .into();
            }
            Some("apiKey") => {
                route.mode = "openai".into();
                route.label = "OpenAI API".into();
            }
            _ => return Err("请先登录或配置兼容转写服务，也可以选择本机离线听写。"),
        }
    } else {
        if entry.is_none() && provider != "openai" {
            return Err(UNSUPPORTED);
        }
        if !entry.is_some_and(|e| e["settings"]["type"] == "customGateway")
            && !(provider == "openai" && base.is_some())
        {
            return Err(UNSUPPORTED);
        }
        let endpoint = entry
            .and_then(|e| e["baseUrl"].as_str())
            .or(base)
            .ok_or(UNSUPPORTED)?;
        let url = gateway(endpoint)?;
        let auth = entry.and_then(|e| e["settings"]["auth"]["mode"].as_str());
        if !loopback(&url) && auth.is_some_and(|v| v != "none") {
            return Err("远程网关要求独立认证，请使用已配置的本机代理或选择离线听写。");
        }
        route.mode = "gateway".into();
        route.label = format!("API · {}", url.host_str().unwrap_or(""));
        route.endpoint = Some(url.to_string());
    }
    route.header(mode)?;
    Ok(json!({"type":"start","mode":mode,"route":route}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_binding() {
        let cfg = json!({"config":{"model_provider":"openai","cli_auth_credentials_store":"file"}});
        let who = json!({"account":{"type":"chatgpt","workspaceName":"本地测试"},"workspaceRouting":{"chatgptAccountId":"test-workspace"}});
        let list = json!({"data":[{"id":"openai","settings":{"type":"openai"}}]});
        let req = select("stream", None, &cfg, &Value::Null, &who, &list).unwrap();
        assert_eq!(req["mode"], "stream");
        let route: Route = serde_json::from_value(req["route"].clone()).unwrap();
        assert_eq!(
            route.header("stream").unwrap(),
            json!({"store":"file","workspace":"test-workspace"})
        );
        assert_eq!(
            select("clip", None, &cfg, &Value::Null, &who, &list).unwrap()["mode"],
            "once"
        );
        let api = json!({"account":{"type":"apiKey"}});
        assert_eq!(
            select("auto", None, &cfg, &Value::Null, &api, &list).unwrap()["mode"],
            "once"
        );
        let block = json!({"requirements":{"featureRequirements":{"in_app_dictation":false}}});
        assert!(select("local", None, &cfg, &block, &who, &list).is_err());
        assert!(select("stream", Some("other"), &cfg, &Value::Null, &who, &list).is_err());
        let custom = json!({"config":{"chatgpt_base_url":"https://invalid.example/" }});
        assert!(select("stream", None, &custom, &Value::Null, &who, &list).is_err());
    }

    #[test]
    fn gateway_uses_no_cloud_credentials() {
        let cfg = json!({"config":{"model_provider":"test"}});
        let list = json!({"data":[{"id":"test","baseUrl":"http://localhost:1777/v1","settings":{"type":"customGateway"}}]});
        let req = select("auto", None, &cfg, &Value::Null, &Value::Null, &list).unwrap();
        let route: Route = serde_json::from_value(req["route"].clone()).unwrap();
        assert_eq!(
            route.header("once").unwrap(),
            json!({"mode":"gateway","endpoint":"http://localhost:1777/v1"})
        );
        assert!(route.header("stream").is_err());
        for invalid in [
            "http://invalid.example/v1",
            "https://invalid.example/v1?q=1",
            "https://invalid.example/v1#abc",
            "https://user@invalid.example/",
        ] {
            assert!(gateway(invalid).is_err());
        }
    }
}
