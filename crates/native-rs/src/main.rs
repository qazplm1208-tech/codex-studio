#![recursion_limit = "256"]
// Studio 官方界面入口。应用服务直接调用 0.177.4 的库，其余子命令交给相邻的固定版 CLI。
mod studio_app;
mod probe;
mod probe_tasks;
use clap::Parser;
use codex_app_server::{
    AppServerCodeModeHostArgs, AppServerRuntimeOptions, AppServerTransport, PluginMcpLaunchArgs,
    RemoteControlStartupMode, run_main_with_transport_options,
};
use codex_arg0::{Arg0DispatchPaths, arg0_dispatch_or_else};
use codex_config::LoaderOverrides;
use codex_features::is_known_feature_key;
use codex_protocol::protocol::SessionSource;
use codex_utils_cli::CliConfigOverrides;
use codex_websocket_auth::WebsocketAuthArgs;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Parser)]
#[command(version, name = "codex app-server")]
struct NativeServer {
    #[command(flatten)]
    config: CliConfigOverrides,
    #[arg(long = "enable", value_name = "FEATURE")]
    enable: Vec<String>,
    #[arg(long = "disable", value_name = "FEATURE")]
    disable: Vec<String>,
    #[arg(long)]
    cloud_skills_snapshot: Option<PathBuf>,
    #[command(flatten)]
    code_mode_host: AppServerCodeModeHostArgs,
    #[arg(long, default_value = AppServerTransport::DEFAULT_LISTEN_URL)]
    listen: AppServerTransport,
    #[arg(long, conflicts_with = "listen")]
    stdio: bool,
    #[command(flatten)]
    auth: WebsocketAuthArgs,
    #[arg(long)]
    strict_config: bool,
    #[arg(long, hide = true)]
    remote_control: bool,
    #[arg(long, hide = true)]
    managed_daemon: bool,
    #[arg(long)]
    analytics_default_enabled: bool,
    #[command(flatten)]
    plugin_mcp_launch: PluginMcpLaunchArgs,
}

// 只识别首个子命令。配置值、用户问题和辅助命令中出现相同词时不改变调用目标。
fn server_index(args: &[OsString]) -> Option<usize> {
    let mut i = 1;
    while let Some(arg) = args.get(i) {
        match arg.to_str()? {
            "-c" | "--config" | "--enable" | "--disable" => i += 2,
            "--strict-config" => i += 1,
            v if v.starts_with("--config=") || v.starts_with("--enable=")
                || v.starts_with("--disable=") || (v.starts_with("-c") && v.len() > 2) => i += 1,
            "app-server" => {
                if matches!(args.get(i + 1).and_then(|s| s.to_str()),
                    Some("proxy" | "daemon" | "generate-ts" | "generate-json-schema" | "generate-internal-json-schema")) {
                    return None;
                }
                if args[i + 1..].iter().any(|s| s == "--print-startup-config" || s == "--startup-oauth") {
                    return None;
                }
                return Some(i);
            }
            _ => return None,
        }
    }
    None
}

fn stock(args: &[OsString]) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?.with_file_name("codex.exe");
    let mut cmd = Command::new(&exe);
    cmd.args(&args[1..])
        .env("CODEX_CLI_PATH", &exe)
        .env("CODEX_APP_RUNTIME_CLI_PATH", &exe)
        .env_remove("CODEX_STUDIO_LC_HOME")
        .env_remove("CODEX_STUDIO_LIVE_COMPACT");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let result = cmd.status().map_err(|e| anyhow::anyhow!("无法启动固定版命令行程序，{e}"))?;
    std::process::exit(result.code().unwrap_or(1));
}

fn main() -> anyhow::Result<()> {
    let mut argv = std::env::args_os().collect::<Vec<_>>();
    if argv.len()==2 && argv[1]=="studio-quality-check" {
        probe::main();
        return Ok(());
    }
    let Some(index) = server_index(&argv) else {return stock(&argv)};
    argv.remove(index);
    let mut args = NativeServer::parse_from(argv);
    if matches!(args.listen, AppServerTransport::Stdio) && !args.remote_control && !args.managed_daemon {
        studio_app::register(&mut args.config.raw_overrides);
    }
    for (features, enabled) in [(&args.enable, true), (&args.disable, false)] {
        for key in features {
            if !is_known_feature_key(key) {
                anyhow::bail!("0.177.4 无法识别该功能开关，请检查界面兼容性");
            }
            args.config.raw_overrides.push(format!("features.{key}={enabled}"));
        }
    }
    let no_remote = codex_app_server::take_remote_control_disabled_env();
    arg0_dispatch_or_else(move |paths: Arg0DispatchPaths| async move {
        let settings = args.auth.try_into_settings()?;
        let options = AppServerRuntimeOptions {
            cloud_skills_snapshot: args.cloud_skills_snapshot,
            code_mode_host_transport: args.code_mode_host.into(),
            managed_daemon: args.managed_daemon,
            plugin_mcp_launch: args.plugin_mcp_launch,
            remote_control_startup_mode: match (args.remote_control, no_remote) {
                (true, _) => RemoteControlStartupMode::EnabledEphemeral,
                (false, true) => RemoteControlStartupMode::DisabledEphemeral,
                (false, false) => RemoteControlStartupMode::ResolvePersisted,
            },
            ..Default::default()
        };
        let exit = run_main_with_transport_options(
            paths,
            args.config,
            LoaderOverrides::default(),
            args.strict_config,
            args.analytics_default_enabled,
            args.listen,
            SessionSource::VSCode,
            settings,
            options,
        ).await?;
        if exit == codex_app_server::AppServerExit::Forced {
            std::process::exit(0);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn index(line: &str) -> Option<usize> {
        server_index(&line.split_ascii_whitespace().map(OsString::from).collect::<Vec<_>>())
    }
    #[test]
    fn route_commands() {
        assert_eq!(index("codex -c features.code_mode_host=true app-server --analytics-default-enabled"), Some(3));
        assert_eq!(index("codex --enable respect_system_proxy -c x=y app-server --stdio"), Some(5));
        assert_eq!(index("codex exec app-server"), None);
        assert_eq!(index("codex -c app-server exec-server"), None);
        assert_eq!(index("codex --version"), None);
        assert_eq!(index("codex app-server daemon status"), None);
    }
}
