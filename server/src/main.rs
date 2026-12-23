//! The service that runs on the Raspberry Pi.

use std::{net::SocketAddr, path::Path, sync::Arc, time::SystemTime};

use clap::Parser;
use kittycam::{Asset, access::Access, router, test_pattern::TestPattern, viewers::Viewers};
use rust_embed::RustEmbed;
use tokio::net::TcpListener;

#[derive(Parser)]
struct Args {
    /// Address to listen on, with TCP for the app and UDP for video. Loopback by default, because there is no login yet.
    #[arg(long, default_value = "127.0.0.1:8080")]
    addr: SocketAddr,
}

/// The compiled web app, built into the program by `make build`.
#[derive(RustEmbed)]
#[folder = "../web/dist"]
#[allow_missing = true]
struct WebApp;

fn find_asset(path: &str) -> Option<Asset> {
    WebApp::get(path).map(|file| Asset {
        content_type: file.metadata.mimetype().to_owned(),
        bytes: file.data.into_owned(),
    })
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let Args { addr } = Args::parse();
    let listener = TcpListener::bind(addr).await?;
    let viewers = Viewers::bind(addr, Arc::new(TestPattern::start())).await?;
    let origin = "http://localhost:8080".parse().expect("a valid address");
    let access = Access::open(Path::new("data"), &origin, Arc::new(SystemTime::now))?;
    println!("kitty-cam listening on http://{addr}");
    axum::serve(listener, router(find_asset, viewers, access)).await
}
