use anyhow::{Result, anyhow};
use clap::Parser;
use std::net::SocketAddr;

#[derive(Debug, Clone, Parser)]
#[command(name = "local-proxy-rs")]
pub struct Config {
    #[arg(long, default_value = "127.0.0.1:3000")]
    pub listen_tcp: SocketAddr,

    #[arg(long, default_value = "127.0.0.1:4003")]
    pub upstream_tcp: SocketAddr,

    #[arg(long, default_value = "127.0.0.1:0")]
    pub listen_udp: SocketAddr,

    #[arg(long, default_value = "127.0.0.1:27000")]
    pub upstream_udp: SocketAddr,

    #[arg(long)]
    pub hy2_target_udp: Option<SocketAddr>,

    #[arg(long)]
    pub hy2_host: Option<String>,

    #[arg(long, default_value_t = 4433)]
    pub hy2_port: u16,

    #[arg(long)]
    pub hy2_password: Option<String>,

    #[arg(long)]
    pub hy2_sni: Option<String>,

    #[arg(long, default_value = "h3")]
    pub hy2_alpn: String,

    #[arg(long, default_value_t = true)]
    pub hy2_insecure: bool,

    #[arg(long, default_value = "info")]
    pub log_level: String,
}

impl Config {
    pub fn parse() -> Result<Self> {
        let cfg = <Self as Parser>::parse();
        if cfg.hy2_host.is_some() && cfg.hy2_password.is_none() {
            return Err(anyhow!("--hy2-password is required when --hy2-host is set"));
        }
        Ok(cfg)
    }

    pub fn hy2_enabled(&self) -> bool {
        self.hy2_host.is_some()
    }

    pub fn hy2_server_name(&self) -> &str {
        self.hy2_sni
            .as_deref()
            .or(self.hy2_host.as_deref())
            .unwrap_or("localhost")
    }
}
