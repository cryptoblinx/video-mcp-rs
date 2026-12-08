use rmcp::{ServiceExt, transport::stdio};
use tracing_subscriber::EnvFilter;
use video_mcp_rs::VideoServer;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let server = VideoServer::try_new().map_err(anyhow::Error::msg)?;
    tracing::info!("serving video tools over stdio (ffmpeg local, no network)");
    server.serve(stdio()).await?.waiting().await?;
    Ok(())
}
